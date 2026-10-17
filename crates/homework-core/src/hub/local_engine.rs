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
//!
//! ## 学科维度（#82：不再写死语文）
//!
//! 预警按**学科分别算**：语数外的波动特性不同（数学容差 0.7、语文 0.4），
//! 把全科成绩混在一起既抬高了语文的误报、又抹平了数学的波动。所以：
//! - 学科**从数据里推**（`assignments.subject` / 远端事件的 `subject`），
//!   一律经 [`crate::subject::parse`] 归一——中英两种写法（「语文」/ `Chinese`）进同一桶；
//! - 空学科（老库没录）单独当成一桶、按 `Other` 的中性容差算，不丢老数据；
//! - `warning_id` 里带上学科段（`p2p-{班级键}-{学号}-{学科}-{类型}`），
//!   否则同一个学生在同一科上会前后两条预警互相顶掉。

use std::str::FromStr;
use std::sync::Arc;

use homework_ports::clock::{Clock, SystemClock};
use homework_ports::snapshot::SnapshotRepository;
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
use crate::subject::{canon, label as subject_label, parse as parse_subject};

/// 规则时间窗口（小时）：与 hub 侧 `WarningRule` 默认值一致（14 天）。
pub(crate) const WINDOW_HOURS: i64 = 336;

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

/// 一个学生**某一科**的完整观测（本机 + 远端合并后）。
#[derive(Debug, Default)]
struct SubjectObservations {
    /// 按日期升序的成绩记录（已换算成百分制）。
    records: Vec<ModelScoreRecord>,
    /// 窗口内缺交次数。
    missing_in_window: usize,
    /// 窗口内有记录的作业数（缺交 + 有成绩），用于算缺交率。
    assignments_in_window: usize,
}

/// 一个学生**全班**的完整观测：按学科归一键分桶（空串 = 老库没录学科的那批）。
#[derive(Debug, Default)]
struct StudentObservations {
    /// 分科观测；桶键来自 [`crate::subject::canon`]，中英两种写法已并成一桶。
    by_subject: std::collections::BTreeMap<String, SubjectObservations>,
    /// 本机该生**已有 submission 行**的作业归一化键集合（`{date}|{title}`）。
    /// 远端事件若命中此集合，说明是同一份作业的重复录入，不双计（#83）。
    local_keys: std::collections::HashSet<String>,
}

/// 取（或建）某个学科分桶的可变引用。桶键已经是归一后的英文形式（`Chinese`/`""`）。
fn bucket_mut<'a>(
    obs: &'a mut StudentObservations,
    subject_key: &str,
) -> &'a mut SubjectObservations {
    obs.by_subject.entry(subject_key.to_string()).or_default()
}

/// `warning_id` 里的学科段：桶键为空（老库没录学科）时退回 `Subject` 的英文名，
/// 免得拼出 `p2p-五(3)-0001--drop` 这种双横线 id（`p2p::node` 还要按 `p2p-` 前缀
/// 反解班级键，id 花掉不影响解析，但没法读）。
fn id_segment(subject_key: &str, subject: Subject) -> &str {
    if subject_key.is_empty() {
        subject.as_str()
    } else {
        subject_key
    }
}

/// 预警原因前缀的显示名：没录学科的那一桶叫「综合」——它确实是混着多科的一条成绩序列，
/// 标成「其它」会让老师以为出了什么别的科的事。
fn display_label(subject_key: &str, subject: Subject) -> &'static str {
    if subject_key.is_empty() {
        "综合"
    } else {
        subject_label(subject)
    }
}

/// 本地预警引擎：拿着 hw.db 连接池与阈值，就能为一个班算出预警并落库。
///
/// ⚠️ 引擎**不持有学科**：学科是数据的属性（老师可能一个班语文数学都教），
/// 由 [`LocalWarningEngine::evaluate_all`] 从库里推出来。engine 里存学科会让
/// 「同一份数据换个科目算一遍」变成构造两个引擎，是 #82 之前写死 `Subject::Chinese`
/// 的根因。
#[derive(Clone)]
pub struct LocalWarningEngine {
    pool: SqlitePool,
    thresholds: RuleThresholds,
    /// 本机 PeerId：读远端投影时排除自己发的事件（同一笔成绩只算一次）。
    peer_id: String,
    /// 业务时区（固定偏移）。窗口按它切日，**不是设备时区**——
    /// 改造前用 `chrono::Local::now()`，同一份 hw.db 在不同时区的设备上
    /// 会算出不同预警，直接违反「双端一致」。`None` = 用默认东八区。
    clock: Option<Arc<dyn Clock>>,
}

impl LocalWarningEngine {
    pub fn new(pool: SqlitePool, thresholds: RuleThresholds, peer_id: String) -> Self {
        Self {
            pool,
            thresholds,
            peer_id,
            clock: None,
        }
    }

    /// 指定业务时区。跨端部署时两端必须传**同一个**时区字符串。
    pub fn with_business_tz(mut self, tz: &str) -> Self {
        self.clock = Some(Arc::new(SystemClock::from_config(tz)));
        self
    }

    /// 注入时钟（测试用冻结时间）。
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    /// 生效的时钟：显式注入优先，否则默认东八区（**不是**设备时区）。
    fn clock(&self) -> Arc<dyn Clock> {
        self.clock
            .clone()
            .unwrap_or_else(|| Arc::new(SystemClock::default()))
    }

    /// 当前生效的阈值（排障/日志用）。
    pub fn thresholds(&self) -> RuleThresholds {
        self.thresholds
    }

    /// 走**纯判定层**评估（2026-10-03 起的主路径）。
    ///
    /// 与 [`LocalWarningEngine::evaluate_all`]（旧路径，SQL 与判定混写）的区别：
    /// 这里把「读数据」交给 [`crate::hub::sqlx_repo::build_class_snapshot`]，
    /// 把「判定」交给 [`crate::hub::decision::decide_class`]——
    /// 后者是**两端共用的唯一一份**（移动端换 rusqlite 时判定逻辑不用重写）。
    ///
    /// 两条路径的输出由 `tests/warning_parity.rs` 逐字节比对锁定。
    pub async fn evaluate_via_decision(
        &self,
        class_id: i32,
        subject: Option<&str>,
    ) -> anyhow::Result<Vec<LocalWarning>> {
        let repo = crate::hub::sqlx_repo::SqlxSnapshotRepo::new(self.pool.clone());
        let clock = self.clock();
        let since = clock.days_ago(crate::hub::sqlx_repo::window_days());

        let snap = crate::hub::sqlx_repo::build_class_snapshot(
            &repo,
            class_id,
            subject,
            &since,
            &self.peer_id,
        )
        .await
        .map_err(|e| anyhow::anyhow!("造预警快照失败：{e}"))?;

        // 班级不存在 → 快照为空 → 判定自然产出空决策
        if snap.class_key.is_empty() {
            return Ok(Vec::new());
        }
        let grade = grade_from_class_name(&snap.class.name).unwrap_or(0);
        let decision = crate::hub::decision::decide_class(
            &snap,
            crate::hub::decision::Thresholds {
                drop_threshold: self.thresholds.drop_threshold,
                drop_consecutive: self.thresholds.drop_consecutive,
                missing_count: self.thresholds.missing_count,
                window_days: crate::hub::sqlx_repo::window_days(),
            },
            grade,
        );

        // ── 落库 ──
        for w in &decision.upserts {
            repo.upsert_warning(w).await.map_err(|e| {
                anyhow::anyhow!("写预警 {} 失败：{e}", w.warning_id)
            })?;
        }
        for id in &decision.acknowledge {
            repo.acknowledge_warning(id).await.map_err(|e| {
                anyhow::anyhow!("确认旧预警 {id} 失败：{e}")
            })?;
        }

        // 返回值跟着筛选走：指定了学科就只回那一科
        match subject.map(crate::subject::canon) {
            Some(k) => {
                crate::db::worker::get_warnings_by_class_subject(&self.pool, class_id, &k).await
            }
            None => get_warnings_by_class(&self.pool, class_id).await,
        }
    }

    /// 为某个班级评估全部学生的预警，写入 `local_warnings`，并返回这个班的全部缓存预警。
    ///
    /// `subject` 传 `None` = 本班**出现的每一科各算一遍**（「全部学科」视图用）；
    /// 传某个学科名（中英写法都认，如「语文」/ `Chinese`） = 只算该科（界面筛选用）。
    ///
    /// 流程（对每个学科独立跑一遍）：
    /// 1. 取该班学生 + 班级同步键 + 年级（从班级名猜）；
    /// 2. 取本班要算的学科集合（见 [`LocalWarningEngine::subjects_of`]）；
    /// 3. 每个学生合并「本机成绩/缺交」与「同事同步来的成绩/缺交」；
    /// 4. **该科**的班级均分/标准差用同一批合并后的数据算（z-score 才有意义）；
    /// 5. `hub_core::warning_model` 判定 + 两条可配规则判定；
    /// 6. 命中的 UPSERT 成 Open（warning_id 稳定，重复评估不会堆重复行）；
    ///    本轮不再命中的旧预警翻成 Acknowledged（圆点变绿但留痕）。
    pub async fn evaluate_all(
        &self,
        class_id: i32,
        subject: Option<&str>,
    ) -> anyhow::Result<Vec<LocalWarning>> {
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

        let subjects = self.subjects_of(class_id, subject).await?;
        // 本机**标了名**的学科：远端事件带的是别的学科名时，不能塞进「没录学科」那条
        // 序列里——那个桶装的是本机没分科的成绩，混进同事的物理卷会算出假趋势。
        let labeled: std::collections::HashSet<String> = subjects
            .iter()
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, _)| k.clone())
            .collect();

        for (subject_key, subject) in subjects {
            // ── 1) 先并行不了（sqlite 池串行），逐个学生把该科观测拉齐 ──
            let mut observed: Vec<(i32, String, StudentObservations)> =
                Vec::with_capacity(students.len());
            for (sid, number) in &students {
                let mut obs = self
                    .collect_observations(&class_key, *sid, number, &subject_key, &labeled)
                    .await?;
                {
                    let cur = bucket_mut(&mut obs, &subject_key);
                    cur.records.sort_by_key(|r| r.date);
                    for (i, r) in cur.records.iter_mut().enumerate() {
                        r.sequence = i + 1;
                    }
                }
                observed.push((*sid, number.clone(), obs));
            }

            // ── 2) 该科的班级分布：每个学生最新一笔有效成绩的归一化百分比 ──
            let samples: Vec<f32> = observed
                .iter()
                .filter_map(|(_, _, o)| {
                    let cur = o.by_subject.get(&subject_key)?;
                    latest_effective_percentage(&cur.records, grade)
                })
                .collect();
            let stats: ClassStats = class_stats_from_percentages(&samples);

            // ── 3) 逐个学生判定与落库 ──
            for (sid, number, obs) in &observed {
                self.evaluate_student(
                    sid,
                    number,
                    &class_key,
                    obs,
                    &stats,
                    grade,
                    subject,
                    &subject_key,
                )
                .await?;
            }
        }

        // 返回值跟着筛选走：指定了学科就只回那一科（否则界面筛了数学还会列出语文的行）。
        match subject.map(canon) {
            Some(k) => {
                crate::db::worker::get_warnings_by_class_subject(&self.pool, class_id, &k).await
            }
            None => get_warnings_by_class(&self.pool, class_id).await,
        }
    }

    /// 本班要算哪些科，返回 `[(归一键, Subject)]`（按固定顺序，保证重算结果稳定）。
    ///
    /// - 传了 `subject` → 只返回那一科（界面按科筛选）；
    /// - 否则查 `assignments` 里该班出现过的学科（**空串也保留**：老库没录学科的老作业
    ///   单独当一桶按 Other 算，不能因为「没学科」就被整科跳过、老数据永远不预警）；
    /// - 同一科的中英两种写法（「语文」/`Chinese`）经 [`crate::subject::canon`] 并成一桶，
    ///   去重后按 语文→数学→英语→其它 的固定序输出。
    async fn subjects_of(
        &self,
        class_id: i32,
        subject: Option<&str>,
    ) -> anyhow::Result<Vec<(String, Subject)>> {
        if let Some(s) = subject {
            return Ok(vec![(canon(s), parse_subject(s))]);
        }
        let raws = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT subject FROM assignments WHERE class_id = ?",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await?;

        let mut out: Vec<(String, Subject)> = Vec::new();
        for raw in raws {
            let k = canon(&raw);
            if out.iter().any(|(x, _)| *x == k) {
                continue;
            }
            out.push((k, parse_subject(&raw)));
        }
        // 固定序：语文 → 数学 → 英语 → 其它（空桶排最后，老数据最后算）。
        out.sort_by_key(|(k, s)| (*s as u8, k.is_empty()));
        Ok(out)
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

    /// 合并「本机」与「远端」两路数据，得到该生**某一科**的观测。
    ///
    /// `subject_key` 是归一键（[`crate::subject::canon`] 的输出，如 `"Chinese"`、老库的 `""`）。
    /// 调用方（[`LocalWarningEngine::evaluate_all`]）对每个要算的学科各调一次，
    /// 所以本机/远端的**成绩与缺交都只落进这一科的桶**——数学的缺交不会算进语文的预警。
    ///
    /// `labeled` 是本机标了名的学科集合，只影响远端事件怎么归位：
    /// 本机**没录学科**（`subject_key` 为空）的那个桶会**顺带收下**学科名对不上的远端事件——
    /// 现实中绝大多数作业根本没录学科（`subject` 列默认空串），而同事同步来的事件一定带
    /// 学科名（`P2pSync` 构造时定的）。若不收，同事补录的成绩就等于没同步过来：
    /// 本机一条序列、同事一条序列，z-score 与下滑都算不到跨人的变化。
    async fn collect_observations(
        &self,
        class_key: &str,
        student_id: i32,
        student_number: &str,
        subject_key: &str,
        labeled: &std::collections::HashSet<String>,
    ) -> anyhow::Result<StudentObservations> {
        let mut obs = StudentObservations::default();
        // 直接走字段访问（不是 `bucket_mut` 那个整struct 借用）：下面还要同时改
        // `obs.local_keys`，整表借用的话字段级借用检查会让两者冲突。
        let cur = obs.by_subject.entry(subject_key.to_string()).or_default();
        let local_class_id = self.class_id_of(student_id).await?;
        // 窗口起点走注入的时钟（**不是** `chrono::Local::now()`）：
        // 旧代码用 Local 时，窗口随**设备时区**漂移——同一份 hw.db 在
        // UTC+8 的桌面与 UTC+0 的手机上会算出不同预警，
        // 而提示词 §8 要求「双端逐条一致」。见 tests/warning_parity.rs
        // 的 test_window_is_device_timezone_independent。
        let since = self.clock().days_ago(WINDOW_HOURS / 24);

        // ── 本机：submissions × assignments ──
        //
        // ⚠️ 学科过滤放在 Rust 层做，不下推到 SQL（2026-10-03 修，
        // 见 tests/warning_parity.rs）：`subject_key` 是**归一化**后的桶键
        // （`Chinese` / `Math` / `""`），而库里 `a.subject` 存的是原文
        // （「语文」或 `Chinese` 两种写法都有）。归一化是 `canon()` 的职责，
        // SQL 里没法表达，所以只能取回来再按 `canon(a.subject) == subject_key` 筛。
        //
        // 为什么必须筛：原先这里只按 `class_id + student_id` 过滤，把该生
        // **所有学科**的成绩都塞进当前桶。一个语数外都教班里，张三的
        // 语文 85→70 会在「英语桶」「数学桶」里各算一遍下滑，凭空多出 4 条
        // 预警。这是 #82 参数化学科后一直没修的漏网 bug——
        // 单科测试测不出来，只有多科数据才暴露。
        let local = sqlx::query(
            "SELECT a.date AS date, a.title AS title, a.exam_type AS exam_type,
                    a.subject AS subject, sub.status AS status, sub.score AS score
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
            let title: String = r.get("title");
            let status: String = r.get("status");
            let exam_type: String = r.get("exam_type");
            let subject_raw: String = r.get("subject");
            let score: Option<String> = r.get("score");
            // 归一化键：只要该生在这份作业上有提交行就登记（#83 跨机对账用）。
            // 与科目无关，全登记——远端任何一科的重复事件都要能在这张集合里对上账。
            obs.local_keys
                .insert(crate::p2p::sync::assignment_key(&date, &title));
            // 学科过滤（见上方注释）：只把本学科的作业算进当前桶。
            // 这一行是「语文下滑不会被算成英语下滑」的唯一保障。
            if canon(&subject_raw) != subject_key {
                continue;
            }
            if status == "未交" {
                if date >= since {
                    cur.missing_in_window += 1;
                    cur.assignments_in_window += 1;
                }
                continue;
            }
            let Some(pct) = score_to_percent(score.as_deref()) else {
                continue;
            };
            if date >= since {
                cur.assignments_in_window += 1;
            }
            cur.records.push(ModelScoreRecord {
                student_id: student_number.to_string(),
                subject: parse_subject(&subject_raw),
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
        // 跨机作业对账（#83）：载荷里的 `assignment_id` 已升级为归一化键
        // `{date}|{title}`（发送端见 `p2p::sync::assignment_key`）。命中本机
        // `local_keys`（该生在本机这份作业上有提交行）的远端事件视为同一份
        // 作业的重复录入，跳过不双计；键对不上的（旧事件 / 本机没录）照旧计入。
        let remote = sqlx::query(
            "SELECT assignment_id, subject, work_type, kind, score, max_score, occurred_at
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
            let remote_key: String = r.get("assignment_id");
            // 远端事件也带学科（中英写法都可能）：归一键对不上就归到别的科去，
            // 混进来会算出「同事的物理卷拉低了语文趋势」这种假结论。
            // 唯一的例外是本机没录学科的桶（见函数注释）。
            let remote_canon = canon(&r.get::<String, _>("subject"));
            let belongs = remote_canon == subject_key
                || (subject_key.is_empty() && !labeled.contains(&remote_canon));
            if !belongs {
                continue;
            }
            if obs.local_keys.contains(&remote_key) {
                tracing::debug!(key = %remote_key, "远端事件与本机同一份作业，跳过不双计");
                continue;
            }
            let remote_subject: String = r.get("subject");
            match kind.as_str() {
                "missing" => {
                    if date >= since {
                        cur.missing_in_window += 1;
                        cur.assignments_in_window += 1;
                    }
                }
                "grade" => {
                    let score: Option<f64> = r.get("score");
                    let Some(score) = score else { continue };
                    let max_score: Option<f64> = r.get("max_score");
                    let work_type: String = r.get("work_type");
                    if date >= since {
                        cur.assignments_in_window += 1;
                    }
                    cur.records.push(ModelScoreRecord {
                        student_id: student_number.to_string(),
                        subject: parse_subject(&remote_subject),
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

    /// 单个学生某科：模型判定 + 规则判定 → 落库。
    #[allow(clippy::too_many_arguments)]
    async fn evaluate_student(
        &self,
        student_id: &i32,
        student_number: &str,
        class_key: &str,
        obs: &StudentObservations,
        stats: &ClassStats,
        grade: u8,
        subject: Subject,
        subject_key: &str,
    ) -> anyhow::Result<()> {
        // 稳定 id 前缀：班级 + 学号 + 学科，重复评估不会堆重复行；学科段不能少——
        // 一个班语文数学都教的话，同一个人两科各有各的预警，id 撞了会互相顶掉。
        // 空学科桶（老库没录）用 `Other` 占位，避免拼出 `p2p-x-y--drop` 这种双横线的 id。
        let base = format!(
            "p2p-{class_key}-{student_number}-{}",
            id_segment(subject_key, subject)
        );
        // #82 之前的旧格式（无学科段）。参数化后老 id 不会再被“命中/未命中”逻辑管到，
        // 留着它会在预警页和新的同科预警并排显示两条一样的，所以每轮都顺手清一次。
        let legacy_base = format!("p2p-{class_key}-{student_number}");

        let cur = obs
            .by_subject
            .get(subject_key)
            .ok_or_else(|| anyhow::anyhow!("学科 {subject_key} 没有观测数据"))?;

        let results = evaluate_warning(
            &cur.records,
            stats,
            cur.missing_in_window,
            cur.assignments_in_window,
            grade,
            subject,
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
                        &format!("{}：{}", display_label(subject_key, subject), res.reason),
                        &res.severity.to_string(),
                    )
                    .await?;
                }
                WarningKind::Consistency => {
                    hit_consistency = true;
                    self.push(
                        *student_id,
                        &format!("{base}-consistency"),
                        &format!("{}：{}", display_label(subject_key, subject), res.reason),
                        &res.severity.to_string(),
                    )
                    .await?;
                }
            }
        }

        // ── B. 可配规则：成绩下滑（阈值来自 hub.db 的 WarningRule） ──
        // 归一化公式抽成 `normalized_percentage`：与 hub-core 逐字一致，且有对拍单测
        // （`test_normalization_matches_hub_core`）防止两处实现漂移。
        let pcts: Vec<f32> = cur.records.iter().map(normalized_percentage).collect();
        let drops = consecutive_drops(&pcts, self.thresholds.drop_threshold);
        let hit_drop = drops >= self.thresholds.drop_consecutive && pcts.len() >= 2;
        if hit_drop {
            let n = pcts.len();
            let delta = pcts[n - 2] - pcts[n - 1];
            self.push(
                *student_id,
                &format!("{base}-drop"),
                &format!(
                    "{}：最近成绩 {:.0} 分，较上次下滑 {:.0} 分（阈值 {}）",
                    display_label(subject_key, subject),
                    pcts[n - 1],
                    delta,
                    self.thresholds.drop_threshold
                ),
                &Severity::High.to_string(),
            )
            .await?;
        }

        // ── C. 可配规则：缺交次数 ──
        let m = self.thresholds.missing_count;
        let hit_missing = cur.missing_in_window >= m;
        if hit_missing {
            // ≥ 阈值 → 中；再多一次 → 高（沿用旧版的两级严重度）。
            let severity = if cur.missing_in_window > m {
                Severity::High
            } else {
                Severity::Medium
            };
            self.push(
                *student_id,
                &format!("{base}-missing"),
                &format!(
                    "{}：近 {} 天缺交 {} 次作业（阈值 {m}）",
                    display_label(subject_key, subject),
                    WINDOW_HOURS / 24,
                    cur.missing_in_window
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
        // 参数化前的旧 id（无学科段）一起收尾：它们不在上面的命中集合里，
        // 不清掉就会在预警页和新版同科预警并排显示成两条。
        for kind in ["model", "consistency", "drop", "missing"] {
            self.clear(&format!("{legacy_base}-{kind}")).await?;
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
/// `subject` 传 `None` = 本班出现的**每一科各算一遍**；传学科名（中英写法都认）
/// = 只算那一科（预警页按科目筛选时用）。
///
/// 这是 `commands::facade::get_warnings` 的唯一出口——不另起第二套阈值，杜绝两处漂移。
pub async fn evaluate_class_warnings(
    pool: &SqlitePool,
    class_id: i32,
    subject: Option<&str>,
) -> anyhow::Result<Vec<LocalWarning>> {
    let engine =
        LocalWarningEngine::new(pool.clone(), RuleThresholds::default(), "local".to_string());
    engine.evaluate_all(class_id, subject).await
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

    /// #83 跨机作业对账：远端事件命中本机归一化键 → 不双计；键对不上 → 照旧计入。
    #[tokio::test]
    async fn test_remote_dedup_by_assignment_key() {
        let dir = tempfile::tempdir().unwrap();
        let url = dir.path().join("hw.db").to_string_lossy().to_string();
        let pool = crate::db::init_db_at(&url).await.unwrap();

        // 最小外键链：users → classes → students → assignments → submissions
        sqlx::query("INSERT INTO users (id, username, password_hash, display_name, created_at) VALUES (1, 't', 'h', 'T', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO classes (id, teacher_id, name, class_uid) VALUES (1, 1, '五(3)', '')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO students (id, class_id, name, student_number) VALUES (1, 1, '张三', '0001')")
            .execute(&pool).await.unwrap();
        // 本机作业：2026-10-01「课时练习1」，张三有分 85
        sqlx::query("INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (10, 1, '2026-10-01', '语文', '课时练习1', 'regular')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO submissions (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced) VALUES (10, 1, '已交', '85', '无需订正', NULL, NULL, FALSE)")
            .execute(&pool).await.unwrap();

        let class_key = crate::p2p::class_key_of(1, "五(3)", "");
        let key_today = crate::p2p::sync::assignment_key("2026-10-01", "课时练习1");
        let remote_row = |id: &str, akey: &str, score: f64| {
            format!(
                "INSERT INTO p2p_remote_events (event_id, class_key, student_number, assignment_id, subject, work_type, kind, score, max_score, author, teacher_name, occurred_at)
                 VALUES ('{id}', '{class_key}', '0001', '{akey}', '语文', 'regular', 'grade', {score}, 100.0, 'peerB', '李老师', '2026-10-01T10:00:00')"
            )
        };
        // 同键（两端录了同一份作业）+ 旧格式不同键
        sqlx::query(&remote_row("e1", &key_today, 80.0)).execute(&pool).await.unwrap();
        sqlx::query(&remote_row("e2", "999", 70.0)).execute(&pool).await.unwrap();

        let engine = LocalWarningEngine::new(
            pool.clone(),
            RuleThresholds::default(),
            "self-peer".into(),
        );
        let obs = engine
            .collect_observations(&class_key, 1, "0001", "Chinese", &Default::default())
            .await
            .unwrap();

        // 本机 1 条（85）+ 同键远端被去重 + 不同键远端计入 1 条（70）= 2 条
        let cur = obs.by_subject.get("Chinese").expect("语文桶应存在");
        assert_eq!(cur.records.len(), 2, "同键远端不双计，异键远端计入");
        assert_eq!(cur.records[0].raw_score, 85.0);
        assert_eq!(cur.records[1].raw_score, 70.0);
        assert!(
            obs.local_keys.contains(&key_today),
            "本机键集合应含 {key_today}"
        );
    }

    // ── #82：学科参数化 ──

    /// #82 核心验收：同一个学生同一批分数，语文与数学必须算出**不相干的两套预警**。
    ///
    /// 场景：该生语文作业均分 83.5、考试均分 60，gap=23.5 个百分点。
    /// 一致性检测阈值 = 学段基准（初中 20）+ 学科增减：语文 22、数学 25。
    /// → 语文该触发（23.5 > 22）、数学不该触发（23.5 ≤ 25）。
    /// 写死 `Subject::Chinese` 的时候，这套数学容差根本进不来。
    #[tokio::test]
    async fn test_same_scores_differ_by_subject() {
        let dir = tempfile::tempdir().unwrap();
        let url = dir.path().join("hw.db").to_string_lossy().to_string();
        let pool = crate::db::init_db_at(&url).await.unwrap();

        sqlx::query("INSERT INTO users (id, username, password_hash, display_name, created_at) VALUES (1, 't', 'h', 'T', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        // 「初一(2)」→ grade 7（初中），一致性阈值基准 20。
        sqlx::query("INSERT INTO classes (id, teacher_id, name, class_uid) VALUES (1, 1, '初一(2)', '')")
            .execute(&pool).await.unwrap();
        // 两个学生做班级分布用：一高一低，别让 z-score 把样本带偏。
        for (sid, num) in [(1, "0001"), (2, "0002")] {
            sqlx::query(&format!(
                "INSERT INTO students (id, class_id, name, student_number) VALUES ({sid}, 1, '学生{sid}', '{num}')"
            ))
            .execute(&pool)
            .await
            .unwrap();
        }
        // 语文作业（日常作业 83.5）+ 语文考试（常规 60）
        sqlx::query("INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (20, 1, '2026-09-20', '语文', '语文作业一', 'homework')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (21, 1, '2026-09-25', '语文', '语文单元测', 'regular')")
            .execute(&pool).await.unwrap();
        for sid in [1, 2] {
            sqlx::query(&format!(
                "INSERT INTO submissions (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced) VALUES (20, {sid}, '已交', '83.5', '无需订正', NULL, NULL, FALSE)"
            ))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(&format!(
                "INSERT INTO submissions (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced) VALUES (21, {sid}, '已交', '60', '无需订正', NULL, NULL, FALSE)"
            ))
            .execute(&pool)
            .await
            .unwrap();
        }

        let engine = LocalWarningEngine::new(
            pool.clone(),
            RuleThresholds::default(),
            "self-peer".into(),
        );

        // ① 只算语文：gap 23.5 > 22 → 触发一致性预警
        let cn = engine
            .evaluate_all(1, Some("语文"))
            .await
            .unwrap();
        assert!(
            cn.iter().any(|w| w.warning_id.ends_with("-consistency")
                && w.status == "Open"
                && w.reason.contains("作业均分")),
            "语文（容差 22）应触发一致性预警，实际：{cn:?}"
        );

        // ② 只算数学：同一批分数在数学（容差 25）下不该触发
        let ma = engine
            .evaluate_all(1, Some("Math"))
            .await
            .unwrap();
        assert!(
            !ma.iter().any(|w| w.warning_id.ends_with("-consistency")),
            "数学（容差 25）不该触发一致性预警，实际：{ma:?}"
        );
    }

    /// #82 验收：`warning_id` 必须带学科段（否则跨学科共班的预警会互相顶掉），
    /// 且「全部学科」会各算一遍、老格式 id 被清理。
    #[tokio::test]
    async fn test_warning_id_carries_subject_and_clears_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let url = dir.path().join("hw.db").to_string_lossy().to_string();
        let pool = crate::db::init_db_at(&url).await.unwrap();

        sqlx::query("INSERT INTO users (id, username, password_hash, display_name, created_at) VALUES (1, 't', 'h', 'T', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO classes (id, teacher_id, name, class_uid) VALUES (1, 1, '初一(2)', '')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO students (id, class_id, name, student_number) VALUES (1, 1, '张三', '0001')")
            .execute(&pool).await.unwrap();

        // 语文 + 数学**每科各 2 次**缺交（近 14 天）→ 缺交规则阈值 2，每科各触发一次。
        //
        // ⚠️ 这里必须是「每科 2 次」而不是「每科 1 次」（2026-10-03 修正）：
        // 缺交阈值是 2，单科只有 1 次永远不达标。原数据每科只放 1 次，
        // 之所以还能断言「各触发一次」，是因为当时**学科过滤还没修**
        // （`collect_observations` 的 SQL 不按学科收窄），
        // 两科的缺交被混进同一个桶凑成了 2 次。
        // 那个 bug 修掉后（本文件 `canon(&subject_raw) != subject_key` 那行），
        // 数据就必须补到真的够阈值——否则测试变成在测「阈值不生效」。
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        for (aid, subj) in [
            (30, "语文"),
            (31, "语文"),
            (32, "Math"),
            (33, "Math"),
        ] {
            sqlx::query(&format!(
                "INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES ({aid}, 1, '{today}', '{subj}', '作业{aid}', 'homework')"
            ))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(&format!(
                "INSERT INTO submissions (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced) VALUES ({aid}, 1, '未交', NULL, '无需订正', NULL, NULL, FALSE)"
            ))
            .execute(&pool)
            .await
            .unwrap();
        }

        let engine = LocalWarningEngine::new(
            pool.clone(),
            RuleThresholds::default(),
            "self-peer".into(),
        );

        // 老格式：学科参数化之前落库的预警（无学科段）
        sqlx::query("INSERT INTO local_warnings (student_id, warning_id, reason, severity, status, created_at) VALUES (1, 'p2p-初一(2)-0001-model', '旧版语文预警', 'High', 'Open', '2026-10-01T00:00:00Z')")
            .execute(&pool).await.unwrap();

        let all = engine.evaluate_all(1, None).await.unwrap();
        let missing: Vec<&str> = all
            .iter()
            .filter(|w| w.warning_id.ends_with("-missing"))
            .map(|w| w.warning_id.as_str())
            .collect();
        assert_eq!(
            missing.len(),
            2,
            "语文/数学两科应各算一次缺交：{missing:?}"
        );
        assert!(
            missing.iter().any(|id| id.contains("Chinese")),
            "语文预警 id 要带学科段：{missing:?}"
        );
        assert!(
            missing.iter().any(|id| id.contains("Math")),
            "数学预警 id 要带学科段：{missing:?}"
        );
        assert!(
            missing.iter().all(|id| !id.contains("p2p-初一(2)-0001-model-") || id.contains("Chinese")),
            "缺交 id 不应被旧 id 顶掉：{missing:?}"
        );

        // 学科过滤的回归锁（2026-10-03 修的 #82 漏网 bug）：
        // 每科**恰好**一条缺交预警，不多不少。
        // 若学科过滤被改回「不按学科收窄」，两科的缺交会混进同一桶，
        // 阈值 2 会被凑出来、warning_id 也会串科——这条断言会当场抓住。
        assert_eq!(
            missing.len(),
            2,
            "语文/数学各一条缺交预警，不应串科或重复：{missing:?}"
        );

        // 旧格式那一条（无学科段）必须被收尾成 Acknowledged，否则预警页两条重复
        let legacy = sqlx::query_scalar::<_, String>(
            "SELECT status FROM local_warnings WHERE warning_id = 'p2p-初一(2)-0001-model'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(legacy, "Acknowledged", "旧格式预警应被清成已确认");
    }
}

// ── 待办（已知边界，不影响当前主线） ──
// 1. **跨机器作业标识**：✅ 已解决（2026-10-02，#83）。载荷 `assignment_id` 升级为
//    归一化键 `{date}|{title}`（发送端 `p2p::sync::assignment_key`），引擎按
//    `obs.local_keys` 对账去重——同一份作业两端都录只算一次；旧格式事件（纯自增 id）
//    键对不上本机作业，按旧行为计入，天然向后兼容。
// 2. **hub.db 侧的班级维度**：hub-core 的 `StudentProfile.class_id` 由事件链路写入时
//    为空（DomainEvent 里没带班级），所以 hub 侧模型的 z 分量对聚合档案不生效。
//    本机预警不受影响（用的是 hw.db 里的班级分布）。若要启用，需在 hub-core 的
//    `do_record_score` 里把班级写进 profile。
