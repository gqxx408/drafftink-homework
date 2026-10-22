//! # Excel 导入 + 数据清洗（设计方案 §一）
//!
//! 读表本身不难，难在清洗。这里实现方案点名的四条规则（缺一不可）：
//!
//! 1. **缺考**：不计入统计，但单独列出并计数（`StudentRow.absent`）；
//! 2. **客观题空答**：记 0 分，但在选项分析里单列 **omit**——"不会"和"没答"是两回事；
//! 3. **多选/部分给分**：走主观题通道，不参与 KR-20（二元计分专用）；
//! 4. **重复学号**：告警并保留最后一次。
//!
//! 另加一条防御性核对：阅卷系统自带的总分列与逐题得分之和不一致时告警
//! （只告警不阻拦——逐题明细是权威，总分列可能是四舍五入的）。
//!
//! 多 sheet 布局兼容：有的系统按班级分 sheet（列结构相同），有的全在一个
//! sheet 加一列班级。这里**把每个 sheet 都用同一份 spec 解析后拼接**，
//! 班级列缺失时回退用 sheet 名——两种布局一套代码。

use std::io::Cursor;
use std::path::Path;

use calamine::{Data, Reader};

use crate::spec::ImportSpec;
use crate::{GaError, GaResult};

/// 一个学生在某道题上的作答明细。
#[derive(Debug, Clone, PartialEq)]
pub struct CellAnswer {
    /// 原始值（客观题 = 选项字母大写；主观题 = 分数原文）。
    pub raw: String,
    /// 计分：客观题答对 = 该题分值，错/空 = 0；主观题 = 解析后的分数（越界截断）。
    pub score: f32,
    /// 是否答对（仅客观题有效；主观题为 `None`）。
    pub is_correct: Option<bool>,
    /// 客观题空答（omit）——"不会"和"没答"是两回事，选项分析里单列。
    pub omitted: bool,
}

/// 一名学生的一行（清洗后）。
#[derive(Debug, Clone, PartialEq)]
pub struct StudentRow {
    /// 学号/考号（跨考试追踪的主键）。
    pub code: String,
    pub name: String,
    /// 班级：优先取班级列，其次 sheet 名（按班分 sheet 的布局）。
    pub class: String,
    /// 缺考：不计入统计，但单独列出并计数。
    pub absent: bool,
    /// 各题作答，顺序 = spec.objective ++ spec.subjective。
    pub answers: Vec<CellAnswer>,
    /// 阅卷系统自带的总分（交叉核对用；未提供为 `None`）。
    pub sheet_total: Option<f32>,
}

/// 题目元数据（顺序与 `StudentRow.answers` 下标对齐）。
#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Objective { answer: String, score: f32, options: Vec<String> },
    Subjective { max_score: f32 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemMeta {
    pub label: String,
    pub kind: ItemKind,
}

/// 一条清洗告警（进报告的「数据质量」段）。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ImportIssue {
    pub kind: String,
    pub detail: String,
}

/// 清洗后的整场考试。
#[derive(Debug, Clone)]
pub struct ExamData {
    pub spec: ImportSpec,
    pub items: Vec<ItemMeta>,
    /// 已去重（重复学号保留最后一次并告警）、含缺考生（`absent = true`）。
    pub students: Vec<StudentRow>,
    pub issues: Vec<ImportIssue>,
}

impl ExamData {
    /// 实考人数（非缺考）。
    pub fn n_present(&self) -> usize {
        self.students.iter().filter(|s| !s.absent).count()
    }

    /// 缺考人数。
    pub fn n_absent(&self) -> usize {
        self.students.iter().filter(|s| s.absent).count()
    }

    /// 学生逐题得分矩阵（行=实考生，列=题目），S-P 表与 CTT 的输入。
    pub fn present_score_matrix(&self) -> Vec<Vec<f32>> {
        self.students
            .iter()
            .filter(|s| !s.absent)
            .map(|s| s.answers.iter().map(|a| a.score).collect())
            .collect()
    }
}

/// 从 xlsx/xls/csv 文件读入并清洗（第一个参数是路径）。
///
/// 所有 sheet 都解析（按班分 sheet 的布局），sheet 名在无班级列时充当班级。
pub fn read_exam(path: &Path, spec: &ImportSpec) -> GaResult<ExamData> {
    let mut workbook = calamine::open_workbook_auto(path)
        .map_err(|e| GaError::Io(format!("打不开 {}: {e}", path.display())))?;
    // calamine 0.24 的 sheet_names() 直接返回 Vec<String>（非 Result）
    let sheet_names = workbook.sheet_names();
    if sheet_names.is_empty() {
        return Err(GaError::Data("工作簿里没有任何 sheet".into()));
    }
    let mut grids: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    for name in &sheet_names {
        let range = workbook
            .worksheet_range(name)
            .map_err(|e| GaError::Io(format!("读 sheet「{name}」失败：{e}")))?;
        grids.push((
            name.clone(),
            range
                .rows()
                .map(|r| r.iter().map(cell_to_string).collect())
                .collect(),
        ));
    }
    clean_grids(&grids, spec)
}

/// 从内存字节流读入（将来 Tauri 界面用：前端传字节，不落盘）。
pub fn read_exam_bytes(bytes: &[u8], spec: &ImportSpec) -> GaResult<ExamData> {
    let mut workbook = calamine::Xlsx::new(Cursor::new(bytes.to_vec()))
        .map_err(|e| GaError::Io(format!("解析字节流失败：{e}")))?;
    let sheet_names = workbook.sheet_names();
    let mut grids: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    for name in &sheet_names {
        let range = workbook
            .worksheet_range(name)
            .map_err(|e| GaError::Io(format!("读 sheet「{name}」失败：{e}")))?;
        grids.push((
            name.clone(),
            range
                .rows()
                .map(|r| r.iter().map(cell_to_string).collect())
                .collect(),
        ));
    }
    clean_grids(&grids, spec)
}

/// 读第一个 sheet 的字符串网格（[`crate::spec::autodetect`] 的输入）。
///
/// 单元格转字符串走与 [`read_exam`] 相同的规范化（Float 去尾零等）。
pub fn read_grid_first_sheet(path: &Path) -> GaResult<Vec<Vec<String>>> {
    let mut workbook = calamine::open_workbook_auto(path)
        .map_err(|e| GaError::Io(format!("打不开 {}: {e}", path.display())))?;
    let sheet_names = workbook.sheet_names();
    let name = sheet_names
        .first()
        .ok_or_else(|| GaError::Data("工作簿没有任何 sheet".into()))?;
    let range = workbook
        .worksheet_range(name)
        .map_err(|e| GaError::Io(format!("读 sheet「{name}」失败：{e}")))?;
    Ok(range
        .rows()
        .map(|r| r.iter().map(cell_to_string).collect())
        .collect())
}

/// 清洗主入口（对字符串网格，便于测试）。
///
/// 多个 sheet 各自按 spec 解析后拼接；每个 sheet 的表头行都用 `spec.header_row`。
pub fn clean_grids(sheets: &[(String, Vec<Vec<String>>)], spec: &ImportSpec) -> GaResult<ExamData> {
    spec.validate()?;

    let items: Vec<ItemMeta> = spec
        .objective
        .iter()
        .map(|c| ItemMeta {
            label: c.label.clone(),
            kind: ItemKind::Objective {
                answer: c.answer.to_uppercase(),
                score: c.score,
                options: c.options.iter().map(|o| o.to_uppercase()).collect(),
            },
        })
        .chain(spec.subjective.iter().map(|c| ItemMeta {
            label: c.label.clone(),
            kind: ItemKind::Subjective { max_score: c.max_score },
        }))
        .collect();

    let mut issues: Vec<ImportIssue> = Vec::new();
    let mut students: Vec<StudentRow> = Vec::new();

    for (sheet_name, grid) in sheets {
        parse_sheet(sheet_name, grid, spec, &items, &mut students, &mut issues);
    }

    // ── 清洗规则 4：重复学号告警并保留最后一次 ──
    dedupe_keep_last(&mut students, &mut issues);

    if students.is_empty() {
        return Err(GaError::Data(
            "没有读到任何学生行——请检查 header_row 是否指向表头行".into(),
        ));
    }
    // 缺考之外一个实考都没有，后面所有统计都是除零
    if students.iter().all(|s| s.absent) {
        return Err(GaError::Data("全部学生都是缺考，无法分析".into()));
    }

    // ── 总分交叉核对（逐题得分是权威；不一致只告警）──
    for s in &students {
        if s.absent {
            continue;
        }
        if let Some(t) = s.sheet_total {
            let computed: f32 = s.answers.iter().map(|a| a.score).sum();
            if (computed - t).abs() > 0.01 {
                issues.push(ImportIssue {
                    kind: "总分不一致".into(),
                    detail: format!(
                        "{} {}：逐题合计 {computed:.2} ≠ 阅卷系统总分 {t:.2}（以逐题为准）",
                        s.code, s.name
                    ),
                });
            }
        }
    }

    Ok(ExamData { spec: spec.clone(), items, students, issues })
}

/// 解析一个 sheet 成学生行（不查重——查重放在跨 sheet 汇总之后）。
fn parse_sheet(
    sheet_name: &str,
    grid: &[Vec<String>],
    spec: &ImportSpec,
    items: &[ItemMeta],
    out: &mut Vec<StudentRow>,
    issues: &mut Vec<ImportIssue>,
) {
    // 题目列号表（顺序与 items 对齐）
    let item_cols: Vec<usize> = spec
        .objective
        .iter()
        .map(|c| c.col)
        .chain(spec.subjective.iter().map(|c| c.col))
        .collect();

    for (ri, row) in grid.iter().enumerate() {
        if ri <= spec.header_row {
            continue; // 表头及之前
        }
        let get = |ci: usize| -> String {
            row.get(ci).map(|s| s.trim().to_string()).unwrap_or_default()
        };

        let code = get(spec.col_student_id);
        if code.is_empty() {
            continue; // 整行没学号 = 残渣行，静默跳过
        }
        let name = spec.col_name.map(get).unwrap_or_default();
        let class = spec
            .col_class
            .map(get)
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| sheet_name.to_string());

        let raw_items: Vec<String> = item_cols.iter().map(|ci| get(*ci)).collect();

        // ── 清洗规则 1：缺考（命中缺考标记且整行题目无有效作答）──
        let hit_missing = raw_items.iter().any(|v| spec.missing_tokens.contains(v));
        let all_missing_or_empty = raw_items
            .iter()
            .all(|v| v.is_empty() || spec.missing_tokens.contains(v));
        if hit_missing && all_missing_or_empty {
            out.push(StudentRow {
                code,
                name,
                class,
                absent: true,
                answers: raw_items
                    .into_iter()
                    .map(|raw| CellAnswer { raw, score: 0.0, is_correct: None, omitted: false })
                    .collect(),
                sheet_total: spec.col_total.map(get).and_then(|v| parse_score(&v)),
            });
            continue;
        }

        // ── 逐题计分 ──
        let mut answers: Vec<CellAnswer> = Vec::with_capacity(items.len());
        for (raw, meta) in raw_items.into_iter().zip(items) {
            match &meta.kind {
                ItemKind::Objective { answer, score, options } => {
                    let score = *score;
                    let v = raw.to_uppercase();
                    if v.is_empty() {
                        // 规则 2：客观题空答 → 记 0 分，选项分析里单列 omit
                        answers.push(CellAnswer { raw, score: 0.0, is_correct: Some(false), omitted: true });
                    } else if spec.missing_tokens.contains(&v) {
                        // 单题缺考标记混在有效行里：与空答同口径（0 分，不计 omit）
                        issues.push(ImportIssue {
                            kind: "单题缺考标记".into(),
                            detail: format!("{code} {name} 在某题填了缺考标记「{raw}」，按 0 分计"),
                        });
                        answers.push(CellAnswer { raw, score: 0.0, is_correct: Some(false), omitted: false });
                    } else if !options.contains(&v) {
                        // 选项异常（不在选项集里）：0 分 + 告警，保留原文供排查
                        issues.push(ImportIssue {
                            kind: "选项异常".into(),
                            detail: format!("{code} {name} 填了「{raw}」，不在选项集 {options:?}，按 0 分计"),
                        });
                        answers.push(CellAnswer { raw, score: 0.0, is_correct: Some(false), omitted: false });
                    } else {
                        let correct = v == answer.as_str();
                        answers.push(CellAnswer {
                            raw: v,
                            score: if correct { score } else { 0.0 },
                            is_correct: Some(correct),
                            omitted: false,
                        });
                    }
                }
                ItemKind::Subjective { max_score } => {
                    let max_score = *max_score;
                    if raw.is_empty() || spec.missing_tokens.contains(&raw) {
                        answers.push(CellAnswer { raw, score: 0.0, is_correct: None, omitted: false });
                    } else {
                        match parse_score(&raw) {
                            Some(v) if v > max_score => {
                                issues.push(ImportIssue {
                                    kind: "分数越界".into(),
                                    detail: format!("{code} {name} 得 {v:.2} 超过满分 {max_score:.2}，按满分计"),
                                });
                                answers.push(CellAnswer { raw, score: max_score, is_correct: None, omitted: false });
                            }
                            Some(v) if v < 0.0 => {
                                issues.push(ImportIssue {
                                    kind: "负分".into(),
                                    detail: format!("{code} {name} 得 {v:.2} 为负，按 0 计"),
                                });
                                answers.push(CellAnswer { raw, score: 0.0, is_correct: None, omitted: false });
                            }
                            Some(v) => {
                                answers.push(CellAnswer { raw, score: v, is_correct: None, omitted: false })
                            }
                            None => {
                                issues.push(ImportIssue {
                                    kind: "分数无法解析".into(),
                                    detail: format!("{code} {name} 的「{raw}」不是数字，按 0 分计"),
                                });
                                answers.push(CellAnswer { raw, score: 0.0, is_correct: None, omitted: false });
                            }
                        }
                    }
                }
            }
        }

        out.push(StudentRow {
            code,
            name,
            class,
            absent: false,
            answers,
            sheet_total: spec.col_total.map(get).and_then(|v| parse_score(&v)),
        });
    }
}

/// 重复学号：告警并保留最后一次（清洗规则 4）。
fn dedupe_keep_last(students: &mut Vec<StudentRow>, issues: &mut Vec<ImportIssue>) {
    // 收集重复的 code
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for s in students.iter() {
        *counts.entry(s.code.clone()).or_default() += 1;
    }
    let duplicated: std::collections::BTreeSet<String> = counts
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(code, _)| code)
        .collect();
    if duplicated.is_empty() {
        return;
    }
    // 保留每个 code 的最后一次出现
    let mut last_index: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (i, s) in students.iter().enumerate() {
        last_index.insert(s.code.clone(), i);
    }
    let keep: std::collections::BTreeSet<usize> = last_index.into_values().collect();
    let mut kept = Vec::with_capacity(keep.len());
    for (i, s) in students.drain(..).enumerate() {
        if keep.contains(&i) {
            kept.push(s);
        }
    }
    *students = kept;
    for code in duplicated {
        issues.push(ImportIssue {
            kind: "重复学号".into(),
            detail: format!("学号 {code} 出现多次，保留最后一次"),
        });
    }
}

/// 单元格 → 规范化字符串（Float 去掉无意义的尾零：92.0 → "92"）。
fn cell_to_string(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => format!("{dt}"),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#ERR:{e}"),
    }
}

/// 解析分数（容忍全角数字与百分号外的一切常规写法交给 f32）。
fn parse_score(s: &str) -> Option<f32> {
    let t = s.trim().replace('（', "(").replace('）', ")");
    t.parse::<f32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{ObjectiveCol, SubjectiveCol};

    fn spec() -> ImportSpec {
        ImportSpec {
            header_row: 0,
            col_student_id: 0,
            col_name: Some(1),
            col_class: None,
            col_total: Some(4),
            objective: vec![ObjectiveCol {
                col: 2,
                label: "T1".into(),
                answer: "A".into(),
                score: 2.0,
                options: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            }],
            subjective: vec![SubjectiveCol { col: 3, label: "Q16".into(), max_score: 8.0 }],
            missing_tokens: ["-1", "缺考", "缺", "/", "-"].iter().map(|s| s.to_string()).collect(),
            full_score: 10.0,
        }
    }

    fn header() -> Vec<String> {
        vec!["考号".into(), "姓名".into(), "T1".into(), "Q16".into(), "总分".into()]
    }

    #[test]
    fn cleaning_rules_absent_omit_duplicate_total_check() {
        let grid = vec![
            header(),
            // 正常行：答对 + 6 分
            vec!["001".into(), "张三".into(), "A".into(), "6".into(), "8".into()],
            // 空答客观题 → omit；总分列故意写错 → 交叉核对告警
            vec!["002".into(), "李四".into(), "".into(), "7".into(), "9".into()],
            // 缺考生：整行缺考标记
            vec!["003".into(), "王五".into(), "缺考".into(), "缺考".into(), "0".into()],
            // 重复学号 001（保留最后一次：错题 + 8 分）
            vec!["001".into(), "张三".into(), "B".into(), "8".into(), "8".into()],
            // 选项异常（填了 E）
            vec!["004".into(), "赵六".into(), "E".into(), "5".into(), "5".into()],
            // 主观分越界
            vec!["005".into(), "钱七".into(), "A".into(), "9".into(), "11".into()],
        ];
        let data = clean_grids(&[("Sheet1".into(), grid)], &spec()).unwrap();

        // 重复学号：001 保留最后一次，共 5 行
        assert_eq!(data.students.len(), 5);
        assert_eq!(data.n_present(), 4);
        assert_eq!(data.n_absent(), 1);
        let issues = &data.issues;
        assert!(issues.iter().any(|i| i.kind == "重复学号" && i.detail.contains("001")));
        assert!(issues.iter().any(|i| i.kind == "总分不一致" && i.detail.contains("002")));
        assert!(issues.iter().any(|i| i.kind == "选项异常" && i.detail.contains("004")));
        assert!(issues.iter().any(|i| i.kind == "分数越界" && i.detail.contains("005")));

        let zhang = data.students.iter().find(|s| s.code == "001").unwrap();
        assert!(!zhang.absent);
        assert_eq!(zhang.answers[0].raw, "B");
        assert_eq!(zhang.answers[0].score, 0.0, "保留最后一次（答错）");
        assert_eq!(zhang.answers[1].score, 8.0);

        let li = data.students.iter().find(|s| s.code == "002").unwrap();
        assert!(li.answers[0].omitted, "客观空答必须标记 omit");
        assert_eq!(li.answers[0].score, 0.0);

        let wang = data.students.iter().find(|s| s.code == "003").unwrap();
        assert!(wang.absent, "缺考整行标记 absent");
    }

    #[test]
    fn sheet_name_used_as_class_fallback() {
        let grid = vec![
            header(),
            vec!["001".into(), "张三".into(), "A".into(), "6".into(), "8".into()],
        ];
        let data =
            clean_grids(&[("初三(2)班".into(), grid)], &spec()).unwrap();
        assert_eq!(data.students[0].class, "初三(2)班");
    }

    #[test]
    fn all_absent_is_data_error() {
        let grid = vec![
            header(),
            vec!["001".into(), "张三".into(), "-1".into(), "-1".into(), "0".into()],
        ];
        let err = clean_grids(&[("s".into(), grid)], &spec()).unwrap_err();
        assert!(err.to_string().contains("全部学生都是缺考"));
    }
}
