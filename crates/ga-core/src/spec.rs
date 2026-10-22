//! # 列映射 `ImportSpec`（设计方案 §一「工程第一难关」）
//!
//! 不同阅卷系统导出的 Excel 千奇百怪：表头行位置不同、客观题有的存选项有的存
//! 分数、缺考标记五花八门。**一切解析都由这份映射驱动**，映射本身存成 JSON
//! 模板按「学校+阅卷系统+考试类型」复用——换格式不改代码。
//!
//! > 方案原文用 `.grade.yaml`（serde_yaml）；离线缓存无 serde_yaml，改用
//! > `.grade.json`（serde_json），语义等价。
//!
//! [`autodetect`] 提供尽力而为的表头识别：扫前 5 行找「学号/考号/姓名/班级」
//! 关键字定位表头行，单字母数据列猜客观题、数值列猜主观题——**正确答案无法从
//! 学生作答里猜出来**，草稿里用 `"?"` 占位，[`ImportSpec::validate`] 会把没填
//! 答案的题全部列出，强制教师补齐后才能分析。

use serde::{Deserialize, Serialize};

use crate::{GaError, GaResult};

/// 一份成绩表的列映射。字段含义见各注释；`header_row` / 列号均为 **0-based**。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportSpec {
    /// 表头所在行（0-based；有的系统表头在第 3 行还带合并单元格）。
    #[serde(default)]
    pub header_row: usize,
    /// 学号/考号列。
    pub col_student_id: usize,
    /// 姓名列（可选；有的表只有考号）。
    #[serde(default)]
    pub col_name: Option<usize>,
    /// 班级列（可选；有的按班级分 sheet，有的加一列班级）。
    #[serde(default)]
    pub col_class: Option<usize>,
    /// 阅卷系统自带的总分列（可选；用于与逐题得分交叉核对，不一致只告警）。
    #[serde(default)]
    pub col_total: Option<usize>,
    /// 客观题列（存选项字母，参与 KR-20 / 干扰项分析）。
    #[serde(default)]
    pub objective: Vec<ObjectiveCol>,
    /// 主观题列（存分数，走部分给分通道，不参与 KR-20）。
    #[serde(default)]
    pub subjective: Vec<SubjectiveCol>,
    /// 缺考标记（命中即该生整行缺考：不计入统计，单独列出并计数）。
    #[serde(default = "default_missing_tokens")]
    pub missing_tokens: Vec<String>,
    /// 卷面满分（客观题分值之和 + 主观题满分之和 应等于它，校验时核对）。
    pub full_score: f32,
}

/// 一道客观题的列描述。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveCol {
    /// 数据列号（0-based）。
    pub col: usize,
    /// 题号标签（"T1" / "Q16"，进报告与 S-P 表）。
    pub label: String,
    /// 标准答案（单选项字母；多选/判断按字符串比对）。
    pub answer: String,
    /// 该题分值。
    pub score: f32,
    /// 选项集（干扰项分析用，如 ["A","B","C","D"]）。
    pub options: Vec<String>,
}

/// 一道主观题的列描述（部分给分，不参与 KR-20）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectiveCol {
    pub col: usize,
    pub label: String,
    /// 满分（S-P 表二值化阈值 = 0.5 × max_score）。
    pub max_score: f32,
}

fn default_missing_tokens() -> Vec<String> {
    ["-1", "缺考", "缺", "/", "-"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

impl Default for ImportSpec {
    fn default() -> Self {
        Self {
            header_row: 0,
            col_student_id: 0,
            col_name: None,
            col_class: None,
            col_total: None,
            objective: Vec::new(),
            subjective: Vec::new(),
            missing_tokens: default_missing_tokens(),
            full_score: 100.0,
        }
    }
}

impl ImportSpec {
    /// 全部题目数（客观 + 主观）。
    pub fn item_count(&self) -> usize {
        self.objective.len() + self.subjective.len()
    }

    /// 卷面满分核对：各题分值之和应等于 `full_score`（容差 0.01）。
    /// 不一致只告警（有的卷子有选做题），由调用方决定是否继续。
    pub fn items_score_sum(&self) -> f32 {
        let obj: f32 = self.objective.iter().map(|c| c.score).sum();
        let sub: f32 = self.subjective.iter().map(|c| c.max_score).sum();
        obj + sub
    }

    /// 校验映射的完整性。返回 Err 即不可导入（错误信息逐条列出，便于教师修模板）。
    pub fn validate(&self) -> GaResult<()> {
        let mut errs: Vec<String> = Vec::new();

        if self.item_count() == 0 {
            errs.push("没有任何题目列（objective / subjective 都是空的）".into());
        }
        if self.full_score <= 0.0 {
            errs.push(format!("full_score 必须为正，当前 {}", self.full_score));
        }
        let sum = self.items_score_sum();
        if (sum - self.full_score).abs() > 0.01 {
            errs.push(format!(
                "各题分值之和 {sum:.2} ≠ full_score {:.2}（有选做题请把分值改成 0 并人工核对）",
                self.full_score
            ));
        }

        // 列号 / 标签重复检查（客观 + 主观一起查，两表不允许抢同一列）。
        let mut seen_col: Vec<(usize, &str)> = Vec::new();
        if let Some(n) = self.col_name {
            seen_col.push((n, "姓名"));
        }
        if let Some(n) = self.col_class {
            seen_col.push((n, "班级"));
        }
        if let Some(n) = self.col_total {
            seen_col.push((n, "总分"));
        }
        for c in &self.objective {
            seen_col.push((c.col, "客观题"));
        }
        for c in &self.subjective {
            seen_col.push((c.col, "主观题"));
        }
        if seen_col.iter().any(|(c, _)| *c == self.col_student_id) {
            errs.push(format!("学号列 {} 与其他列冲突", self.col_student_id));
        }
        for (i, (c, kind)) in seen_col.iter().enumerate() {
            for (c2, kind2) in seen_col.iter().skip(i + 1) {
                if c == c2 {
                    errs.push(format!("{kind} 列 {c} 与 {kind2} 列冲突"));
                }
            }
        }

        let mut labels: Vec<&str> = Vec::new();
        for c in &self.objective {
            labels.push(&c.label);
            if c.score < 0.0 {
                errs.push(format!("客观题 {} 分值为负", c.label));
            }
            if c.options.is_empty() {
                errs.push(format!("客观题 {} 没有选项集", c.label));
            }
            // 自动识别草稿用 "?" 占位答案——这里会把没填答案的题全部点名。
            if !c.options.contains(&c.answer) {
                errs.push(format!(
                    "客观题 {} 的答案 {} 不在选项集 {:?} 里（自动识别草稿需教师补填答案）",
                    c.label, c.answer, c.options
                ));
            }
        }
        for c in &self.subjective {
            labels.push(&c.label);
            if c.max_score <= 0.0 {
                errs.push(format!("主观题 {} 满分必须为正", c.label));
            }
        }
        labels.sort_unstable();
        for w in labels.windows(2) {
            if w[0] == w[1] {
                errs.push(format!("题号标签 {} 重复", w[0]));
                break;
            }
        }

        if errs.is_empty() {
            Ok(())
        } else {
            Err(GaError::Spec(errs.join("；")))
        }
    }

    /// 序列化成 JSON 模板（`.grade.json`，按学校+系统+考试类型存盘复用）。
    pub fn to_json(&self) -> GaResult<String> {
        serde_json::to_string_pretty(self).map_err(|e| GaError::Spec(e.to_string()))
    }

    /// 从 JSON 模板恢复。
    pub fn from_json(json: &str) -> GaResult<Self> {
        serde_json::from_str(json).map_err(|e| GaError::Spec(format!("模板解析失败：{e}")))
    }
}

/// 自动识别的草稿产物：spec（答案留 "?" 占位）+ 识别说明。
#[derive(Debug, Clone)]
pub struct AutoDraft {
    pub spec: ImportSpec,
    pub notes: Vec<String>,
}

/// 表头关键字（按优先级）。
const ID_KEYS: [&str; 2] = ["学号", "考号"];
const NAME_KEYS: [&str; 2] = ["姓名", "名字"];
const CLASS_KEYS: [&str; 1] = ["班级"];
const TOTAL_KEYS: [&str; 2] = ["总分", "总评"];

/// 尽力而为的表头识别（设计方案 §一）。
///
/// - 在前 [`HEADER_SCAN_ROWS`] 行里找「关键字命中最多」的一行作为表头行；
/// - 命中「学号/考号」→ 学号列，「姓名」→ 姓名列，「班级」→ 班级列，「总分」→ 总分列；
/// - 其余列按数据形态猜：全部非缺考值都是单个字母 → 客观题（选项集取观测到的
///   字母集，答案占位 `"?"`），否则 → 主观题（满分取观测最大值，向上取整）；
/// - 识别不出的地方写进 `notes`，绝不静默猜测。
pub fn autodetect(grid: &[Vec<String>]) -> AutoDraft {
    let mut notes: Vec<String> = Vec::new();

    // ── 1) 定位表头行：关键字命中数最多者 ──
    let mut header_row = 0usize;
    let mut best_hits = 0i32;
    for (ri, row) in grid.iter().take(HEADER_SCAN_ROWS).enumerate() {
        let hits: i32 = row
            .iter()
            .map(|c| c.trim())
            .filter(|c| {
                ID_KEYS.iter().chain(NAME_KEYS.iter()).chain(CLASS_KEYS.iter()).chain(TOTAL_KEYS.iter()).any(|k| c.contains(k))
            })
            .count() as i32;
        if hits > best_hits {
            best_hits = hits;
            header_row = ri;
        }
    }
    if best_hits == 0 {
        notes.push("前 5 行没找到「学号/考号/姓名/班级」等关键字，已按第 1 行作表头——请人工核对。".into());
    }
    let header = grid.get(header_row).cloned().unwrap_or_default();
    let data_rows: Vec<&Vec<String>> = grid
        .iter()
        .enumerate()
        .filter(|(ri, r)| *ri > header_row && !r.iter().all(|c| c.trim().is_empty()))
        .map(|(_, r)| r)
        .collect();

    // ── 2) 关键字列 ──
    let find_key = |keys: &[&str]| -> Option<usize> {
        header
            .iter()
            .position(|h| keys.iter().any(|k| h.trim().contains(k)))
    };
    let col_student_id = find_key(&ID_KEYS).unwrap_or(0);
    let col_name = find_key(&NAME_KEYS);
    let col_class = find_key(&CLASS_KEYS);
    let col_total = find_key(&TOTAL_KEYS);
    if find_key(&ID_KEYS).is_none() {
        notes.push("没识别出「学号/考号」列，默认用第 0 列——请人工核对。".into());
    }

    // ── 3) 其余列按数据形态猜题目 ──
    let mut objective: Vec<ObjectiveCol> = Vec::new();
    let mut subjective: Vec<SubjectiveCol> = Vec::new();
    for (ci, head) in header.iter().enumerate() {
        if ci == col_student_id || Some(ci) == col_name || Some(ci) == col_class || Some(ci) == col_total
        {
            continue;
        }
        let label = if head.trim().is_empty() {
            format!("第{}列", ci + 1)
        } else {
            head.trim().to_string()
        };
        // 收集该列非缺考的非空值
        let mut values: Vec<String> = Vec::new();
        for row in &data_rows {
            let v = row.get(ci).map(|s| s.trim().to_string()).unwrap_or_default();
            if v.is_empty() {
                continue;
            }
            if ["-1", "缺考", "缺", "/", "-"].contains(&v.as_str()) {
                continue;
            }
            values.push(v.to_uppercase());
        }
        if values.is_empty() {
            continue; // 整列空（可能是合并单元格的装饰列）
        }
        let all_single_letter = values.iter().all(|v| {
            v.chars().count() == 1 && v.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        });
        if all_single_letter {
            let mut options: Vec<String> = values.clone();
            options.sort();
            options.dedup();
            objective.push(ObjectiveCol {
                col: ci,
                label,
                answer: "?".into(),
                score: 1.0,
                options,
            });
        } else {
            let max_observed = values
                .iter()
                .filter_map(|v| v.parse::<f32>().ok())
                .fold(0.0f32, |a, b| a.max(b));
            subjective.push(SubjectiveCol {
                col: ci,
                label,
                max_score: max_observed.ceil().max(1.0),
            });
        }
    }

    if !objective.is_empty() {
        notes.push(format!(
            "识别出 {} 道客观题草稿——**答案全部留 \"?\" 占位，必须人工补填后才能分析**；分值默认每题 1 分，请按卷面调整。",
            objective.len()
        ));
    }
    if !subjective.is_empty() {
        notes.push(format!(
            "识别出 {} 道主观题草稿——满分取观测最大值向上取整，若无人考满分请人工改大。",
            subjective.len()
        ));
    }

    let full_score = objective.iter().map(|c| c.score).sum::<f32>()
        + subjective.iter().map(|c| c.max_score).sum::<f32>();

    AutoDraft {
        spec: ImportSpec {
            header_row,
            col_student_id,
            col_name,
            col_class,
            col_total,
            objective,
            subjective,
            missing_tokens: default_missing_tokens(),
            full_score,
        },
        notes,
    }
}

/// 表头扫描行数（设计方案 §一：扫前 5 行）。
pub const HEADER_SCAN_ROWS: usize = 5;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_catches_unfilled_answers_and_conflicts() {
        let mut spec = ImportSpec {
            header_row: 0,
            col_student_id: 0,
            col_name: Some(1),
            col_class: None,
            col_total: None,
            objective: vec![ObjectiveCol {
                col: 1, // 与姓名列冲突
                label: "T1".into(),
                answer: "A".into(),
                score: 2.0,
                options: vec!["A".into(), "B".into()],
            }],
            subjective: vec![SubjectiveCol { col: 2, label: "T1".into(), max_score: 8.0 }],
            missing_tokens: default_missing_tokens(),
            full_score: 10.0,
        };
        let err = spec.validate().unwrap_err().to_string();
        assert!(err.contains("冲突"), "应报列冲突：{err}");
        assert!(err.contains("重复"), "应报标签重复：{err}");

        // 修好冲突与重复后，把答案换成自动识别草稿的 "?" 占位 → 必须被点名
        spec.objective[0].col = 3;
        spec.subjective[0].label = "T2".into();
        spec.objective[0].answer = "?".into();
        let err = spec.validate().unwrap_err().to_string();
        assert!(err.contains("T1 的答案"), "应点名未填答案的题：{err}");

        spec.objective[0].answer = "A".into();
        assert!(spec.validate().is_ok());

        // 分值之和 ≠ full_score
        spec.full_score = 99.0;
        let err = spec.validate().unwrap_err().to_string();
        assert!(err.contains("≠ full_score"), "{err}");
    }

    #[test]
    fn json_template_roundtrip() {
        let spec = ImportSpec {
            header_row: 2,
            col_student_id: 0,
            col_name: Some(1),
            col_class: Some(2),
            col_total: Some(3),
            objective: vec![ObjectiveCol {
                col: 4,
                label: "T1".into(),
                answer: "B".into(),
                score: 2.5,
                options: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            }],
            subjective: vec![SubjectiveCol { col: 5, label: "Q16".into(), max_score: 10.0 }],
            missing_tokens: vec!["缺考".into()],
            full_score: 12.5,
        };
        let json = spec.to_json().unwrap();
        let back = ImportSpec::from_json(&json).unwrap();
        assert_eq!(back, spec);
    }

    #[test]
    fn autodetect_finds_header_and_item_kinds() {
        // 表头在第 2 行（0-based），前面是系统标题与合并单元格残渣。
        let grid = vec![
            vec!["2026 学年第一学期期中考试（数学）".into()],
            vec![],
            vec![
                "考号".into(), "姓名".into(), "班级".into(), "总分".into(),
                "T1".into(), "T2".into(), "Q16".into(),
            ],
            vec!["20260101".into(), "张三".into(), "初三(2)".into(), "92".into(), "A".into(), "C".into(), "8".into()],
            vec!["20260102".into(), "李四".into(), "初三(2)".into(), "75".into(), "B".into(), "A".into(), "6".into()],
            vec!["20260103".into(), "王五".into(), "初三(2)".into(), "88".into(), "A".into(), "B".into(), "7".into()],
        ];
        let draft = autodetect(&grid);
        assert_eq!(draft.spec.header_row, 2);
        assert_eq!(draft.spec.col_student_id, 0);
        assert_eq!(draft.spec.col_name, Some(1));
        assert_eq!(draft.spec.col_class, Some(2));
        assert_eq!(draft.spec.col_total, Some(3));
        assert_eq!(draft.spec.objective.len(), 2, "T1/T2 是单字母 → 客观题");
        assert_eq!(draft.spec.subjective.len(), 1, "Q16 是数值 → 主观题");
        assert_eq!(draft.spec.objective[0].options, vec!["A", "B"]);
        assert_eq!(draft.spec.objective[0].answer, "?", "答案必须占位待教师补填");
        assert_eq!(draft.spec.subjective[0].max_score, 8.0, "主观满分取观测最大值");
        assert!(
            draft.notes.iter().any(|n| n.contains("补填")),
            "说明里必须提醒补填答案"
        );
    }
}
