//! # 错题分析：知识点掌握度 + 复习调度（纯算法，UI 无关）
//!
//! 设计约定（见 `docs/hw-tracker-wrong-question-analysis.md`）：
//! - **算法全部跑在 Rust 侧**，Vue 只做采集与可视化——逻辑可单测、可复用到 libp2p 同步层。
//! - 本模块只放**纯函数与视图结构**，不碰 SQL、不碰 Tauri；落库在 [`crate::db::worker`]，
//!   对外 API 在 [`crate::commands::facade`]。
//! - 错题录入必须嵌在「批改」动作里（改一题顺手点一个错因按钮），所以 [`ErrorCause`]
//!   是**四值强制枚举**（不做自由输入/不做 NLP），且 `blank`（空白题）明确不进错题库，
//!   它走既有缺交/缺做预警，两套信号不混。

pub mod mastery;
pub mod scheduler;
/// 掌握度聚合/热力图组装的纯函数（SQLite 与 PG 仓储共用，单一判定源）
pub mod aggregate;

pub use mastery::{is_systemic, level_of, BktParams, MasteryLevel};
pub use scheduler::Sm2State;

use serde::Serialize;

/// 错因分类：教师录入时四选一（界面四个按钮，强制选择）。
///
/// 教学含义（决定「重做」还是「重讲」）：
/// - `concept` 概念不懂 → 解题路径就错了，必须重讲
/// - `compute` 计算失误 → 思路对，补计算训练
/// - `read` 审题偏差 → 看错条件/答非所问
/// - `careless` 粗心/书写 → 抄错数、漏单位，视觉最轻，不要让教师过度紧张
///
/// `blank`（空白题）刻意**不**在此枚举里：空白是「没做」而不是「做错」，
/// 属于缺交/缺做预警的信号，混进错题库会让掌握度算法失真。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCause {
    Concept,
    Compute,
    Read,
    Careless,
}

impl ErrorCause {
    /// 全部取值，供界面按固定顺序渲染四颗 pill。
    pub const ALL: [ErrorCause; 4] = [
        ErrorCause::Concept,
        ErrorCause::Compute,
        ErrorCause::Read,
        ErrorCause::Careless,
    ];

    /// 落库字符串（`wrong_questions.error_cause`）。
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCause::Concept => "concept",
            ErrorCause::Compute => "compute",
            ErrorCause::Read => "read",
            ErrorCause::Careless => "careless",
        }
    }

    /// 界面展示标签（单字 pill 用）。
    pub fn short(&self) -> &'static str {
        match self {
            ErrorCause::Concept => "概",
            ErrorCause::Compute => "算",
            ErrorCause::Read => "审",
            ErrorCause::Careless => "粗",
        }
    }

    /// 界面展示标签（完整说明用）。
    pub fn label(&self) -> &'static str {
        match self {
            ErrorCause::Concept => "概念不懂",
            ErrorCause::Compute => "计算失误",
            ErrorCause::Read => "审题偏差",
            ErrorCause::Careless => "粗心/书写",
        }
    }

    /// 落库字符串 → 枚举；非法值返回 `None`（调用方负责报错或用默认值）。
    pub fn parse(s: &str) -> Option<ErrorCause> {
        match s.trim().to_ascii_lowercase().as_str() {
            "concept" => Some(ErrorCause::Concept),
            "compute" => Some(ErrorCause::Compute),
            "read" => Some(ErrorCause::Read),
            "careless" => Some(ErrorCause::Careless),
            _ => None,
        }
    }
}

impl std::fmt::Display for ErrorCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for ErrorCause {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        ErrorCause::parse(s)
            .ok_or_else(|| anyhow::anyhow!("非法错因“{s}”（只接受 concept/compute/read/careless）"))
    }
}

/// 题目类型：决定「未掌握却蒙对」的概率（客观题容易蒙对，解答题几乎蒙不出来）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionType {
    /// 填空 / 选择 / 判断
    Objective,
    /// 解答 / 计算 / 证明
    Subjective,
}

impl QuestionType {
    pub fn as_str(&self) -> &'static str {
        match self {
            QuestionType::Objective => "objective",
            QuestionType::Subjective => "subjective",
        }
    }
}

/// 一个（知识点）在客户端展示用的掌握度视图（含树聚合后的父级）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KpMasteryView {
    pub kp_id: i32,
    pub kp_name: String,
    /// 父知识点 id（根节点为 `None`）。
    pub parent_id: Option<i32>,
    /// 掌握概率 0..1（父节点是子节点按出题次数的加权均值）。
    pub p_mastery: f64,
    pub attempts: i32,
    /// [`MasteryLevel`] 的字符串形式：已掌握 / 不稳定 / 未掌握。
    pub level: &'static str,
    /// 系统性薄弱：同一知识点 `concept` 类错误 ≥ 3 次且掌握度 < 0.5。
    ///
    /// 这是给教师的核心信号——**散发性错题靠重做，系统性薄弱靠重讲**。
    pub is_systemic: bool,
    /// 树深（根 = 0），前端照此缩进渲染多级「章 → 节 → 考点」。
    pub depth: i32,
}

/// 班级热力图（doc 3.4 教学盲区检测）：行=学生、列=知识点，格子=掌握度 + 错因分布。
///
/// 列只铺「本班有掌握度记录」的知识点——没人错过题的 kp 不占列，矩阵不留空城；
/// 行按学号排序，格子与 `kp_ids` 下标对齐。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassHeatmap {
    pub subject: String,
    pub kp_ids: Vec<i32>,
    pub kp_names: Vec<String>,
    pub rows: Vec<HeatmapRow>,
}

/// 热力图一行 = 一个学生。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapRow {
    pub student_id: i32,
    pub name: String,
    pub student_number: String,
    /// 与 `kp_ids` 等长的格子序列（前端照下标摆进矩阵）。
    pub cells: Vec<HeatmapCell>,
}

/// 热力图一格 = 一个（学生, 知识点）交点。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapCell {
    /// 掌握概率；`None` = 该生该 kp 没练过（前端渲染成空格，不算 0 分）。
    pub p_mastery: Option<f64>,
    pub attempts: i32,
    /// 该交点的四错因分布（一条错题都没录过 = `None`）。
    pub causes: Option<CauseCounts>,
    /// 系统性薄弱（concept 错 ≥3 且 p < 0.5）。
    pub is_systemic: bool,
}

/// 四错因计数（tooltip 错因占比条的数据源）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CauseCounts {
    pub concept: i64,
    pub compute: i64,
    pub read: i64,
    pub careless: i64,
}

/// 今日复习队列里的一条错题（按学生分组展示用）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    pub review_id: i32,
    pub student_id: i32,
    pub student_name: String,
    pub kp_id: i32,
    pub kp_name: String,
    /// 落库字符串（concept/compute/read/careless）。
    pub error_cause: String,
    /// 题干指纹，空串表示这条错题没录题干。
    pub question_hash: String,
    /// `YYYY-MM-DD`，重做后由 SM-2 更新。
    pub due_at: String,
    pub interval_days: i32,
    pub streak: i32,
}

/// 重做一条复习题后的返回结果（前端据此刷新该格）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedoResult {
    pub review_id: i32,
    pub passed: bool,
    /// 该生该知识点更新后的掌握概率。
    pub p_mastery: f64,
    pub level: &'static str,
    /// 下次到期间隔（天）。
    pub interval_days: i32,
    pub ease: f64,
    /// 下次到期日（`YYYY-MM-DD`；已毕业则为出队当天，前端可直接提示「已毕业」）。
    pub due_at: String,
    /// 是否已毕业（streak ≥ 2 且 interval ≥ 14，出队不再显示）。
    pub graduated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_error_cause_roundtrip() {
        for c in ErrorCause::ALL {
            assert_eq!(ErrorCause::parse(c.as_str()), Some(c));
        }
        assert_eq!(ErrorCause::parse("blank"), None, "空白题不进错题库");
        assert_eq!(ErrorCause::parse("CONCEPT"), Some(ErrorCause::Concept));
        assert!(ErrorCause::from_str("nonsense").is_err());
    }
}
