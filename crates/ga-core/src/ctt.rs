//! # 第二层：题目质量（CTT）+ 信度（设计方案 §二·第二层、§五）
//!
//! | 指标 | 口径 | 阈值 |
//! |---|---|---|
//! | 难度 P | 客观题 = 答对率；主观题 = 均分/满分 | 0.3–0.85 适宜 |
//! | 区分度 D | 高分组 P − 低分组 P（**前 27% vs 后 27%**） | ≥0.3 优良，<0.2 需修订 |
//! | 修正点二列 | 该题 0/1（或得分）与**剔除该题后的总分**的 Pearson 相关 | ≥0.2 可用，0.3+ 良好 |
//! | 负区分度 | D < 0 | **最强警报**（疑答案错/题目歧义） |
//! | KR-20 | 全二元计分专用，数值上等于 Cronbach α | ≥0.7 可接受 |
//! | Cronbach α | 含部分给分 | ≥0.7 可接受，高利害 ≥0.8 |
//!
//! **点二列用「修正」（剔除该题）口径**：不剔除会把题目自身分数算进总分，
//! 系统性地高估区分差的题。方案原文写「与总分的 Pearson 相关」，这里取
//! 测量学标准做法并在此注明。
//!
//! ## 可信度门槛（§五，硬规则）
//!
//! - 题目 `n_valid < 30` → `reliable = false`：指标照算但**不给淘汰建议**；
//! - `n_valid < 100` → `preliminary = true`：区分度标注「初步结果」；
//! - 小样本（27% 分组组员过少）时 D 直接置 `None`，**优先看点二列**——
//!   它利用全部数据而非只比较两端。

use crate::import::{ExamData, ItemKind, ItemMeta};
use crate::{MIN_RELIABLE_N, PRELIMINARY_N};

/// 单题 CTT 结果。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CttItem {
    pub label: String,
    /// "objective" / "subjective"。
    pub kind: String,
    /// 有效样本量（实考生数）——**决定指标可不可信**。
    pub n_valid: usize,
    /// n ≥ 30 才为 true；false 时报告必须标灰且不给淘汰建议。
    pub reliable: bool,
    /// n < 100 → 区分度是「初步结果」。
    pub preliminary: bool,
    /// 难度 P（0–1，越大越易）。
    pub p_value: f32,
    /// 区分度 D（27% 分组）；分组过小为 `None`。
    pub disc_d: Option<f32>,
    /// 修正点二列（客观题）／修正题总相关（主观题）；方差退化为 `None`。
    pub point_biserial: Option<f32>,
    /// **负区分度**：D < 0。疑答案错、题目歧义——必须单列强警报。
    pub negative_disc: bool,
    /// 客观题空答率（omit）；主观题为 `None`。
    pub omit_rate: Option<f32>,
    pub mean_score: f32,
    pub max_score: f32,
    /// 处置建议（`n_valid < 30` 时恒为 [`Advice::InsufficientData`]）。
    pub advice: Advice,
}

/// 处置建议（设计方案 §二 的阈值表）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Advice {
    /// 保留（P/D 均在适宜区间）。
    Keep,
    /// 太易（P > 0.95）：换卷用。
    TooEasy,
    /// 太难（P < 0.2）。
    TooHard,
    /// 区分度 < 0.2：修订后再用。
    Revise,
    /// **负区分度**：先复核答案与题面，复核前从组卷池冻结。
    DeprecatePendingReview,
    /// 样本量不足：只呈现指标，不下结论。
    InsufficientData,
}

impl Advice {
    pub fn as_str(self) -> &'static str {
        match self {
            Advice::Keep => "保留",
            Advice::TooEasy => "太易：留作送分/热身题",
            Advice::TooHard => "太难：检查超纲或讲评后再用",
            Advice::Revise => "区分度低，建议修订",
            Advice::DeprecatePendingReview => "负区分度：复核答案/题面前先冻结",
            Advice::InsufficientData => "样本量不足，仅供参考",
        }
    }
}

/// 整卷信度。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Reliability {
    /// Cronbach α（任何计分形态都可算）。
    pub cronbach_alpha: Option<f32>,
    /// KR-20（仅全卷二元计分时；数值上与 α 相同，单列以对应方案）。
    pub kr20: Option<f32>,
    /// 口径解读（优秀 / 良好 / 可接受 / 不适合高利害决策 / 样本过小）。
    pub interpretation: String,
    /// 题目数量影响信度的提示（α<0.8 且题量少时给出，避免误判卷子差）。
    pub note: String,
}

/// 对整场考试做逐题 CTT + 整卷信度。
///
/// 缺考生已在 `ExamData` 层剔除；这里只看实考生。
pub fn analyze(data: &ExamData) -> (Vec<CttItem>, Reliability) {
    let matrix = data.present_score_matrix();
    let n = matrix.len();
    let k = data.items.len();

    // 每人总分（逐题合计）
    let totals: Vec<f32> = matrix.iter().map(|r| r.iter().sum()).collect();

    // 排序索引（总分降序；同分按行序保证确定性）
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| totals[b].total_cmp(&totals[a]).then(a.cmp(&b)));

    let group_k = {
        let raw = (n as f32 * 0.27).round() as usize;
        if raw == 0 || raw * 2 > n {
            0 // 组太小：27% 分组不可用
        } else {
            raw
        }
    };

    let mut items_out: Vec<CttItem> = Vec::with_capacity(k);
    for (col, meta) in data.items.iter().enumerate() {
        let (max_score, kind_str) = match &meta.kind {
            ItemKind::Objective { score, .. } => (*score, "objective"),
            ItemKind::Subjective { max_score } => (*max_score, "subjective"),
        };
        let scores_col: Vec<f32> = matrix.iter().map(|r| r[col]).collect();
        let mean = scores_col.iter().sum::<f32>() / n as f32;
        let p_value = if max_score > 0.0 { mean / max_score } else { 0.0 };

        // ── 区分度 D（27% 分组）──
        let disc_d = if group_k == 0 {
            None
        } else {
            let hi = &order[..group_k];
            let lo = &order[n - group_k..];
            let p_hi = hi.iter().map(|&i| scores_col[i] / max_score).sum::<f32>() / group_k as f32;
            let p_lo = lo.iter().map(|&i| scores_col[i] / max_score).sum::<f32>() / group_k as f32;
            Some(p_hi - p_lo)
        };

        // ── 修正点二列 / 修正题总相关（剔除本题后的总分）──
        let point_biserial = {
            let corrected: Vec<f32> =
                matrix.iter().map(|r| r.iter().sum::<f32>() - r[col]).collect();
            let x: Vec<f32> = if matches!(meta.kind, ItemKind::Objective { .. }) {
                scores_col.iter().map(|&s| if s > 0.0 { 1.0 } else { 0.0 }).collect()
            } else {
                scores_col.clone()
            };
            pearson(&x, &corrected)
        };

        let omit_rate = match &meta.kind {
            ItemKind::Objective { .. } => {
                let omitted = data
                    .students
                    .iter()
                    .filter(|s| !s.absent)
                    .filter(|s| s.answers[col].omitted)
                    .count();
                Some(omitted as f32 / n as f32)
            }
            ItemKind::Subjective { .. } => None,
        };

        let negative_disc = disc_d.is_some_and(|d| d < 0.0);
        let reliable = n >= MIN_RELIABLE_N;
        let preliminary = n < PRELIMINARY_N;

        let advice = if !reliable {
            Advice::InsufficientData
        } else if negative_disc {
            Advice::DeprecatePendingReview
        } else if p_value > 0.95 && disc_d.is_none_or(|d| d < 0.2) {
            Advice::TooEasy
        } else if p_value < 0.2 && disc_d.is_none_or(|d| d < 0.2) {
            Advice::TooHard
        } else if disc_d.is_some_and(|d| d < 0.2) {
            Advice::Revise
        } else {
            Advice::Keep
        };

        items_out.push(CttItem {
            label: meta.label.clone(),
            kind: kind_str.into(),
            n_valid: n,
            reliable,
            preliminary,
            p_value,
            disc_d,
            point_biserial,
            negative_disc,
            omit_rate,
            mean_score: mean,
            max_score,
            advice,
        });
    }

    let reliability = compute_reliability(&matrix, &data.items);
    (items_out, reliability)
}

/// 整卷信度：全二元 → KR-20（与 α 同值，单列以对应方案口径）；含部分给分 → 仅 α。
fn compute_reliability(matrix: &[Vec<f32>], items: &[ItemMeta]) -> Reliability {
    let n = matrix.len();
    let k = items.len();
    let all_binary = items
        .iter()
        .all(|m| matches!(m.kind, ItemKind::Objective { .. }));

    let totals: Vec<f32> = matrix.iter().map(|r| r.iter().sum()).collect();
    let mean_total = totals.iter().sum::<f32>() / n as f32;
    let var_total = sample_variance(&totals, mean_total);

    let item_var_sum: f32 = (0..k)
        .map(|c| {
            let col: Vec<f32> = matrix.iter().map(|r| r[c]).collect();
            let m = col.iter().sum::<f32>() / n as f32;
            sample_variance(&col, m)
        })
        .sum();

    let alpha = if k < 2 || var_total <= 1e-12 {
        None
    } else {
        Some(k as f32 / (k - 1) as f32 * (1.0 - item_var_sum / var_total))
    };

    let interpretation = match alpha {
        Some(a) if a >= 0.90 => "优秀".into(),
        Some(a) if a >= 0.80 => "良好".into(),
        Some(a) if a >= 0.70 => "可接受".into(),
        Some(a) if a < 0.30 => "样本过小或题目极差，指标无意义".into(),
        Some(_) => "不适合高利害决策".into(),
        None => "无法计算（题目不足或总分无差异）".into(),
    };

    // 题目数量直接影响信度（设计方案 §二 的提醒）：α<0.8 且题量少时必须说明，
    // 避免「20 题单元测 α=0.6 → 卷子差」的误判。
    let note = if alpha.is_some_and(|a| a < 0.80) && k < 50 {
        format!(
            "本卷仅 {k} 题。题目数量直接影响信度：平均区分度中等也需要 50–60 题才能达 0.8 以上；\
             题量少的单元测验 α 偏低属正常现象，不宜据此断言卷子质量差。"
        )
    } else {
        String::new()
    };

    Reliability { cronbach_alpha: alpha, kr20: if all_binary { alpha } else { None }, interpretation, note }
}

fn sample_variance(xs: &[f32], mean: f32) -> f32 {
    if xs.len() < 2 {
        return 0.0;
    }
    xs.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / (xs.len() - 1) as f32
}

/// Pearson 相关（任一方差为 0 → None）。
pub fn pearson(xs: &[f32], ys: &[f32]) -> Option<f32> {
    let n = xs.len();
    if n < 3 || xs.len() != ys.len() {
        return None;
    }
    let mx = xs.iter().sum::<f32>() / n as f32;
    let my = ys.iter().sum::<f32>() / n as f32;
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    let mut syy = 0.0;
    for (&x, &y) in xs.iter().zip(ys) {
        let dx = x - mx;
        let dy = y - my;
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    if sxx <= 1e-12 || syy <= 1e-12 {
        return None;
    }
    Some(sxy / (sxx * syy).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{CellAnswer, StudentRow};
    use crate::spec::{ImportSpec, ObjectiveCol};

    /// 手算样例：10 人 × 4 题（3 客观 + 1 主观满分 8）。
    /// 设计成总分有明显分层：前 27% ≈ 3 人（round(10*0.27)=3）。
    fn fixture() -> ExamData {
        let spec = ImportSpec {
            header_row: 0,
            col_student_id: 0,
            col_name: None,
            col_class: None,
            col_total: None,
            objective: vec![
                ObjectiveCol { col: 0, label: "T1".into(), answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] },
                ObjectiveCol { col: 1, label: "T2".into(), answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] },
                ObjectiveCol { col: 2, label: "T3".into(), answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] },
            ],
            subjective: vec![crate::spec::SubjectiveCol { col: 3, label: "Q16".into(), max_score: 4.0 }],
            missing_tokens: vec!["缺考".into()],
            full_score: 10.0,
        };
        // (T1,T2,T3,Q16) —— T3 刻意「低分组全对、高分组全错」→ 负区分度
        let rows: [( &str, [ &str; 3], f32 ); 10] = [
            ("s1", ["A", "A", "B"], 4.0), // 10 分
            ("s2", ["A", "A", "B"], 4.0), // 10
            ("s3", ["A", "A", "B"], 4.0), // 10
            ("s4", ["A", "A", "A"], 3.0), // 9
            ("s5", ["A", "A", "A"], 3.0), // 9
            ("s6", ["A", "B", "A"], 3.0), // 8
            ("s7", ["A", "B", "A"], 2.0), // 7
            ("s8", ["B", "A", "A"], 2.0), // 6
            ("s9", ["B", "B", "A"], 1.0), // 4
            ("s10", ["B", "B", "A"], 0.0), // 2
        ];
        let students = rows
            .into_iter()
            .map(|(code, obj, sub)| StudentRow {
                code: code.into(),
                name: String::new(),
                class: "c".into(),
                absent: false,
                answers: vec![
                    CellAnswer { raw: obj[0].into(), score: if obj[0] == "A" { 2.0 } else { 0.0 }, is_correct: Some(obj[0] == "A"), omitted: false },
                    CellAnswer { raw: obj[1].into(), score: if obj[1] == "A" { 2.0 } else { 0.0 }, is_correct: Some(obj[1] == "A"), omitted: false },
                    CellAnswer { raw: obj[2].into(), score: if obj[2] == "A" { 2.0 } else { 0.0 }, is_correct: Some(obj[2] == "A"), omitted: false },
                    CellAnswer { raw: String::new(), score: sub, is_correct: None, omitted: false },
                ],
                sheet_total: None,
            })
            .collect();
        ExamData {
            spec,
            items: vec![
                crate::import::ItemMeta { label: "T1".into(), kind: ItemKind::Objective { answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] } },
                crate::import::ItemMeta { label: "T2".into(), kind: ItemKind::Objective { answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] } },
                crate::import::ItemMeta { label: "T3".into(), kind: ItemKind::Objective { answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] } },
                crate::import::ItemMeta { label: "Q16".into(), kind: ItemKind::Subjective { max_score: 4.0 } },
            ],
            students,
            issues: vec![],
        }
    }

    #[test]
    fn p_value_and_negative_discrimination() {
        let (items, _) = analyze(&fixture());
        // T3：s1..s3 答错、s4..s10 答对 → P = 0.7
        let t3 = items.iter().find(|i| i.label == "T3").unwrap();
        assert!((t3.p_value - 0.7).abs() < 1e-6, "实际 {}", t3.p_value);
        // T3 的分组（真实总分排序：s4,s5,s1 并列最高 9/9/8 > …）：
        // 高分组 s4,s5,s1 → T3 = A,A,B → P_hi = 2/3；
        // 低分组 s8,s9,s10 → T3 = A,A,A → P_lo = 1 → D = −1/3（负区分度）。
        assert!(
            (t3.disc_d.unwrap() - (-1.0 / 3.0)).abs() < 1e-6,
            "实际 {}",
            t3.disc_d.unwrap()
        );
        assert!(t3.negative_disc);
        // n=10 < 30：可信度门槛生效——不给淘汰建议，但负区分度标记仍在
        assert_eq!(t3.advice, Advice::InsufficientData);

        let t1 = items.iter().find(|i| i.label == "T1").unwrap();
        // T1：s1..s7 对（s8/s9/s10 全错）→ P = 0.7；
        // 高分组 s1..s3 全对 P=1，低分组 s8..s10 全错 P=0 → D = 1.0
        assert!((t1.p_value - 0.7).abs() < 1e-6, "实际 {}", t1.p_value);
        assert!((t1.disc_d.unwrap() - 1.0).abs() < 1e-6, "实际 {}", t1.disc_d.unwrap());
        assert!(!t1.negative_disc);
    }

    #[test]
    fn credibility_gating() {
        let (items, rel) = analyze(&fixture());
        assert!(items.iter().all(|i| i.n_valid == 10));
        assert!(!items.iter().all(|i| i.reliable), "n=10 < 30 → 全部不可靠");
        assert!(items.iter().all(|i| i.preliminary), "n=10 < 100 → 初步结果");
        assert!(items.iter().all(|i| i.advice == Advice::InsufficientData), "小样本不给淘汰建议");
        assert!(rel.cronbach_alpha.is_some());
        assert!(rel.kr20.is_none(), "含主观题 → 不应有 KR-20");
        assert!(rel.note.contains("题目数量"), "小题量提示必须给");
    }

    #[test]
    fn alpha_equals_kr20_on_all_binary() {
        // 把主观题也换成客观题 → 全二元，α 与 KR-20 应相等
        let mut data = fixture();
        data.items[3].kind = ItemKind::Objective { answer: "A".into(), score: 4.0, options: vec!["A".into(), "B".into()] };
        for s in data.students.iter_mut() {
            let correct = s.answers[3].score >= 2.0; // ≥50% 视为「A」
            s.answers[3] = CellAnswer {
                raw: if correct { "A".into() } else { "B".into() },
                score: s.answers[3].score,
                is_correct: Some(correct),
                omitted: false,
            };
        }
        let (_, rel) = analyze(&data);
        let a = rel.cronbach_alpha.unwrap();
        let kr = rel.kr20.unwrap();
        assert!((a - kr).abs() < 1e-6, "全二元时 KR-20 == α：{a} vs {kr}");
    }

    #[test]
    fn guttman_scale_alpha_matches_hand_calc() {
        // 真·完美阶梯（5 人 × 4 题，每层一人）：1111 / 1110 / 1100 / 1000 / 0000。
        // 手算（按本夹具的真实得分：T1-3 每题 2 分，Q16 主观 4/0）：
        //   总分 = 10/6/4/2/0 → 样本方差 14.8；
        //   各题样本方差 = 0.8 + 1.2 + 1.2 + 3.2 = 6.4；
        //   α = (4/3)(1 − 6.4/14.8) ≈ 0.7568（判读「可接受」）。
        // 注意：Guttman 量表的 α 并非 1（列间不是完全相关）——这正是本测试钉住的口径。
        let mut data = fixture();
        let patterns: [[bool; 4]; 5] = [
            [true, true, true, true],
            [true, true, true, false],
            [true, true, false, false],
            [true, false, false, false],
            [false, false, false, false],
        ];
        for (i, s) in data.students.iter_mut().enumerate() {
            if i >= patterns.len() {
                // 夹具多出的学生置缺考（不进矩阵）
                s.absent = true;
                continue;
            }
            for (c, &ok) in patterns[i].iter().enumerate() {
                s.answers[c].score = if ok { 2.0 } else { 0.0 };
                s.answers[c].is_correct = Some(ok);
            }
            // 第 4 题按主观题二值化口径给分（≥2.0 记 1）
            s.answers[3].score = if patterns[i][3] { 4.0 } else { 0.0 };
        }
        let (_, rel) = analyze(&data);
        let a = rel.cronbach_alpha.unwrap();
        assert!((a - 0.7568).abs() < 1e-3, "实际 {a}");
        assert_eq!(rel.interpretation, "可接受");
    }

    #[test]
    fn pearson_known_value() {
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        let y = [2.0, 4.0, 6.0, 8.0, 10.0];
        let r = pearson(&x, &y).unwrap();
        assert!((r - 1.0).abs() < 1e-6);
        assert!(pearson(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]).is_none(), "零方差 → None");
    }
}
