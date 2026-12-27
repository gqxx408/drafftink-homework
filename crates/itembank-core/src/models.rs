//! # 数据模型（设计方案 §二）
//!
//! 与方案逐表对齐，并留了两个「后面想升级不用改表」的口子：
//! `irt_a/irt_b/irt_c`（阶段 C：IRT）与 `label`（与成绩分析仪 `item_stat.item_label`
//! 对齐的题号键——G8 闭环靠它对上「T1 ↔ 题库第 N 题」）。

use serde::{Deserialize, Serialize};

/// 题型（方案 §二 qtype）。中文标签 ↔ 枚举双向映射。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QType {
    /// 单选。
    Single,
    /// 多选（部分给分走主观通道的口径在分析仪侧处理）。
    Multi,
    /// 填空。
    Blank,
    /// 解答/计算。
    Calc,
    /// 阅读理解（成组题）。
    Reading,
    /// 判断。
    Judge,
}

impl QType {
    pub fn as_str(self) -> &'static str {
        match self {
            QType::Single => "single",
            QType::Multi => "multi",
            QType::Blank => "blank",
            QType::Calc => "calc",
            QType::Reading => "reading",
            QType::Judge => "judge",
        }
    }

    /// 录入标签 → 枚举（【单选】【填空】【解答】【阅读】【判断】【多选】）。
    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "单选" | "选择" => Some(QType::Single),
            "多选" => Some(QType::Multi),
            "填空" => Some(QType::Blank),
            "解答" | "计算" | "简答" => Some(QType::Calc),
            "阅读" | "阅读理解" => Some(QType::Reading),
            "判断" => Some(QType::Judge),
            _ => None,
        }
    }
}

/// 质量状态（方案 §二 quality）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Draft,
    Reviewed,
    Ok,
    Deprecated,
}

impl Quality {
    pub fn as_str(self) -> &'static str {
        match self {
            Quality::Draft => "draft",
            Quality::Reviewed => "reviewed",
            Quality::Ok => "ok",
            Quality::Deprecated => "deprecated",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "reviewed" => Quality::Reviewed,
            "ok" => Quality::Ok,
            "deprecated" => Quality::Deprecated,
            _ => Quality::Draft,
        }
    }
}

/// 一次录入的题目草稿（解析器输出；SimHash 与 created_at 由库层补齐）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemDraft {
    /// 题号键（与卷面题号一致，如 "T1"；G8 闭环按它对齐 item_stat.item_label）。
    pub label: String,
    pub subject: String,
    pub qtype: QType,
    pub stem: String,
    /// 选择题选项（已去掉 A. 前缀）；非选择题为空。
    pub options: Vec<String>,
    pub answer: String,
    pub solution: String,
    /// 主观难度 1..5（【难度3】；冷启动阶段的标定，方案 §一 阶段 A）。
    pub diff_manual: Option<i32>,
    /// 关联知识点名（未建档的自动补建）。
    pub knowledge: Vec<String>,
    /// 预计作答秒数（默认 60）。
    pub time_sec: i32,
    /// 默认分值（2.0）。
    pub score: f32,
}

/// 知识点（树形，方案 §二 knowledge）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Knowledge {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub subject: String,
    pub name: String,
}

/// 试卷（方案 §二 paper）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub id: i64,
    pub title: String,
    pub subject: String,
    /// 组卷参数快照（方案 §二：能精确复现当初那张卷）。
    pub spec_json: String,
    /// 随机种子（同 seed 出同卷）。
    pub seed: i64,
    pub total_score: f32,
    pub pred_difficulty: Option<f32>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperItem {
    pub paper_id: i64,
    pub item_id: i64,
    pub seq: i32,
    pub score: f32,
    pub section: String,
}

/// 建表 SQL（幂等；与方案 §二 逐表对应，+`label` 与 `item_knowledge` 索引）。
pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS item (
  id             INTEGER PRIMARY KEY,
  label          TEXT NOT NULL DEFAULT '',
  subject        TEXT NOT NULL,
  qtype          TEXT NOT NULL,
  stem           TEXT NOT NULL,
  options_json   TEXT,
  answer         TEXT NOT NULL,
  solution       TEXT,
  diff_manual    INTEGER,
  p_value        REAL,
  disc_ctt       REAL,
  point_biserial REAL,
  irt_a REAL, irt_b REAL, irt_c REAL,
  time_sec       INTEGER DEFAULT 60,
  score          REAL DEFAULT 2,
  use_count      INTEGER DEFAULT 0,
  last_used_at   INTEGER,
  quality        TEXT DEFAULT 'draft',
  simhash        INTEGER,
  created_at     INTEGER,
  -- P2 主链第一段：引用 examgen 题库的题目稳定 ID 与试卷 commit，不复制版本历史。
  -- 题目内容按指定 commit 落到本地，离线可用；引用字段只管溯源，不统一题型。
  examgen_item_id TEXT,
  examgen_commit  TEXT
);
CREATE INDEX IF NOT EXISTS idx_item_quality ON item(subject, qtype, quality);
CREATE INDEX IF NOT EXISTS idx_item_label ON item(label);
CREATE UNIQUE INDEX IF NOT EXISTS idx_item_examgen_ref
  ON item(examgen_item_id, examgen_commit) WHERE examgen_item_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS knowledge (
  id INTEGER PRIMARY KEY,
  parent_id INTEGER,
  subject TEXT,
  name TEXT,
  sort_order INTEGER DEFAULT 0
);

CREATE TABLE IF NOT EXISTS item_knowledge (
  item_id INTEGER, knowledge_id INTEGER, weight REAL DEFAULT 1,
  PRIMARY KEY (item_id, knowledge_id)
);
CREATE INDEX IF NOT EXISTS idx_ik_k ON item_knowledge(knowledge_id);

CREATE TABLE IF NOT EXISTS paper (
  id INTEGER PRIMARY KEY, title TEXT, subject TEXT,
  spec_json TEXT NOT NULL,
  seed INTEGER,
  total_score REAL, pred_difficulty REAL,
  created_at INTEGER, source TEXT
);

CREATE TABLE IF NOT EXISTS paper_item (
  paper_id INTEGER, item_id INTEGER, seq INTEGER,
  score REAL, section TEXT
);

CREATE TABLE IF NOT EXISTS response (
  paper_id INTEGER, item_id INTEGER, student_code TEXT,
  score REAL, correct INTEGER, answered_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_resp_item ON response(item_id);
"#;
