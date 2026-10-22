//! # 本地成绩分析仪内核（ga-core）
//!
//! 读取阅卷系统导出的成绩表，**本地**计算全套教育测量指标：
//!
//! | 模块 | 内容 |
//! |---|---|
//! | [`spec`] | 列映射 `ImportSpec`（JSON 模板，可复现导入）+ 表头自动识别 |
//! | [`import`] | calamine 读表 + 数据清洗（缺考 / 空答 omit / 重复学号 / 总分交叉核对） |
//! | [`descriptive`] | 描述统计（集中/离散/分布形态/比率/分数段），阈值可配置 |
//! | [`ctt`] | 经典测量理论：难度 P、区分度 D（27% 分组）、修正点二列、KR-20 / Cronbach α |
//! | [`distractor`] | 干扰项分析：选择率、非功能性干扰项、按能力组 trace line |
//! | [`standard`] | 导出分数：Z / T=10Z+50 / 百分等级 PR / 标准九分 |
//! | [`sp`] | S-P 表：S/P 曲线、修正注意指数 MCI、二项模型差异系数 D*、六区诊断 |
//! | [`report`] | [`AnalysisReport`] 聚合（serde 可序列化）+ 文本报告渲染 |
//! | [`svg`] | 手写 SVG 图（分数段直方图叠加正态曲线、难度-区分度散点图） |
//!
//! ## 两条硬原则（来自设计方案，写进代码结构里）
//!
//! 1. **数据不出本地**：全部计算在本地完成，无任何网络依赖。
//! 2. **指标必须标注可信度**：每道题带 `n_valid` 与 `reliable`（n≥30），
//!    n<30 的题不给淘汰建议；n<100 标注「初步结果」。宁可少说，不可错说。

pub mod ctt;
pub mod descriptive;
pub mod distractor;
pub mod html;
pub mod import;
pub mod report;
pub mod sp;
pub mod spec;
pub mod standard;
pub mod store;
pub mod svg;

pub use ctt::{CttItem, Reliability};
pub use descriptive::{DescriptiveStats, ScoreBand, Thresholds};
pub use distractor::{DistractorReport, OptionStat};
pub use html::{mask_code, render_html, PrivacyOptions};
pub use import::{clean_grids, read_exam, ExamData, ImportIssue, StudentRow};
pub use report::{AnalysisReport, StudentReport};
pub use sp::{SpAnalysis, SpStudent};
pub use spec::{ImportSpec, ObjectiveCol, SubjectiveCol};
pub use standard::StandardScores;
pub use store::{growth_curve, save_exam, GrowthPoint};

/// 统一错误类型。
#[derive(Debug, thiserror::Error)]
pub enum GaError {
    #[error("列映射不完整：{0}")]
    Spec(String),

    #[error("读表失败：{0}")]
    Io(String),

    #[error("数据不满足分析前提：{0}")]
    Data(String),
}

/// 结果别名。
pub type GaResult<T> = Result<T, GaError>;

/// 可信度门槛（设计方案 §五）。
///
/// - `n < MIN_RELIABLE_N`：题目指标标灰，**不给出淘汰建议**；
/// - `n < PRELIMINARY_N`：区分度标注「初步结果」。
pub const MIN_RELIABLE_N: usize = 30;
pub const PRELIMINARY_N: usize = 100;
