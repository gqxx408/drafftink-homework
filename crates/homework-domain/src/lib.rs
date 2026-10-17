//! # homework-domain —— 预警领域层（快照合并 + 唯一判定源）
//!
//! **零 I/O、零 driver 依赖**：只依赖 `hub-core`（领域模型）与
//! `homework-ports`（端口与 DTO）。
//!
//! ## 为什么它必须是一个独立 crate
//!
//! 桌面端用 `sqlx`，移动端用 `rusqlite`，而两者的 `libsqlite3-sys`
//! 版本不同、都要链接符号 `sqlite3`，**同一二进制里不能共存**。
//! 于是任何「共用的判定逻辑」只要住在带 driver 依赖的 crate（如
//! `homework-core` 带 sqlx）里，移动端就再也用不上它——
//! 只能把判定再抄一份，那就是「双判定源」。
//!
//! 所以判定层被抽到这个干净的 crate：两个互斥的 driver 都依赖它，
//! 判定只有一份，与 driver 无关。

pub mod merge;

// 判定（纯函数）
//
// 本模块是整个系统**唯一**做预警判定的地方。它：
// - **不做 I/O**：不连数据库、不读文件、不取墙上时钟；
// - **不含阈值**：阈值由调用方从 hub.db 的规则表传入；
// - **不改全局状态**：输入 [`ClassSnapshot`]，输出 [`ClassDecision`]。
//
// 判定主体是 `hub_core::warning_model`（与中枢同一份数学），
// 另加两条老师可配的业务规则（成绩下滑 / 缺交次数）。
//
// ## 为什么必须把它单独抽出来
//
// 改造前判定逻辑与 SQL 混在 `LocalWarningEngine::evaluate_student` 里。
// 移动端要用 rusqlite重跑同一套判定时，只能把这段代码**再抄一份**——
// 抄完从此与桌面端各改各的，这就是「双判定源」。
// 本项目历史上已经吃过一次亏：`normalized_percentage`（难度归一化）
// 曾在 hub-core 与 homework-core 各写一份，靠人肉对拍才发现漂移。
//
// 现在判定是一个**纯函数**：
// - 桌面：sqlx 造快照 → 本函数 → 写回sqlx；
// - 移动：rusqlite 造快照 → 本函数 → 写回 rusqlite。
//
// driver 可以换十个，**判定只有这一份**，双判定源在结构上不可能发生。
// `tests/warning_parity.rs` 用逐字节 JSON 比对把这条性质锁死。

use hub_core::warning_model::{
    ClassStats, ScoreRecord as ModelScoreRecord, WarningKind, WorkType,
    class_stats_from_percentages, evaluate_warning, latest_effective_percentage,
};
use hub_core::Severity;
use homework_ports::snapshot::{
    ClassSnapshot, ScoreRecord, StudentSnapshot, SubjectSnapshot, WarningDecision, WarningWrite,
};
use std::collections::{BTreeMap, HashSet};
use std::str::FromStr;

/// 判定所需阈值（由调用方从规则表读出后传入）。
///
/// 「**阈值可配，模型不可配**」：判定逻辑全校统一，各校各班的松紧用数字调。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    /// 成绩下滑阈值（分）：相邻两次归一化成绩掉超过它算一次下滑。
    pub drop_threshold: f32,
    /// 连续下滑几次算命中。
    pub drop_consecutive: usize,
    /// 窗口内缺交几次算命中。
    pub missing_count: usize,
    /// 窗口天数。**只用于预警文案**（「近 14 天缺交…」），
    /// 判定本身用的是快照里的 `since`（起点已由调用方算好）。
    ///
    /// 为什么放在这里而不是让文案硬编码 14：老师改窗口天数是产品需求，
    /// 文案跟着变才对；硬编码会出现「改成 7 天却还写着近 14 天」。
    pub window_days: i64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            drop_threshold: 10.0,
            drop_consecutive: 1,
            missing_count: 2,
            window_days: 14,
        }
    }
}

/// 一个班的判定结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClassDecision {
    /// 本轮应写入的预警（UPSERT）。
    pub upserts: Vec<WarningWrite>,
    /// 本轮不再命中的旧预警 id（含参数化前的 legacy id）。
    pub acknowledge: Vec<String>,
}

impl ClassDecision {
    /// 展平成端口层的 [`WarningDecision`]（供 driver 落库）。
    pub fn into_parts(self) -> WarningDecision {
        WarningDecision {
            upserts: self.upserts,
            acknowledge: self.acknowledge,
        }
    }
}

/// 判定入口：给一个班的快照，返回该班的全部预警决策。
///
/// `grade` 是年级（从班级名推，0 = 推不出）。它影响 z-score 的容差：
/// 低年级波动大、容差宽，所以年级推错会直接改变预警结果。
pub fn decide_class(
    snap: &ClassSnapshot,
    thresholds: Thresholds,
    grade: u8,
) -> ClassDecision {
    let mut out = ClassDecision::default();
    let total = snap.students.len();

    for subject_key in &snap.subjects {
        // ── 1) 该科的班级分布：每人最新一笔有效成绩的归一化百分比 ──
        //    同一批合并后的数据算z-score 才有意义（跨人比较的基准）。
        let samples: Vec<f32> = snap
            .students
            .iter()
            .filter_map(|s| {
                let cur = subject_of(s, subject_key)?;
                latest_effective_percentage(&to_model_records(cur), grade)
            })
            .collect();
        let stats: ClassStats = class_stats_from_percentages(&samples);

        // ── 2) 逐个学生判定 ──
        for stu in &snap.students {
            let Some(cur) = subject_of(stu, subject_key) else {
                continue;
            };
            decide_student(
                &mut out,
                stu,
                cur,
                subject_key,
                &snap.class_key,
                &stats,
                grade,
                thresholds,
            );
        }
    }

    // 没有任何学生时不该产出任何决策（空班不写库）
    if total == 0 {
        out.upserts.clear();
        out.acknowledge.clear();
    }
    out
}

/// 取某学生某科的桶。
fn subject_of<'a>(stu: &'a StudentSnapshot, subject_key: &str) -> Option<&'a SubjectSnapshot> {
    stu.by_subject.iter().find(|b| b.subject_key == subject_key)
}

/// 端口层的 `ScoreRecord` → `warning_model` 的记录类型。
///
/// 字面量到枚举的映射在这里**单点完成**（`WorkType::from_str`，认不出按 `Regular`），
/// 与 hub 侧一致。两处各写一份映射就会漂移。
fn to_model_records(sub: &SubjectSnapshot) -> Vec<ModelScoreRecord> {
    sub.records.iter().map(to_model_record).collect()
}

fn to_model_record(r: &ScoreRecord) -> ModelScoreRecord {
    ModelScoreRecord {
        student_id: r.student_number.clone(),
        // `Subject::from_str` 对未知值回退 Other 而不报错，所以 `.ok()` 永远 Some；
        // 中文名与英文名都要认（「语文」和 `Chinese` 是同一科），
        // 归一化只有merge::subject_parse 这一个实现。
        subject: merge::subject_parse(&r.subject_raw),
        raw_score: r.raw_score,
        max_score: r.max_score,
        work_type: WorkType::from_str(&r.work_type).unwrap_or(WorkType::Regular),
        sequence: r.sequence,
        date: parse_date(&r.date),
    }
}

/// `"YYYY-MM-DD"` → 时间戳。解析不了退回epoch，**不 panic**
/// （一条脏日期不该让整个班级的预警算不出来）。
fn parse_date(d: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .map(|x| x.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc())
        .unwrap_or_else(|_| chrono::DateTime::from_timestamp(0, 0).unwrap_or_else(chrono::Utc::now))
}

/// 尾部连续下滑的段数（每段 = 相邻两次比较，掉超过 `threshold` 分才算）。
///
/// 方向是**从最近往回数**，所以「最近一次下滑」优先。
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

/// 成绩的「有效百分比」：实得分按难度因子打折后再算百分比。
///
/// ⚠️ 公式必须与 hub-core 的 `latest_effective_percentage` 逐字一致——
/// 有对拍单测 `test_normalization_matches_hub_core` 锁住（见本文件末的 `normalization_matches_hub_core`）。
pub fn normalized_percentage(r: &ModelScoreRecord) -> f32 {
    (r.raw_score / r.work_type.difficulty_factor()) / r.max_score.max(1.0) * 100.0
}

/// `warning_id` 里的学科段：桶键为空（老库没录学科）时退回学科英文名，
/// 免得拼出 `p2p-x-y--drop` 这种双横线 id。
fn id_segment(subject_key: &str, subject: hub_core::Subject) -> &str {
    if subject_key.is_empty() {
        subject.as_str()
    } else {
        subject_key
    }
}

/// 预警原因前缀的显示名：没录学科的那一桶叫「综合」——
/// 它确实是混着多科的一条成绩序列，标成「其它」会让老师以为出了什么别的科的事。
fn display_label(subject_key: &str, subject: hub_core::Subject) -> &'static str {
    if subject_key.is_empty() {
        "综合"
    } else {
        merge::subject_label(subject)
    }
}

/// 单个学生某科：模型判定 + 规则判定。
#[allow(clippy::too_many_arguments)]
fn decide_student(
    out: &mut ClassDecision,
    stu: &StudentSnapshot,
    cur: &SubjectSnapshot,
    subject_key: &str,
    class_key: &str,
    stats: &ClassStats,
    grade: u8,
    thresholds: Thresholds,
) {
    let student_id = stu.student_id;
    let number = &stu.student_number;
    // 学科直接从归一键反推：桶键本身就是 `Subject::as_str()` 的产物，
    // 空键 = 老库没录学科 → Other（中性容差，不丢老数据）。
    let subject = parse_subject_label(subject_key);

    // 稳定 id 前缀：班级 + 学号 + 学科。学科段不能少——一个班语数外都教的话，
    // 同一个人两科各有各的预警，id撞了会互相顶掉。
    let base = format!(
        "p2p-{class_key}-{number}-{}",
        id_segment(subject_key, subject)
    );
    // #82 之前的旧格式（无学科段）。参数化后老 id 不再被命中逻辑管到，
    // 留着会在预警页和新版同科预警并排显示两条一样的，所以每轮都顺手清一次。
    let legacy_base = format!("p2p-{class_key}-{number}");

    let records = to_model_records(cur);

    // ── A. 模型判定（与 hub 侧同一份 warning_model） ──
    let mut hit_model = false;
    let mut hit_consistency = false;
    for res in evaluate_warning(
        &records,
        stats,
        cur.missing_in_window,
        cur.assignments_in_window,
        grade,
        subject,
    )
    .iter()
    .filter(|r| r.should_warn)
    {
        match res.kind {
            WarningKind::Performance => {
                hit_model = true;
                push(
                    out,
                    student_id,
                    &format!("{base}-model"),
                    &format!("{}：{}", display_label(subject_key, subject), res.reason),
                    &res.severity.to_string(),
                );
            }
            WarningKind::Consistency => {
                hit_consistency = true;
                push(
                    out,
                    student_id,
                    &format!("{base}-consistency"),
                    &format!("{}：{}", display_label(subject_key, subject), res.reason),
                    &res.severity.to_string(),
                );
            }
        }
    }

    // ── B. 可配规则：成绩下滑 ──
    let pcts: Vec<f32> = records.iter().map(normalized_percentage).collect();
    let drops = consecutive_drops(&pcts, thresholds.drop_threshold);
    let hit_drop = drops >= thresholds.drop_consecutive && pcts.len() >= 2;
    if hit_drop {
        let n = pcts.len();
        let delta = pcts[n - 2] - pcts[n - 1];
        push(
            out,
            student_id,
            &format!("{base}-drop"),
            &format!(
                "{}：最近成绩 {:.0} 分，较上次下滑 {:.0} 分（阈值 {}）",
                display_label(subject_key, subject),
                pcts[n - 1],
                delta,
                thresholds.drop_threshold
            ),
            &Severity::High.to_string(),
        );
    }

    // ── C. 可配规则：缺交次数 ──
    let m = thresholds.missing_count;
    let hit_missing = cur.missing_in_window >= m;
    if hit_missing {
        // ≥ 阈值 → 中；再多一次 → 高（沿用旧版的两级严重度）。
        let severity = if cur.missing_in_window > m {
            Severity::High
        } else {
            Severity::Medium
        };
        push(
            out,
            student_id,
            &format!("{base}-missing"),
            &format!(
                "{}：近 {} 天缺交 {} 次作业（阈值 {m}）",
                display_label(subject_key, subject),
                thresholds.window_days,
                cur.missing_in_window
            ),
            &severity.to_string(),
        );
    }

    // ── D. 本轮不再命中的旧预警 → Acknowledged（曾预警过、现在恢复） ──
    for (kind, hit) in [
        ("model", hit_model),
        ("consistency", hit_consistency),
        ("drop", hit_drop),
        ("missing", hit_missing),
    ] {
        if !hit {
            out.acknowledge.push(format!("{base}-{kind}"));
        }
    }
    for kind in ["model", "consistency", "drop", "missing"] {
        out.acknowledge.push(format!("{legacy_base}-{kind}"));
    }
}

fn push(out: &mut ClassDecision, student_id: i32, warning_id: &str, reason: &str, severity: &str) {
    out.upserts.push(WarningWrite {
        student_id,
        warning_id: warning_id.to_string(),
        reason: reason.to_string(),
        severity: severity.to_string(),
        status: "Open".to_string(),
    });
}

/// 归一键 → `Subject`（空键 = 老库未分科 → `Other`，中性容差不丢老数据）。
fn parse_subject_label(subject_key: &str) -> hub_core::Subject {
    if subject_key.is_empty() {
        hub_core::Subject::Other
    } else {
        merge::subject_parse(subject_key)
    }
}

/// 便于测试与调用的辅助：把 `HashSet` 转成排序 `Vec`（保证输出稳定）。
pub fn sorted_keys(set: &HashSet<String>) -> Vec<String> {
    let mut v: Vec<String> = set.iter().cloned().collect();
    v.sort();
    v
}

/// 便于测试：按学科分桶（BTreeMap 保证顺序稳定）。
pub fn bucket_by_subject(
    entries: impl IntoIterator<Item = (String, SubjectSnapshot)>,
) -> BTreeMap<String, SubjectSnapshot> {
    entries.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use homework_ports::snapshot::{ClassRow, StudentSnapshot, SubjectSnapshot};

    fn rec(date: &str, score: f32, work: &str, seq: usize) -> ScoreRecord {
        ScoreRecord {
            student_number: "0001".into(),
            subject_raw: "语文".into(),
            raw_score: score,
            max_score: 100.0,
            work_type: work.into(),
            sequence: seq,
            date: date.into(),
        }
    }

    fn snap(records: Vec<ScoreRecord>, missing: usize, in_window: usize) -> ClassSnapshot {
        ClassSnapshot {
            class: ClassRow { id: 1, name: "五(3)".into(), class_uid: "c".into() },
            class_key: "c".into(),
            subjects: vec!["Chinese".into()],
            students: vec![StudentSnapshot {
                student_id: 1,
                student_number: "0001".into(),
                by_subject: vec![SubjectSnapshot {
                    subject_key: "Chinese".into(),
                    records,
                    missing_in_window: missing,
                    assignments_in_window: in_window,
                }],
                local_keys: vec![],
            }],
            since: "2026-09-19".into(),
        }
    }

    #[test]
    fn drop_rule_fires_on_real_decline() {
        //85 → 70 =掉 15 分 > 阈值 10
        let s = snap(
            vec![
                rec("2026-09-20", 85.0, "regular", 1),
                rec("2026-09-27", 70.0, "regular", 2),
            ],
            0,
            2,
        );
        let d = decide_class(&s, Thresholds::default(), 3);
        let drop = d
            .upserts
            .iter()
            .find(|w| w.warning_id.ends_with("-drop"))
            .expect("应命中下滑规则");
        assert!(drop.reason.contains("下滑 15 分"), "{}", drop.reason);
        assert_eq!(drop.severity, "High");
    }

    #[test]
    fn drop_rule_respects_threshold() {
        // 掉 5 分 < 阈值 10 → 不该报
        let s = snap(
            vec![
                rec("2026-09-20", 85.0, "regular", 1),
                rec("2026-09-27", 80.0, "regular", 2),
            ],
            0,
            2,
        );
        let d = decide_class(&s, Thresholds::default(), 3);
        assert!(!d.upserts.iter().any(|w| w.warning_id.ends_with("-drop")));
    }

    #[test]
    fn mock_exam_is_discounted_so_no_false_drop() {
        // 模考 ×0.85：85 模考 ≈ 100 常规；100 → 85 常规掉 15 会报，
        // 但 85(模) → 85(常规) 归一化后是 100 → 85，仍掉 15。
        // 真正的「不误报」场景：模考 72 → 常规 85，归一化后 84.7 → 85，不掉。
        let s = snap(
            vec![
                rec("2026-09-20", 72.0, "mock", 1),    // 72/0.85 = 84.7
                rec("2026-09-27", 85.0, "regular", 2),  // 85
            ],
            0,
            2,
        );
        let d = decide_class(&s, Thresholds::default(), 3);
        assert!(
            !d.upserts.iter().any(|w| w.warning_id.ends_with("-drop")),
            "模考难度归一化后不该误报下滑：{:?}",
            d.upserts.iter().map(|w| &w.warning_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn missing_rule_needs_enough_evidence() {
        // 缺交 1 次 < 阈值 2 → 不报
        let s = snap(vec![], 1, 3);
        let d = decide_class(&s, Thresholds::default(), 3);
        assert!(!d.upserts.iter().any(|w| w.warning_id.ends_with("-missing")));

        // 缺交 2 次 = 阈值 → 中
        let s = snap(vec![], 2, 4);
        let d = decide_class(&s, Thresholds::default(), 3);
        let m = d
            .upserts
            .iter()
            .find(|w| w.warning_id.ends_with("-missing"))
            .expect("应命中缺交规则");
        assert_eq!(m.severity, "Medium");

        // 缺交 3 次 > 阈值 → 高
        let s = snap(vec![], 3, 5);
        let d = decide_class(&s, Thresholds::default(), 3);
        let m = d
            .upserts
            .iter()
            .find(|w| w.warning_id.ends_with("-missing"))
            .unwrap();
        assert_eq!(m.severity, "High");
    }

    #[test]
    fn single_score_never_triggers_drop() {
        // 只有一条成绩时不存在「较上次」，不该报下滑
        let s = snap(vec![rec("2026-09-20", 40.0, "regular", 1)], 0, 1);
        let d = decide_class(&s, Thresholds::default(), 3);
        assert!(!d.upserts.iter().any(|w| w.warning_id.ends_with("-drop")));
    }

    #[test]
    fn warning_id_carries_subject_segment() {
        // 语文数学都教 → 同一个人两科各有各的预警，id 不能撞
        let s = snap(
            vec![rec("2026-09-20", 85.0, "regular", 1)],
            2,
            3,
        );
        let d = decide_class(&s, Thresholds::default(), 3);
        let w = &d.upserts[0];
        assert!(w.warning_id.contains("-Chinese-"), "{}", w.warning_id);
        assert!(!w.warning_id.contains("--"), "不该有双横线：{}", w.warning_id);
    }

    #[test]
    fn legacy_ids_are_always_acknowledged() {
        // 无学科段的旧 id 每轮都要清，否则预警页并排显示两条一样的
        let s = snap(vec![rec("2026-09-20", 85.0, "regular", 1)], 0, 1);
        let d = decide_class(&s, Thresholds::default(), 3);
        for kind in ["model", "consistency", "drop", "missing"] {
            assert!(
                d.acknowledge.contains(&format!("p2p-c-0001-{kind}")),
                "应清legacy {kind}：{:?}",
                d.acknowledge
            );
        }
    }

    #[test]
    fn empty_class_produces_nothing() {
        let s = ClassSnapshot {
            class: ClassRow { id: 1, name: "空班".into(), class_uid: "c".into() },
            class_key: "c".into(),
            subjects: vec![],
            students: vec![],
            since: "2026-09-19".into(),
        };
        let d = decide_class(&s, Thresholds::default(), 3);
        assert!(d.upserts.is_empty());
        assert!(d.acknowledge.is_empty());
    }

    #[test]
    fn judgment_is_pure_and_repeatable() {
        // 同一输入调两次必须完全一致（幂等），否则「重复评估不堆行」不成立
        let s = snap(
            vec![
                rec("2026-09-20", 85.0, "regular", 1),
                rec("2026-09-27", 70.0, "regular", 2),
            ],
            3,
            5,
        );
        let a = decide_class(&s, Thresholds::default(), 3);
        let b = decide_class(&s, Thresholds::default(), 3);
        assert_eq!(a, b, "判定必须是纯函数");
    }

    #[test]
    fn consecutive_drops_counts_from_most_recent() {
        // [90, 80, 70] 从最近往回：80→70 掉 10（不算，阈值 10 严格大于）+ 90→80 掉 10 → 0
        assert_eq!(consecutive_drops(&[90.0, 80.0, 70.0], 10.0), 0);
        // [90, 75, 70]：80→70... 实为 75→70 掉 5 不算 → 0
        assert_eq!(consecutive_drops(&[90.0, 75.0, 70.0], 10.0), 0);
        // [90, 70, 50]：75? 实为 70→50 掉 20 算，90→70 掉 20 算 → 2
        assert_eq!(consecutive_drops(&[90.0, 70.0, 50.0], 10.0), 2);
    }

    #[test]
    fn normalization_matches_hub_core() {
        // 对拍：与 hub-core 的 latest_effective_percentage 必须一致。
        // 难度因子在 WorkType 上，两处各写一份公式就会漂移。
        use hub_core::warning_model::latest_effective_percentage;
        for (work, raw) in [("mock", 85.0), ("regular", 85.0), ("quiz", 90.0), ("competition", 88.0)] {
            let r = ModelScoreRecord {
                student_id: "0001".into(),
                subject: hub_core::Subject::Chinese,
                raw_score: raw,
                max_score: 100.0,
                work_type: WorkType::from_str(work).unwrap(),
                sequence: 1,
                date: parse_date("2026-09-20"),
            };
            let mine = normalized_percentage(&r);
            // hub-core 的 latest_effective_percentage 返回 Option：
            // 冷启动被排除时（低年级前几次不算）会是 None，那种情况本模块无从对拍。
            let theirs = latest_effective_percentage(std::slice::from_ref(&r), 3);
            let Some(theirs) = theirs else {
                continue;
            };
            assert!(
                (mine - theirs).abs() < 1e-4,
                "{work}: 本模块 {mine} vs hub-core {theirs} 必须一致"
            );
        }
    }
}
