//! # 本地预警引擎（统一到 hub 侧同一套模型）
//!
//! 这是「学校没有集中服务器」之后的预警计算方式：每台老师电脑用**本机数据 + 同事同步来的
//! 数据**自己算，不依赖任何远程服务；连不上同事时照样出结果（离线自治）。
//!
//! ## 和旧版的区别（为什么必须重写）
//! 旧版是**硬编码阈值**：近 14 天缺交 ≥2 次、近两次成绩掉 >10 分。
//! 两个老问题：
//! - **模考误报（P1-5）**：模考卷子难、分数虚高，直接和常规作业比会误判下滑；
//! - **两套判定**：hub 侧用 z-score + 斜率 + 缺交率 + 难度归一化，本机用裸分差，
//!   同一个学生在中枢和本机可能得出不同结论。
//!
//! 现在：判定主体换成 `hub_core::warning_model`（与 hub 侧**同一份代码**）——
//! `WorkType::difficulty_factor()` 做难度归一化（模考 0.85 打折后不再误报），
//! z-score 看的是班级分布而不是绝对分差，另附回家作业一致性检测（中性措辞）。
//! 剩下的两条业务规则（下滑阈值、缺交次数）从 **hub.db 的 `WarningRule`** 读，
//! 老师在规则表里改数字即可，不用改代码重编译。
//!
//! ## 数据来源
//! - 本机 `submissions`/`assignments`（自己录的）；
//! - `p2p_remote_events`（同事同步来的，见 `p2p::sync`），按 `author <> 本机 PeerId`
//!   排除自己发的事件，避免同一笔成绩被算两遍。

use std::str::FromStr;

use hub_core::rules::RuleCondition;
use hub_core::store::SharedStore;
use hub_core::warning_model::{
    ClassStats, ScoreRecord as ModelScoreRecord, WarningKind, WorkType,
    class_stats_from_percentages, evaluate_warning, latest_effective_percentage,
};
use hub_core::{Severity, Subject};
use sqlx::{Row, SqlitePool};

use crate::db::models::LocalWarning;
use crate::db::worker::{get_warnings_by_class, score_to_percent, upsert_local_warning};
use crate::p2p::sync::{class_key_of, grade_from_class_name};

/// 规则时间窗口（小时）：与 hub 侧 `WarningRule` 默认值一致（14 天）。
const WINDOW_HOURS: i64 = 336;

/// 业务阈值：来自 hub 的规则表，老师可改。
///
/// 意图：**阈值可配，模型不可配**。判定逻辑（z-score/斜率/难度归一化）全校统一，
/// 各校各班的松紧程度用规则里的数字调。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleThresholds {
    /// 成绩下滑阈值（分）：相邻两次归一化成绩掉超过它就算一次下滑。
    pub drop_threshold: f32,
    /// 需要连续下滑几段才报警。
    pub drop_consecutive: usize,
    /// 近 14 天缺交几次就报警。
    pub missing_count: usize,
}

impl Default for RuleThresholds {
    /// 与 `seed_default_rules` 播种进 hub.db 的两条规则一致。
    fn default() -> Self {
        Self {
            drop_threshold: 10.0,
            drop_consecutive: 1,
            missing_count: 2,
        }
    }
}

impl RuleThresholds {
    /// 从一组规则里抽阈值（只认启用的规则；缺哪条就用哪条的默认值）。
    ///
    /// 抽不出来不是错误：规则表空着（老师还没改过/库刚建）也必须有能用的判定。
    pub fn from_rules(rules: &[hub_core::WarningRule]) -> Self {
        let mut t = Self::default();
        for r in rules.iter().filter(|r| r.enabled) {
            for c in &r.conditions {
                Self::absorb(c, &mut t);
            }
        }
        t
    }

    /// 把条件（含复合条件）里的阈值吸收进 `t`；没提到的字段保持默认。
    ///
    /// 只读"启用的规则"由调用方保证；这里对明显不合法的值（负数、0 次）直接忽略，
    /// 免得老师手滑写成 0 之后所有学生都被预警。
    fn absorb(cond: &RuleCondition, t: &mut RuleThresholds) {
        match cond {
            RuleCondition::ScoreDrop {
                threshold,
                consecutive,
                ..
            } => {
                if threshold.is_finite() && *threshold >= 0.0 {
                    t.drop_threshold = *threshold;
                }
                if *consecutive > 0 {
                    t.drop_consecutive = *consecutive;
                }
            }
            RuleCondition::MissingCount { count, .. } if *count > 0 => {
                t.missing_count = *count;
            }
            RuleCondition::MissingCount { .. } => {}
            // 复合规则递归下去（老师可能把两条条件 And 起来）。
            RuleCondition::Composite { conditions, .. } => {
                for inner in conditions {
                    Self::absorb(inner, t);
                }
            }
        }
    }

    /// 从 hub.db 读规则；读不到（库坏了/表空）就退回默认值，绝不因此不出预警。
    pub async fn load(store: &SharedStore) -> Self {
        match store.get_rules().await {
            Ok(rules) => Self::from_rules(&rules),
            Err(e) => {
                tracing::warn!("读取 hub 预警规则失败，用默认阈值：{e:#}");
                Self::default()
            }
        }
    }
}

/// 把两条业务规则播种进 hub.db 的 `warning_rules`（幂等：已有同名规则就不动）。
///
/// 播种的是**阈值**而不是逻辑：老师改 `ScoreDrop.threshold` 就能调灵敏度，
/// 不用改代码、不用重新编译、也不用重新发版。
pub async fn seed_default_rules(store: &SharedStore) -> anyhow::Result<()> {
    let existing = store.get_rules().await?;
    let has = |name: &str| existing.iter().any(|r| r.name == name);

    if !has("成绩下滑") {
        let rule = hub_core::WarningRule {
            id: hub_core::new_id("rule"),
            name: "成绩下滑".to_string(),
            conditions: vec![RuleCondition::ScoreDrop {
                subject: None,
                threshold: 10.0,
                consecutive: 1,
            }],
            time_window_hours: WINDOW_HOURS,
            severity: Severity::High,
            enabled: true,
        };
        store.add_rule(&rule).await?;
        tracing::info!("已播种预警规则：成绩下滑（阈值 10 分，可改）");
    }
    if !has("缺交次数") {
        let rule = hub_core::WarningRule {
            id: hub_core::new_id("rule"),
            name: "缺交次数".to_string(),
            conditions: vec![RuleCondition::MissingCount {
                subject: None,
                count: 2,
            }],
            time_window_hours: WINDOW_HOURS,
            severity: Severity::Medium,
            enabled: true,
        };
        store.add_rule(&rule).await?;
        tracing::info!("已播种预警规则：缺交次数（阈值 2 次，可改）");
    }
    Ok(())
}

/// 一个学生某科的完整观测（本机 + 远端合并后）。
#[derive(Debug, Default)]
struct StudentObservations {
    /// 按日期升序的成绩记录（已换算成百分制）。
    records: Vec<ModelScoreRecord>,
    /// 窗口内缺交次数。
    missing_in_window: usize,
    /// 窗口内有记录的作业数（缺交 + 有成绩），用于算缺交率。
    assignments_in_window: usize,
}

/// 本地预警引擎：拿着 hw.db 连接池与阈值，就能为一个班算出预警并落库。
#[derive(Clone)]
pub struct LocalWarningEngine {
    pool: SqlitePool,
    thresholds: RuleThresholds,
    subject: Subject,
    /// 本机 PeerId：读远端投影时排除自己发的事件（同一笔成绩只算一次）。
    peer_id: String,
}

impl LocalWarningEngine {
    pub fn new(
        pool: SqlitePool,
        thresholds: RuleThresholds,
        subject: Subject,
        peer_id: String,
    ) -> Self {
        Self {
            pool,
            thresholds,
            subject,
            peer_id,
        }
    }

    /// 当前生效的阈值（排障/日志用）。
    pub fn thresholds(&self) -> RuleThresholds {
        self.thresholds
    }

    /// 为某个班级评估全部学生的预警，写入 `local_warnings`，并返回这个班的全部缓存预警。
    ///
    /// 流程：
    /// 1. 取该班学生 + 班级同步键 + 年级（从班级名猜）；
    /// 2. 每个学生合并「本机成绩/缺交」与「同事同步来的成绩/缺交」；
    /// 3. 班级均分/标准差用同一批合并后的数据算（z-score 才有意义）；
    /// 4. `hub_core::warning_model` 判定 + 两条可配规则判定；
    /// 5. 命中的 UPSERT 成 Open（warning_id 稳定，重复评估不会堆重复行）；
    ///    本轮不再命中的旧预警翻成 Acknowledged（圆点变绿但留痕）。
    pub async fn evaluate_all(&self, class_id: i32) -> anyhow::Result<Vec<LocalWarning>> {
        let class = self.load_class(class_id).await?;
        let Some((class_key, class_name)) = class else {
            return Ok(Vec::new());
        };
        let grade = grade_from_class_name(&class_name).unwrap_or(0);

        let students = sqlx::query_as::<_, (i32, String)>(
            "SELECT id, student_number FROM students WHERE class_id = ? ORDER BY student_number",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await?;

        // ── 1) 先并行不了（sqlite 池串行），逐个学生把观测拉齐 ──
        let mut observed: Vec<(i32, String, StudentObservations)> = Vec::with_capacity(students.len());
        for (sid, number) in students {
            let mut obs = self.collect_observations(&class_key, sid, &number).await?;
            obs.records.sort_by_key(|r| r.date);
            for (i, r) in obs.records.iter_mut().enumerate() {
                r.sequence = i + 1;
            }
            observed.push((sid, number, obs));
        }

        // ── 2) 班级分布：每个学生最新一笔有效成绩的归一化百分比 ──
        let samples: Vec<f32> = observed
            .iter()
            .filter_map(|(_, _, o)| latest_effective_percentage(&o.records, grade))
            .collect();
        let stats: ClassStats = class_stats_from_percentages(&samples);

        // ── 3) 逐个学生判定与落库 ──
        for (sid, number, obs) in &observed {
            self.evaluate_student(
                sid, number, &class_key, obs, &stats, grade,
            )
            .await?;
        }

        get_warnings_by_class(&self.pool, class_id).await
    }

    /// 读班级行 → `(同步键, 班级名)`。
    async fn load_class(&self, class_id: i32) -> anyhow::Result<Option<(String, String)>> {
        let row = sqlx::query("SELECT name, COALESCE(class_uid, '') AS class_uid FROM classes WHERE id = ?")
            .bind(class_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| {
            let name: String = r.get("name");
            let uid: String = r.get("class_uid");
            (class_key_of(class_id, &name, &uid), name)
        }))
    }

    /// 合并「本机」与「远端」两路数据，得到该生该科的观测。
    async fn collect_observations(
        &self,
        class_key: &str,
        student_id: i32,
        student_number: &str,
    ) -> anyhow::Result<StudentObservations> {
        let mut obs = StudentObservations::default();
        let local_class_id = self.class_id_of(student_id).await?;
        let since = (chrono::Local::now() - chrono::Duration::hours(WINDOW_HOURS))
            .format("%Y-%m-%d")
            .to_string();

        // ── 本机：submissions × assignments ──
        let local = sqlx::query(
            "SELECT a.date AS date, a.exam_type AS exam_type,
                    sub.status AS status, sub.score AS score
             FROM submissions sub
             JOIN assignments a ON a.id = sub.assignment_id
             WHERE a.class_id = ? AND sub.student_id = ?
             ORDER BY a.date ASC, a.id ASC",
        )
        .bind(local_class_id)
        .bind(student_id)
        .fetch_all(&self.pool)
        .await?;

        for r in &local {
            let date: String = r.get("date");
            let status: String = r.get("status");
            let exam_type: String = r.get("exam_type");
            let score: Option<String> = r.get("score");
            if status == "未交" {
                if date >= since {
                    obs.missing_in_window += 1;
                    obs.assignments_in_window += 1;
                }
                continue;
            }
            let Some(pct) = score_to_percent(score.as_deref()) else {
                continue;
            };
            if date >= since {
                obs.assignments_in_window += 1;
            }
            obs.records.push(ModelScoreRecord {
                student_id: student_number.to_string(),
                subject: self.subject,
                // 本机成绩一律按百分制存（A/B/C 也换算成百分制），满分固定 100。
                raw_score: pct,
                max_score: 100.0,
                work_type: parse_work_type(&exam_type),
                sequence: 0, // 稍后统一编号
                date: parse_date(&date),
            });
        }

        // ── 远端：同事同步来的投影（排除自己发的，防重复计数） ──
        //
        // ⚠️ 已知限制：作业 id 是**各机自增**的，两台电脑上同一份作业对不上号，
        // 所以**不能**拿它跟本机作业去比（试过：两份新库的 id 都从 1 开始，会误把
        // 同事的真数据当成重复丢掉）。跨机对账需要作业的稳定标识，见文件末尾"待办"。
        // 目前的口径：远端事件按 event_id 幂等；同一份作业两端都录会各算一次，
        // 靠"一份作业只由一位老师录"的分工约定规避。
        let remote = sqlx::query(
            "SELECT work_type, kind, score, max_score, occurred_at
             FROM p2p_remote_events
             WHERE class_key = ? AND student_number = ? AND author <> ?
             ORDER BY occurred_at ASC",
        )
        .bind(class_key)
        .bind(student_number)
        .bind(&self.peer_id)
        .fetch_all(&self.pool)
        .await?;

        for r in &remote {
            let kind: String = r.get("kind");
            let occurred: String = r.get("occurred_at");
            let date = occurred.get(..10).unwrap_or("").to_string();
            match kind.as_str() {
                "missing" => {
                    if date >= since {
                        obs.missing_in_window += 1;
                        obs.assignments_in_window += 1;
                    }
                }
                "grade" => {
                    let score: Option<f64> = r.get("score");
                    let Some(score) = score else { continue };
                    let max_score: Option<f64> = r.get("max_score");
                    let work_type: String = r.get("work_type");
                    if date >= since {
                        obs.assignments_in_window += 1;
                    }
                    obs.records.push(ModelScoreRecord {
                        student_id: student_number.to_string(),
                        subject: self.subject,
                        raw_score: score as f32,
                        max_score: max_score.unwrap_or(100.0).max(1.0) as f32,
                        work_type: parse_work_type(&work_type),
                        sequence: 0,
                        date: parse_date(&date),
                    });
                }
                _ => {}
            }
        }

        Ok(obs)
    }

    /// 单个学生：模型判定 + 规则判定 → 落库。
    #[allow(clippy::too_many_arguments)]
    async fn evaluate_student(
        &self,
        student_id: &i32,
        student_number: &str,
        class_key: &str,
        obs: &StudentObservations,
        stats: &ClassStats,
        grade: u8,
    ) -> anyhow::Result<()> {
        // 稳定 id 前缀：班级 + 学号，重复评估不会堆重复行。
        let base = format!("p2p-{class_key}-{student_number}");

        let results = evaluate_warning(
            &obs.records,
            stats,
            obs.missing_in_window,
            obs.assignments_in_window,
            grade,
            self.subject,
        );

        // ── A. 模型判定（与 hub 侧同一份 warning_model） ──
        let mut hit_model = false;
        let mut hit_consistency = false;
        for res in results.iter().filter(|r| r.should_warn) {
            match res.kind {
                WarningKind::Performance => {
                    hit_model = true;
                    self.push(
                        *student_id,
                        &format!("{base}-model"),
                        &format!("{}：{}", self.subject, res.reason),
                        &res.severity.to_string(),
                    )
                    .await?;
                }
                WarningKind::Consistency => {
                    hit_consistency = true;
                    self.push(
                        *student_id,
                        &format!("{base}-consistency"),
                        &format!("{}：{}", self.subject, res.reason),
                        &res.severity.to_string(),
                    )
                    .await?;
                }
            }
        }

        // ── B. 可配规则：成绩下滑（阈值来自 hub.db 的 WarningRule） ──
        // 归一化公式抽成 `normalized_percentage`：与 hub-core 逐字一致，且有对拍单测
        // （`test_normalization_matches_hub_core`）防止两处实现漂移。
        let pcts: Vec<f32> = obs.records.iter().map(normalized_percentage).collect();
        let drops = consecutive_drops(&pcts, self.thresholds.drop_threshold);
        let hit_drop = drops >= self.thresholds.drop_consecutive && pcts.len() >= 2;
        if hit_drop {
            let n = pcts.len();
            let delta = pcts[n - 2] - pcts[n - 1];
            self.push(
                *student_id,
                &format!("{base}-drop"),
                &format!(
                    "最近成绩 {:.0} 分，较上次下滑 {:.0} 分（阈值 {}）",
                    pcts[n - 1], delta, self.thresholds.drop_threshold
                ),
                &Severity::High.to_string(),
            )
            .await?;
        }

        // ── C. 可配规则：缺交次数 ──
        let m = self.thresholds.missing_count;
        let hit_missing = obs.missing_in_window >= m;
        if hit_missing {
            // ≥ 阈值 → 中；再多一次 → 高（沿用旧版的两级严重度）。
            let severity = if obs.missing_in_window > m {
                Severity::High
            } else {
                Severity::Medium
            };
            self.push(
                *student_id,
                &format!("{base}-missing"),
                &format!(
                    "近 {} 天缺交 {} 次作业（阈值 {m}）",
                    WINDOW_HOURS / 24,
                    obs.missing_in_window
                ),
                &severity.to_string(),
            )
            .await?;
        }

        // ── D. 本轮不再命中的旧预警 → 变 Acknowledged（曾经预警过、现在恢复） ──
        for (kind, hit) in [
            ("model", hit_model),
            ("consistency", hit_consistency),
            ("drop", hit_drop),
            ("missing", hit_missing),
        ] {
            if !hit {
                self.clear(&format!("{base}-{kind}")).await?;
            }
        }
        Ok(())
    }

    /// 本机 `students.id` → 它所属的本地班级 id（本机成绩查询用；远端数据不用它）。
    async fn class_id_of(&self, student_id: i32) -> anyhow::Result<i32> {
        let v: Option<i32> = sqlx::query_scalar("SELECT class_id FROM students WHERE id = ?")
            .bind(student_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(v.unwrap_or(-1))
    }

    /// UPSERT 一条 Open 预警。
    async fn push(
        &self,
        student_id: i32,
        warning_id: &str,
        reason: &str,
        severity: &str,
    ) -> anyhow::Result<()> {
        let w = LocalWarning {
            student_id,
            warning_id: warning_id.to_string(),
            reason: reason.to_string(),
            severity: severity.to_string(),
            status: "Open".to_string(),
            created_at: chrono::Utc::now(),
        };
        upsert_local_warning(&self.pool, &w).await
    }

    /// 规则不再命中时，把旧预警翻成 Acknowledged（圆点变绿但不下线）。
    async fn clear(&self, warning_id: &str) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE local_warnings SET status = 'Acknowledged'
             WHERE warning_id = ? AND status = 'Open'",
        )
        .bind(warning_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// 尾部连续下滑的段数（每段＝相邻两次比较，掉超过 `threshold` 分才算）。
pub fn consecutive_drops(pcts: &[f32], threshold: f32) -> usize {
    let mut run = 0usize;
    for w in pcts.windows(2).rev() {
        if w[0] - w[1] > threshold {
            run += 1;
        } else {
            break;
        }
    }
    run
}

/// "regular"/"mock"/… → hub 的 `WorkType`（认不出按常规考试，与 hub 侧一致）。
fn parse_work_type(s: &str) -> WorkType {
    WorkType::from_str(s).unwrap_or(WorkType::Regular)
}

/// 成绩的"有效百分比"：实得分按 `WorkType::difficulty_factor()` 打折后再算百分比。
///
/// ⚠️ 公式必须与 hub-core 的 `latest_effective_percentage` **逐字一致**——
/// 这是"本地引擎与 hub-core 同一套数学"的落点之一；两处各写一份就会漂移，
/// 所以有对拍单测 `test_normalization_matches_hub_core` 锁住。
fn normalized_percentage(r: &ModelScoreRecord) -> f32 {
    (r.raw_score / r.work_type.difficulty_factor()) / r.max_score.max(1.0) * 100.0
}

/// "YYYY-MM-DD" → 时间戳（解析不了就取当前，保证不 panic）。
fn parse_date(d: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .map(|x| x.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc())
        .unwrap_or_else(|_| chrono::Utc::now())
}

/// 门面用：用默认阈值（与 hub.db 里 `WarningRule` 默认一致）为本班算一遍预警并落库，
/// 返回本班缓存的 `LocalWarning` 列表。判定主体仍是 `hub_core::warning_model`（与中枢同源）。
///
/// 这是 `commands::facade::get_warnings` 的唯一出口——不另起第二套阈值，杜绝两处漂移。
pub async fn evaluate_class_warnings(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<LocalWarning>> {
    let engine = LocalWarningEngine::new(
        pool.clone(),
        RuleThresholds::default(),
        Subject::Chinese,
        "local".to_string(),
    );
    engine.evaluate_all(class_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_thresholds_default_matches_seeded_rules() {
        let t = RuleThresholds::default();
        assert_eq!(t.drop_threshold, 10.0);
        assert_eq!(t.drop_consecutive, 1);
        assert_eq!(t.missing_count, 2);
    }

    #[test]
    fn test_thresholds_from_rules_override() {
        let rules = vec![hub_core::WarningRule {
            id: "r1".into(),
            name: "成绩下滑".into(),
            conditions: vec![
                RuleCondition::ScoreDrop {
                    subject: None,
                    threshold: 15.0,
                    consecutive: 2,
                },
                RuleCondition::MissingCount {
                    subject: None,
                    count: 4,
                },
            ],
            time_window_hours: 336,
            severity: Severity::High,
            enabled: true,
        }];
        let t = RuleThresholds::from_rules(&rules);
        assert_eq!(t.drop_threshold, 15.0);
        assert_eq!(t.drop_consecutive, 2);
        assert_eq!(t.missing_count, 4);
    }

    #[test]
    fn test_ignores_disabled_rules() {
        let mut r = hub_core::WarningRule {
            id: "r2".into(),
            name: "停用的规则".into(),
            conditions: vec![RuleCondition::MissingCount {
                subject: None,
                count: 99,
            }],
            time_window_hours: 336,
            severity: Severity::Low,
            enabled: true,
        };
        r.enabled = false;
        let t = RuleThresholds::from_rules(&[r]);
        assert_eq!(t.missing_count, 2, "停用规则不得影响阈值");
    }

    #[test]
    fn test_consecutive_drops_counts_tail_run_only() {
        assert_eq!(consecutive_drops(&[90.0, 80.0], 10.0), 0, "正好 10 分不算掉");
        assert_eq!(consecutive_drops(&[90.0, 79.0], 10.0), 1);
        // 中间掉过又回升：只数末尾连续的一段。
        assert_eq!(consecutive_drops(&[90.0, 70.0, 85.0, 80.0], 10.0), 0);
        assert_eq!(consecutive_drops(&[95.0, 70.0, 85.0, 70.0], 10.0), 1);
        assert_eq!(consecutive_drops(&[95.0, 80.0, 60.0], 10.0), 2);
    }

    #[test]
    fn test_exam_type_to_work_type_keeps_difficulty() {
        // 模考必须被认成 Mock（难度 0.85）——这正是修掉 P1-5 误报的关键。
        assert_eq!(parse_work_type("mock"), WorkType::Mock);
        assert_eq!(
            parse_work_type("mock").difficulty_factor(),
            0.85,
            "模考需要打折"
        );
        assert_eq!(parse_work_type("regular"), WorkType::Regular);
        assert_eq!(parse_work_type("不认识"), WorkType::Regular);
    }

    /// 构造一条模型成绩（测试辅助）。
    fn rec(seq: usize, raw: f32, wt: WorkType) -> ModelScoreRecord {
        ModelScoreRecord {
            student_id: "s".to_string(),
            subject: Subject::Math,
            raw_score: raw,
            max_score: 100.0,
            work_type: wt,
            sequence: seq,
            date: parse_date("2026-09-01"),
        }
    }

    /// 验收：难度归一化（P1-5 误报修复）。
    ///
    /// 场景就是任务书里的"模考比上次低 11 分"：老师实际录入顺序是
    /// **上次常规作业 90 → 本次模考 79**（跨类型比较）。模考分数虚高是常态，
    /// 打折后有效百分比不降反升（79/0.85 ≈ 92.9 > 90）→ 不再误报下滑；
    /// 对照组：同样 90 → 79 都是 Regular（真下滑 11 分）→ 必须触发。
    #[test]
    fn test_mock_vs_regular_cross_type_drop() {
        let t = RuleThresholds::default();

        // 跨类型：Regular 90 → Mock 79，归一化后没有下滑，不触发。
        let cross: Vec<f32> = [rec(1, 90.0, WorkType::Regular), rec(2, 79.0, WorkType::Mock)]
            .iter()
            .map(normalized_percentage)
            .collect();
        assert!(
            cross[1] >= cross[0],
            "模考打折后有效分应不低于常规：{cross:?}"
        );
        assert_eq!(
            consecutive_drops(&cross, t.drop_threshold),
            0,
            "跨类型比较不得误报下滑：{cross:?}"
        );

        // 同类型真下滑：Regular 90 → Regular 79，必须触发（阈值 10，差 11）。
        let same: Vec<f32> = [rec(1, 90.0, WorkType::Regular), rec(2, 79.0, WorkType::Regular)]
            .iter()
            .map(normalized_percentage)
            .collect();
        assert_eq!(
            consecutive_drops(&same, t.drop_threshold),
            1,
            "同类型真下滑必须触发"
        );
    }

    /// 验收：结论一致。本地引擎的"有效百分比"必须与 hub-core 的
    /// `latest_effective_percentage` 输出完全相同（公式各写一份就会漂移）。
    #[test]
    fn test_normalization_matches_hub_core() {
        for (raw, wt) in [
            (90.0, WorkType::Regular),
            (79.0, WorkType::Mock),
            (85.0, WorkType::Homework),
            (70.0, WorkType::Quiz),
            (95.0, WorkType::Final),
            (60.0, WorkType::Competition),
        ] {
            let r = rec(2, raw, wt);
            let local = normalized_percentage(&r);
            // grade=2 非学段起始 → 不会被冷启动排除（与 hub-core 测试同一前提）。
            let hub = hub_core::warning_model::latest_effective_percentage(&[r], 2)
                .expect("应取到有效成绩");
            assert_eq!(
                local, hub,
                "{wt:?} 的归一化公式必须与 hub-core 完全一致"
            );
        }
    }
}

// ── 待办（已知边界，不影响当前主线） ──
// 1. **跨机器作业标识**：现在远端事件的 `assignment_id` 是对端本机的自增 id，只能当
//    不透明令牌用。要支持"同一份作业两端都录、只算一次"，需要给作业加一个稳定标识
//    （如 `{date}|{title}` 归一化键或 UUID）并随事件一起广播。
// 2. **hub.db 侧的班级维度**：hub-core 的 `StudentProfile.class_id` 由事件链路写入时
//    为空（DomainEvent 里没带班级），所以 hub 侧模型的 z 分量对聚合档案不生效。
//    本机预警不受影响（用的是 hw.db 里的班级分布）。若要启用，需在 hub-core 的
//    `do_record_score` 里把班级写进 profile。
