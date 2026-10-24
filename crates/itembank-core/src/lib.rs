//! # 本地题库 + 自动组卷内核（itembank-core）
//!
//! 对应 `本地题库与自动组卷_设计方案.md` 的 S1（录入/检索/去重）、
//! S5（CTT 回写闭环——吃成绩分析仪的 itemstat 载荷）、S6（seed 可复现组卷）。
//!
//! | 模块 | 内容 |
//! |---|---|
//! | [`models`] | 题目/知识点/试卷数据模型（方案 §二；IRT 三参预留） |
//! | [`parser`] | Markdown 约定批量解析（方案 §七：【单选】【知识点】【难度3】…） |
//! | [`simhash`] | 64 位 SimHash + 汉明距离判重（方案 §五 方案 A，换数字仍是同一道题） |
//! | [`db`] | sqlx 存储（**禁 rusqlite**，与桌面端同源）；LIKE 检索（FTS5 留后期） |
//! | [`compose`] | 分层抽样 + 局部搜索 + 曝光控制（方案 §三/§四）；**同 seed 出同卷** |
//! | [`ctt_sync`] | G8 闭环：`itemstat/1` JSON → 回写 P/D/点二列，负区分度置 `deprecated` |
//!
//! 设计原则（方案 §零）：**先能用，再智能**——组卷质量的上限由题目标注质量决定。

pub mod compose;
pub mod ctt_sync;
pub mod db;
pub mod docx;
pub mod models;
pub mod parser;
pub mod simhash;
pub mod typst;

pub use compose::{compose, cost, item_difficulty, ComposeOutcome, Pick, Spec, TypeQuota};
pub use ctt_sync::{apply_itemstat, parse_payload, ItemstatPayload, SyncOutcome};
pub use db::{
    add_item, find_similar, first_subject, get_items, get_paper, init_db, knowledge_tree,
    list_items, mark_used, open_db, open_db_memory, save_paper, search_items, DbItem, DupWarning,
    KpFilter, KpNode, NewPaper,
};
pub use docx::render_docx;
pub use models::{ItemDraft, Knowledge, Paper, PaperItem, Quality, QType};
pub use parser::{parse_items, ParseReport};
pub use simhash::{hamming, simhash64};
pub use typst::{render_typst, PaperOptions};

/// 统一错误。
#[derive(Debug, thiserror::Error)]
pub enum IbError {
    #[error("录入解析失败：{0}")]
    Parse(String),

    #[error("数据不满足前提：{0}")]
    Data(String),

    #[error("数据库操作失败：{0}")]
    Db(String),
}

pub type IbResult<T> = Result<T, IbError>;
