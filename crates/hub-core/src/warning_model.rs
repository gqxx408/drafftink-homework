//! # 年级/学段/学科感知 + 回家作业一致性检测 预警数学模型
//!
//! 在原有 5 机制（z-score / 难度系数 / 冷启动 / 回归斜率 / 缺交率）之上，新增：
//! - **学段（上海 5+4）感知**：小学 1-5、初中 6-9（预初也是初中起点）、高中 10-12；
//! - **学科感知**：语数外波动特性不同，阈值按学科微调；
//! - **回家作业（Homework）一致性检测**：无人监考，作业显著高于考试时提示关注独立性。
//!
//! 该模块是**纯计算**，不含 I/O：所有输入由调用方（事件链路）从 Store 汇聚后传入。
//!
//! ## ⚠️ 伦理红线
//! 一致性检测**只能提示关注，绝不能认定抄袭**：
//! - 严重度强制为 `Medium`（不会升级到 `High`）；
//! - 措辞严格中性，只用「作业与考试表现差异显著，建议关注作业独立性」这类表述；
//! - 严禁出现「确认抄袭 / 作弊 / 代写」等定性词汇；
//! - 阈值宁可保守（漏报优于误报）；`gap` 为负（考试好于作业）一律不触发。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::models::{Severity, Subject};

/// 学段（上海 5+4 学制）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Primary, // 1-5
    Junior, // 6-9（6 年级 = 预初 = 初中起点）
    Senior, // 10-12
}

impl Stage {
    pub fn from_grade(grade: u8) -> Self {
        match grade {
            1..=5 => Stage::Primary,
            6..=9 => Stage::Junior,
            10..=12 => Stage::Senior,
            // 0/未知年级：按普通小学后段处理，不触发学段起始冷启动排除。
            _ => Stage::Primary,
        }
    }

    /// 学段起始年级：小学=1、初中=6（预初）、高中=10。
    pub fn entry_grade(&self) -> u8 {
        match self {
            Stage::Primary => 1,
            Stage::Junior => 6,
            Stage::Senior => 10,
        }
    }
}

/// 考核类型 → 难度系数映射（原 `ExamType` 更名而来，新增「回家作业」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkType {
    Homework, // 回家作业：日常主项，难度 = 1.0（与常规同级，见 difficulty_factor）
    Quiz, // 随堂测，难度 = 0.9
    #[default]
    Regular, // 常规考试，难度 = 1.0
    Mock, // 模考，难度 = 0.85（分数虚高，需打折）
    Midterm, // 期中考试，难度 = 1.0（与期末同级）
    Final, // 期末考试，难度 = 1.0
    Competition, // 竞赛，难度 = 1.2
}

impl WorkType {
    /// 难度系数：归一化时用 `raw_score / difficulty_factor()`。
    ///
    /// 语义：系数 = 该类型"拿到同样原始分"相对于常规考试的含金量。
    /// 系数 < 1（如模考 0.85）→ 原始分被抬高，等效于常规考试里更高的分。
    ///
    /// **为什么 Homework = 1.0（历史值 0.8 已改）**：
    /// 1. 回家作业是老师录入量最大的类型，是趋势的主干。若给它单独的打折系数，
    ///    会和其他类型一起出现在同一条成绩序列里，于是**"常规作业 → 回家作业"的类型切换
    ///    会凭空造出一次下滑**（80 分常规 = 80，80 分回家作业 = 100），
    ///    把"老师换了个作业类型"误报成"学生退步"；
    /// 2. 回家作业的"无监考"特性由**一致性检测**（`is_exam() == false` +
    ///    `consistency_check`）单独负责，不需要再用难度系数重复表达一次。
    ///
    /// 如需恢复"回家作业打折"，改回 0.8 即可，但请同时确认上面第 1 条误报不会回归。
    pub fn difficulty_factor(&self) -> f32 {
        match self {
            WorkType::Homework => 1.0,
            WorkType::Quiz => 0.9,
            WorkType::Regular => 1.0,
            WorkType::Mock => 0.85,
            WorkType::Midterm => 1.0,
            WorkType::Final => 1.0,
            WorkType::Competition => 1.2,
        }
    }

    /// 中枢约定的字符串形式（全小写；与 [`FromStr`] 互为逆运算）。
    ///
    /// 为什么必须有它：wire 上写的 `work_type` 必须与解析端认得的字面量一一对应，
    /// 否则"发送端写 A、接收端认 B"会让难度归一化静默失效（解析失败回退 Regular）。
    /// FromStr 对未知值容错回退，是**收端**的兜底；发端必须用这里的标准写法。
    pub fn as_str(&self) -> &'static str {
        match self {
            WorkType::Homework => "homework",
            WorkType::Quiz => "quiz",
            WorkType::Regular => "regular",
            WorkType::Mock => "mock",
            WorkType::Midterm => "midterm",
            WorkType::Final => "final",
            WorkType::Competition => "competition",
        }
    }

    /// 是否为「有监考/可信度较高的考试」：Regular / Mock / Midterm / Final / Competition。
    /// Homework 与 Quiz 无人监考或短测，不计入考试平均。
    pub fn is_exam(&self) -> bool {
        matches!(
            self,
            WorkType::Regular
                | WorkType::Mock
                | WorkType::Midterm
                | WorkType::Final
                | WorkType::Competition
        )
    }
}

/// 从字符串解析考核类型；未知值回退为常规考试（保持容错）。
impl FromStr for WorkType {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "homework" => WorkType::Homework,
            "quiz" => WorkType::Quiz,
            "mock" => WorkType::Mock,
            "midterm" => WorkType::Midterm,
            "final" => WorkType::Final,
            "competition" => WorkType::Competition,
            _ => WorkType::Regular,
        })
    }
}

/// 学段起始冷启动：该生在学段起始年级（1/6/10）的第 1 次成绩不算数，需排除。
/// 也保留扩展位：新学期/长假后第 1 次也可在此按需配置排除（默认不额外排除）。
pub fn should_exclude_cold_start(grade: u8, sequence_in_stage: usize) -> bool {
    let stage = Stage::from_grade(grade);
    stage.entry_grade() == grade && sequence_in_stage == 1
}

/// 年级段 → 权重配置（z-score / 斜率 / 缺交）+ 最小有效样本门槛。
#[derive(Debug, Clone)]
pub struct GradeConfig {
    pub grade: u8, // 1-12
    pub warmup_exclusions: usize, // 除学段起始排除外，还需的最少有效样本数
    pub w_zscore: f32, // z-score 权重
    pub w_slope: f32, // 斜率权重
    pub w_missing: f32, // 缺交率权重
}

impl GradeConfig {
    pub fn for_grade(grade: u8) -> Self {
        match grade {
            // 低年级样本少、波动大：要求更多有效样本，缺交权重更高。
            1..=3 => Self {
                grade,
                warmup_exclusions: 3,
                w_zscore: 0.3,
                w_slope: 0.3,
                w_missing: 0.4,
            },
            4..=6 => Self {
                grade,
                warmup_exclusions: 2,
                w_zscore: 0.4,
                w_slope: 0.4,
                w_missing: 0.2,
            },
            7..=12 => Self {
                grade,
                warmup_exclusions: 2,
                w_zscore: 0.5,
                w_slope: 0.3,
                w_missing: 0.2,
            },
            _ => Self {
                grade,
                warmup_exclusions: 2,
                w_zscore: 0.4,
                w_slope: 0.3,
                w_missing: 0.3,
            },
        }
    }
}

/// 学科配置：波动容忍度 + 一致性阈值微调。
#[derive(Debug, Clone, Copy)]
pub struct SubjectConfig {
    pub volatility_tolerance: f32, // 波动容忍度（数学高、语文低），用于斜率触发阈值
    pub gap_threshold: f32, // 一致性检测阈值在学段基准上的学科增减（百分比点）
}

impl SubjectConfig {
    pub fn for_subject(subject: Subject) -> Self {
        use Subject::*;
        match subject {
            // 数学波动大、估算/粗心多，容差最高、一致性阈值抬得最高。
            Math => Self {
                volatility_tolerance: 0.7,
                gap_threshold: 5.0,
            },
            // 语文主观性最强但相对稳定，容差最低。
            Chinese => Self {
                volatility_tolerance: 0.4,
                gap_threshold: 2.0,
            },
            English => Self {
                volatility_tolerance: 0.5,
                gap_threshold: 3.0,
            },
            Other => Self {
                volatility_tolerance: 0.5,
                gap_threshold: 3.0,
            },
        }
    }

    /// 一致性触发阈值（百分比点）：学段基准（小学 25 / 初中 20 / 高中 15）+ 学科增减。
    fn consistency_gap_threshold(&self, grade: u8) -> f32 {
        let base = match Stage::from_grade(grade) {
            Stage::Primary => 25.0,
            Stage::Junior => 20.0,
            Stage::Senior => 15.0,
        };
        base + self.gap_threshold
    }
}

/// 单次成绩记录（用于模型计算）。
#[derive(Debug, Clone)]
pub struct ScoreRecord {
    pub student_id: String,
    pub subject: Subject,
    pub raw_score: f32,
    pub max_score: f32,
    pub work_type: WorkType,
    pub sequence: usize, // 该学生在当前科目中的第 N 次成绩（从 1 开始）
    pub date: chrono::DateTime<chrono::Utc>,
}

/// 班级统计缓存（避免每次重新计算）。
#[derive(Debug, Clone)]
pub struct ClassStats {
    pub class_avg: f32, // 班级均分（同尺度：0-100 百分比）
    pub class_std: f32, // 班级标准差
}

/// 由一组学生的「最新有效成绩百分比」样本计算班级均分与总体标准差。
/// 与 `evaluate_warning` 中的 z-score 采用同一尺度（0-100），保证可比。
pub fn class_stats_from_percentages(samples: &[f32]) -> ClassStats {
    let n = samples.len() as f32;
    if n == 0.0 {
        return ClassStats {
            class_avg: 0.0,
            class_std: 0.0,
        };
    }
    let avg = samples.iter().sum::<f32>() / n;
    let variance = samples.iter().map(|x| (x - avg).powi(2)).sum::<f32>() / n;
    ClassStats {
        class_avg: avg,
        class_std: variance.sqrt(),
    }
}

/// 最新一笔**有效**（未被冷启动排除）成绩的难度归一化百分位（0-100）。
pub fn latest_effective_percentage(records: &[ScoreRecord], grade: u8) -> Option<f32> {
    records
        .iter()
        .rev()
        .find(|r| !should_exclude_cold_start(grade, r.sequence))
        .map(|r| {
            let d = r.work_type.difficulty_factor();
            // 仅对实得分打折；满分不参与难度归一，避免分子分母相互抵消。
            (r.raw_score / d) / r.max_score.max(1.0) * 100.0
        })
}

/// 一致性检测预警（仅提示关注，非定性结论）。
#[derive(Debug)]
pub struct ConsistencyWarning {
    pub gap: f32, // 百分比点 gap = homework_avg - exam_avg
    pub homework_avg: f32,
    pub exam_avg: f32,
    pub reason: String, // 中性措辞
}

/// 预警类别：成绩表现预警 / 回家作业一致性预警。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarningKind {
    Performance,
    Consistency,
}

/// 单条预警判定结果。
#[derive(Debug)]
pub struct EvalResult {
    pub kind: WarningKind,
    pub should_warn: bool,
    pub reason: String, // 中性措辞
    pub severity: Severity, // Performance 可 High/Medium；Consistency 强制 Medium
    pub score: f32, // Performance=综合预警分 W；Consistency=gap（百分比点）
}

/// 核心入口：评估该学生某科，返回独立判定的两类结果（Performance 必有一项，
/// Consistency 仅在触发时追加）。
pub fn evaluate_warning(
    records: &[ScoreRecord],
    class_stats: &ClassStats,
    missing_count_14d: usize,
    total_assignments_14d: usize,
    grade: u8,
    subject: Subject,
) -> Vec<EvalResult> {
    let mut results = Vec::with_capacity(2);
    results.push(eval_performance(
        records,
        class_stats,
        missing_count_14d,
        total_assignments_14d,
        grade,
        subject,
    ));
    if let Some(c) = consistency_check(records, subject, grade) {
        results.push(EvalResult {
            kind: WarningKind::Consistency,
            should_warn: true,
            reason: c.reason,
            // 伦理红线：一致性检测强制 Medium，绝不升级到 High。
            severity: Severity::Medium,
            score: c.gap,
        });
    }
    results
}

/// 成绩表现预警：z-score + 回归斜率 + 缺交率 的加权综合判定。
fn eval_performance(
    records: &[ScoreRecord],
    class_stats: &ClassStats,
    missing_count_14d: usize,
    total_assignments_14d: usize,
    grade: u8,
    subject: Subject,
) -> EvalResult {
    let config = GradeConfig::for_grade(grade);
    let subj_conf = SubjectConfig::for_subject(subject);

    // ── 1. 冷启动排除：学段起始（1/6/10）首次成绩剔除 ──
    let effective: Vec<&ScoreRecord> = records
        .iter()
        .filter(|r| !should_exclude_cold_start(grade, r.sequence))
        .collect();
    if effective.len() < config.warmup_exclusions {
        return EvalResult {
            kind: WarningKind::Performance,
            should_warn: false,
            reason: format!("冷启动期（有效样本 {} 少于 {}，先不预警）", effective.len(), config.warmup_exclusions),
            severity: Severity::Low,
            score: 0.0,
        };
    }

    // ── 2. z-score：最新一笔有效成绩相对班级分布 ──
    let latest: &ScoreRecord = effective.last().expect("len >= warmup >= 1");
    let d = latest.work_type.difficulty_factor();
    let percentage = (latest.raw_score / d) / latest.max_score.max(1.0);
    let z_latest = if class_stats.class_std > 0.0 {
        (percentage * 100.0 - class_stats.class_avg) / class_stats.class_std
    } else {
        0.0
    };

    // ── 3. 回归斜率：最近 min(5, n) 次有效成绩 ──
    let window_size = effective.len().min(5);
    let window = &effective[effective.len() - window_size..];
    let slope = regression_slope(window);

    // ── 4. 缺交率 ──
    let missing_rate = if total_assignments_14d > 0 {
        missing_count_14d as f32 / total_assignments_14d as f32
    } else {
        0.0
    };

    // ── 5. 综合预警分数 W ──
    // 低于均分(z负)、趋势下滑(slope负)、缺交率高 → 各自相反数贡献正加权，W 抬升。
    let w = config.w_zscore * (-z_latest)
        + config.w_slope * (-slope)
        + config.w_missing * missing_rate;
    let should_warn = w > 1.0;

    let reason = if should_warn {
        let mut parts = Vec::new();
        if z_latest < -1.0 {
            parts.push(format!("最近成绩低于班级平均{:.1}个标准差", -z_latest));
        }
        // 学科波动容忍度越高，越不敏感（数学更宽容）。
        if slope < -subj_conf.volatility_tolerance {
            parts.push(format!(
                "连续{}次呈下滑趋势(斜率{:.2})",
                window_size, slope
            ));
        }
        if missing_rate > 0.3 {
            parts.push(format!("14天缺交率{:.0}%", missing_rate * 100.0));
        }
        parts.join("；")
    } else {
        "正常".to_string()
    };

    let severity = if !should_warn {
        Severity::Low
    } else if w > 2.5 {
        Severity::High
    } else {
        Severity::Medium
    };

    EvalResult {
        kind: WarningKind::Performance,
        should_warn,
        reason,
        severity,
        score: w,
    }
}

/// 直线最小二乘回归斜率（有效成绩的难度归一化百分比，0-100）。
fn regression_slope(window: &[&ScoreRecord]) -> f32 {
    if window.len() < 2 {
        return 0.0;
    }
    let n = window.len() as f32;
    let x_sum: f32 = (0..window.len()).map(|i| i as f32).sum();
    let y_sum: f32 = window
        .iter()
        .map(|g| {
            let d = g.work_type.difficulty_factor();
            (g.raw_score / d) / g.max_score.max(1.0) * 100.0
        })
        .sum();
    let xy_sum: f32 = window
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let d = g.work_type.difficulty_factor();
            i as f32 * ((g.raw_score / d) / g.max_score.max(1.0) * 100.0)
        })
        .sum();
    let x2_sum: f32 = (0..window.len()).map(|i| (i as f32).powi(2)).sum();
    (n * xy_sum - x_sum * y_sum) / (n * x2_sum - x_sum.powi(2))
}

/// 回家作业一致性检测。
///
/// - 分离 Homework 与 Exam（`is_exam()`）平均原始百分比（**不打难度折**）；
/// - `gap = homework_avg - exam_avg`；
/// - 仅当 `gap > 阈值` 且 `gap > 0` 才触发；返回中性措辞，**不得用于认定抄袭**。
pub fn consistency_check(
    records: &[ScoreRecord],
    subject: Subject,
    grade: u8,
) -> Option<ConsistencyWarning> {
    let subj_conf = SubjectConfig::for_subject(subject);
    let (mut h_sum, mut h_n) = (0.0f32, 0usize);
    let (mut e_sum, mut e_n) = (0.0f32, 0usize);
    for r in records {
        let pct = r.raw_score / r.max_score.max(1.0); // 原始百分比（0-1）
        match r.work_type {
            WorkType::Homework => {
                h_sum += pct;
                h_n += 1;
            }
            wt if wt.is_exam() => {
                e_sum += pct;
                e_n += 1;
            }
            // Quiz 两者都不算：随堂短测，无人监考但与作业性质不同，不计入。
            _ => {}
        }
    }
    if h_n == 0 || e_n == 0 {
        return None; // 缺一类数据，无法比较
    }
    let homework_avg = h_sum / h_n as f32 * 100.0;
    let exam_avg = e_sum / e_n as f32 * 100.0;
    let gap = homework_avg - exam_avg;
    if gap <= 0.0 {
        return None; // 作业 ≤ 考试，不是诚信问题；保守不触发
    }
    if gap <= subj_conf.consistency_gap_threshold(grade) {
        return None; // 差异未达阈值，宁可漏报
    }
    // 中性措辞：仅供教师关注，绝不定性抄袭。
    let reason = format!(
        "回家作业均分{:.1}%明显高于考试均分{:.1}%（差{:.1}%），建议关注作业独立性",
        homework_avg, exam_avg, gap
    );
    Some(ConsistencyWarning {
        gap,
        homework_avg,
        exam_avg,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(seq: usize, raw: f32, max: f32, wt: WorkType) -> ScoreRecord {
        ScoreRecord {
            student_id: "stu-1".to_string(),
            subject: Subject::Math,
            raw_score: raw,
            max_score: max,
            work_type: wt,
            sequence: seq,
            date: chrono::Utc::now(),
        }
    }

    fn class_stats(samples: &[f32]) -> ClassStats {
        class_stats_from_percentages(samples)
    }

    #[test]
    fn test_stage_from_grade() {
        // 上海 5+4：小学 1-5，初中 6-9（6=预初=初中起点），高中 10-12。
        assert_eq!(Stage::from_grade(1), Stage::Primary);
        assert_eq!(Stage::from_grade(5), Stage::Primary);
        assert_eq!(Stage::from_grade(6), Stage::Junior);
        assert_eq!(Stage::from_grade(9), Stage::Junior);
        assert_eq!(Stage::from_grade(10), Stage::Senior);
        assert_eq!(Stage::from_grade(12), Stage::Senior);
        assert_eq!(Stage::from_grade(6).entry_grade(), 6);
    }

    #[test]
    fn test_cold_start_entry_grade() {
        // 学段起始年级 1/6/10 的第 1 次成绩被排除。
        for grade in [1u8, 6, 10] {
            assert!(
                should_exclude_cold_start(grade, 1),
                "grade {grade} 第 1 次应被冷启动排除"
            );
        }
        // 非起始年级 / 非首次不排除。
        assert!(!should_exclude_cold_start(5, 1));
        assert!(!should_exclude_cold_start(6, 2));
        assert!(!should_exclude_cold_start(10, 2));

        // 集成：初中起始（grade 6）仅一条成绩 → 触发冷启动，不应预警。
        let records = vec![record(1, 30.0, 100.0, WorkType::Regular)];
        let stats = class_stats(&[60.0, 70.0, 80.0]);
        let results = evaluate_warning(&records, &stats, 0, 0, 6, Subject::Math);
        let perf = results
            .iter()
            .find(|r| r.kind == WarningKind::Performance)
            .expect("performance result present");
        assert!(!perf.should_warn);
        assert!(perf.reason.contains("冷启动期"));
    }

    #[test]
    fn test_homework_vs_exam_gap_triggers_consistency() {
        // grade 5（小学）阈值 = 25 + 学科增减。Math 增 5 → 30。
        // 作业高达 92.5，考试仅 57.5，gap=35 > 30 → 触发一致性预警。
        let records = vec![
            record(1, 55.0, 100.0, WorkType::Regular),
            record(2, 60.0, 100.0, WorkType::Regular),
            record(3, 95.0, 100.0, WorkType::Homework),
            record(4, 90.0, 100.0, WorkType::Homework),
        ];
        let stats = class_stats(&[60.0, 70.0, 80.0]);
        let results = evaluate_warning(&records, &stats, 0, 0, 5, Subject::Math);
        let cons = results
            .iter()
            .find(|r| r.kind == WarningKind::Consistency)
            .expect("consistency triggered");

        assert!(cons.should_warn);
        assert_eq!(cons.severity, Severity::Medium); // 伦理红线：强制 Medium
        // 中性措辞：提示关注，而非定性抄袭。
        assert!(cons.reason.contains("建议关注作业独立性"));
        assert!(!cons.reason.contains("抄袭"));
        assert!(!cons.reason.contains("作弊"));
        assert!(!cons.reason.contains("代写"));
    }

    #[test]
    fn test_negative_gap_no_warning() {
        // 考试好于作业（gap 为负）→ 不是诚信问题，不触发一致性预警。
        let records = vec![
            record(1, 90.0, 100.0, WorkType::Regular),
            record(2, 85.0, 100.0, WorkType::Regular),
            record(3, 60.0, 100.0, WorkType::Homework),
            record(4, 55.0, 100.0, WorkType::Homework),
        ];
        let stats = class_stats(&[60.0, 70.0, 80.0]);
        let results = evaluate_warning(&records, &stats, 0, 0, 5, Subject::Math);
        assert!(
            results.iter().all(|r| r.kind != WarningKind::Consistency),
            "负 gap 不应产生一致性预警"
        );
    }

    #[test]
    fn test_mock_difficulty_discount() {
        // 同样是最后一次 60 分，模考(0.85)打折后有效百分比更高 → z 更高（更不易预警）。
        let exp_std: f32 = ((100.0_f32 + 0.0 + 100.0) / 3.0).sqrt();

        let regular = vec![
            record(1, 70.0, 100.0, WorkType::Regular),
            record(2, 68.0, 100.0, WorkType::Regular),
            record(3, 60.0, 100.0, WorkType::Regular),
        ];
        let mock = vec![
            record(1, 70.0, 100.0, WorkType::Mock),
            record(2, 68.0, 100.0, WorkType::Mock),
            record(3, 60.0, 100.0, WorkType::Mock),
        ];

        // grade 2 非学段起始 → 不排除，取最后一条有效成绩。
        let p_reg = latest_effective_percentage(&regular, 2).unwrap();
        let p_mock = latest_effective_percentage(&mock, 2).unwrap();
        let z_reg = (p_reg - 70.0) / exp_std;
        let z_mock = (p_mock - 70.0) / exp_std;

        assert!(p_mock > p_reg);
        assert!(z_mock > z_reg, "模考打折后 z-score 应更高");
    }

    #[test]
    fn test_work_type_from_str() {
        assert_eq!("homework".parse::<WorkType>(), Ok(WorkType::Homework));
        assert_eq!("mock".parse::<WorkType>(), Ok(WorkType::Mock));
        assert_eq!("QUIZ".parse::<WorkType>(), Ok(WorkType::Quiz));
        assert_eq!("midterm".parse::<WorkType>(), Ok(WorkType::Midterm));
        assert_eq!("final".parse::<WorkType>(), Ok(WorkType::Final));
        assert_eq!("competition".parse::<WorkType>(), Ok(WorkType::Competition));
        assert_eq!("unknown".parse::<WorkType>(), Ok(WorkType::Regular));
        assert!(WorkType::Midterm.is_exam(), "期中有监考，计入考试均分");
        assert!(!WorkType::Homework.is_exam());
        assert!(WorkType::Regular.is_exam());
        assert!(WorkType::Mock.is_exam());
    }

    /// 回家作业与常规同级（难度系数都是 1.0）：这是"常规 ↔ 回家作业"类型切换
    /// 不再产生假下滑的前提，也是 homework 端 `ExamType::Homework` 的验收点。
    #[test]
    fn test_homework_same_weight_as_regular() {
        assert_eq!(
            WorkType::Homework.difficulty_factor(),
            WorkType::Regular.difficulty_factor()
        );
        assert_eq!(WorkType::Homework.difficulty_factor(), 1.0);
        // 仍然不算"考试"：一致性检测要靠这个把它和考试分开。
        assert!(!WorkType::Homework.is_exam());

        // 类型切换不再造出假下滑：同样的 80 分，常规 → 回家作业，归一化后不下降。
        let regular = vec![record(1, 80.0, 100.0, WorkType::Regular)];
        let homework = vec![record(2, 80.0, 100.0, WorkType::Homework)];
        let p_reg = latest_effective_percentage(&regular, 5).unwrap();
        let p_hw = latest_effective_percentage(&homework, 5).unwrap();
        assert_eq!(p_reg, p_hw, "两种类型的同样原始分必须归一到同一个百分比");
    }

    /// 期中考试与期末考试同级（难度系数都是 1.0）：均分、z-score、趋势线里
    /// 期中不会凭空比期末"更容易"，两边可以直接排在同一条序列上。
    #[test]
    fn test_midterm_same_weight_as_final() {
        assert_eq!(
            WorkType::Midterm.difficulty_factor(),
            WorkType::Final.difficulty_factor()
        );
        assert_eq!(WorkType::Midterm.difficulty_factor(), 1.0);
        assert_eq!("midterm".parse::<WorkType>(), Ok(WorkType::Midterm));
        assert_eq!(
            WorkType::Midterm.as_str(),
            "midterm",
            "中枢侧的 wire 值必须与 ExamType 落库值一致"
        );
    }
}