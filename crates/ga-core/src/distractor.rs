//! # 第三层：干扰项分析（设计方案 §二·第三层）
//!
//! 只看「谁错了」没用，要看**为什么这个错误选项如此迷人**。
//!
//! 研究数据很扎心：成熟题库里 53.5%~70.9% 的题至少有一个干扰项无人选择——
//! 你手里的选择题，多半有一半的选项是凑数的。本模块产出：
//!
//! - 各选项选择率（omit 单列：空答不是选项，是「没答」）；
//! - **非功能性干扰项**（选择率 < 5%，形同虚设 → 改写或删除）；
//! - 按能力三分组的 **trace line**：健康的好干扰项选择率随能力上升而**下降**；
//!   各能力组几乎恒定 → 无区分作用；高分组选某干扰项反常高 → 题目可能有歧义
//!   （聪明学生看出了另一种解释）；
//! - 「建议改为三选项」：有干扰项凑数时，一个好三选项题比凑四个选项容易，
//!   且三选项题的测量学性质与四/五选项相当。

use crate::import::ExamData;

/// 非功能性干扰项阈值（选择率 < 5%）。
pub const NONFUNCTIONING_RATE: f32 = 0.05;
/// 高分组选某干扰项 ≥ 15% → 可能有歧义（反常高）。
pub const SUSPICIOUS_TOP_RATE: f32 = 0.15;
/// 能力分组数（高/中/低 三分组）。
const ABILITY_GROUPS: usize = 3;

/// 单个选项的统计。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct OptionStat {
    pub option: String,
    pub count: usize,
    /// 选择率 = count / 有效作答数（omit 不计入分母——没答不算选了某个选项）。
    pub rate: f32,
    pub is_answer: bool,
    /// 选择率 < 5% 且不是正确答案 → 非功能性干扰项。
    pub non_functioning: bool,
}

/// 一个能力组里各选项的选择率（trace line 的一个点）。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TracePoint {
    pub option: String,
    pub rate: f32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AbilityGroup {
    /// "高分组" / "中分组" / "低分组"。
    pub label: String,
    pub n: usize,
    pub points: Vec<TracePoint>,
}

/// 一道客观题的干扰项分析。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DistractorReport {
    pub label: String,
    pub n_valid: usize,
    /// 空答（omit）人数——单列，不算进任何选项。
    pub omit_count: usize,
    pub options: Vec<OptionStat>,
    /// 按能力三分组的各选项选择率（trace line）。
    pub trace_lines: Vec<AbilityGroup>,
    /// 高分组选某干扰项 ≥ 15% → 题目可能有歧义。
    pub suspicious: bool,
    /// 有非功能性干扰项 → 建议改写为三选项题。
    pub suggest_three_option: bool,
    /// 结论提示（拼好的中文，直接进报告）。
    pub findings: Vec<String>,
}

/// 对一道客观题做干扰项分析。
///
/// `raw_options`：该生此题的作答（空串 = omit）；`answer`：标准答案；
/// `option_set`：选项集；`totals`：对齐的学生总分（能力分组用）。
pub fn analyze_item(
    label: &str,
    raw_options: &[Option<String>],
    answer: &str,
    option_set: &[String],
    totals: &[f32],
) -> DistractorReport {
    let n_valid = raw_options.iter().filter(|o| o.is_some()).count();
    let omit_count = raw_options.iter().filter(|o| o.is_none()).count();

    // ── 总体选择率 ──
    let mut options: Vec<OptionStat> = option_set
        .iter()
        .map(|o| {
            let count = raw_options.iter().filter(|r| r.as_deref() == Some(o.as_str())).count();
            OptionStat {
                option: o.clone(),
                count,
                rate: if n_valid > 0 { count as f32 / n_valid as f32 } else { 0.0 },
                is_answer: o == answer,
                non_functioning: false,
            }
        })
        .collect();
    for o in &mut options {
        o.non_functioning = !o.is_answer && o.rate < NONFUNCTIONING_RATE;
    }

    // ── 能力三分组 trace line（按总分降序切三段）──
    let mut order: Vec<usize> = (0..raw_options.len()).collect();
    order.sort_by(|&a, &b| totals[b].total_cmp(&totals[a]).then(a.cmp(&b)));
    let mut trace_lines: Vec<AbilityGroup> = Vec::with_capacity(ABILITY_GROUPS);
    for (g, label) in ["高分组", "中分组", "低分组"].iter().enumerate() {
        let start = order.len() * g / ABILITY_GROUPS;
        let end = order.len() * (g + 1) / ABILITY_GROUPS;
        let idx = &order[start..end.max(start + 1).min(order.len())];
        let n_g = idx.iter().filter(|&&i| raw_options[i].is_some()).count();
        let points = option_set
            .iter()
            .map(|o| {
                let count = idx
                    .iter()
                    .filter(|&&i| raw_options[i].as_deref() == Some(o.as_str()))
                    .count();
                TracePoint {
                    option: o.clone(),
                    rate: if n_g > 0 { count as f32 / n_g as f32 } else { 0.0 },
                }
            })
            .collect();
        trace_lines.push(AbilityGroup { label: (*label).into(), n: idx.len(), points });
    }

    // ── 结论 ──
    let mut findings: Vec<String> = Vec::new();
    let nonfunctional: Vec<&str> = options
        .iter()
        .filter(|o| o.non_functioning)
        .map(|o| o.option.as_str())
        .collect();
    if !nonfunctional.is_empty() {
        findings.push(format!(
            "非功能性干扰项：{}（选择率 < 5%，形同虚设）——改写或删除",
            nonfunctional.join("、")
        ));
    }
    // 无区分作用：某干扰项（有作答）在各能力组的选择率极差 < 5%
    for o in option_set {
        if o == answer {
            continue;
        }
        let rates: Vec<f32> = trace_lines
            .iter()
            .filter_map(|g| g.points.iter().find(|p| &p.option == o).map(|p| p.rate))
            .collect();
        if rates.len() == ABILITY_GROUPS {
            let spread = rates.iter().cloned().fold(f32::MIN, f32::max)
                - rates.iter().cloned().fold(f32::MAX, f32::min);
            if spread < 0.05 {
                findings.push(format!(
                    "干扰项 {o} 在各能力组选择率几乎恒定（极差 {spread:.2}），无区分作用"
                ));
            }
        }
    }
    // 好干扰项：选择率随能力上升而下降（高分组 < 低分组）
    for o in option_set {
        if o == answer {
            continue;
        }
        let top = trace_lines[0].points.iter().find(|p| &p.option == o).map(|p| p.rate);
        let bottom = trace_lines[2].points.iter().find(|p| &p.option == o).map(|p| p.rate);
        if let (Some(t), Some(b)) = (top, bottom) {
            if t + 0.05 < b {
                findings.push(format!("干扰项 {o} 选择率随能力上升而下降——健康的好干扰项"));
                break; // 一条足够，不刷屏
            }
        }
    }
    // 歧义嫌疑：高分组选某干扰项反常高
    let mut suspicious = false;
    for o in option_set {
        if o == answer {
            continue;
        }
        if let Some(p) = trace_lines[0].points.iter().find(|p| &p.option == o) {
            if p.rate >= SUSPICIOUS_TOP_RATE {
                findings.push(format!(
                    "高分组选 {o} 的比例反常高（{:.0}%）——题目可能有歧义（聪明学生看出了另一种解释）",
                    p.rate * 100.0
                ));
                suspicious = true;
            }
        }
    }
    let suggest_three_option = !nonfunctional.is_empty() && option_set.len() >= 4;
    if suggest_three_option {
        findings.push(
            "建议改为三选项：三选项题与四/五选项题的测量学性质相当，而写一个好的三选项题容易得多"
                .into(),
        );
    }

    DistractorReport {
        label: label.into(),
        n_valid,
        omit_count,
        options,
        trace_lines,
        suspicious,
        suggest_three_option,
        findings,
    }
}

/// 批量分析所有客观题。`answers`/`raws` 按客观题顺序对齐。
pub fn analyze_all(
    data: &ExamData,
    raws_by_item: &[Vec<Option<String>>],
) -> Vec<DistractorReport> {
    let totals: Vec<f32> = data
        .students
        .iter()
        .filter(|s| !s.absent)
        .map(|s| s.answers.iter().map(|a| a.score).sum())
        .collect();
    let mut out = Vec::new();
    let mut obj_idx = 0usize;
    for meta in &data.items {
        if let crate::import::ItemKind::Objective { answer, options, .. } = &meta.kind {
            out.push(analyze_item(
                &meta.label,
                &raws_by_item[obj_idx],
                answer,
                options,
                &totals,
            ));
            obj_idx += 1;
        }
    }
    out
}

/// trace line 的可用性检查：能力组之间的选择率与点二列同向（供报告交叉提示）。
pub fn trace_consistent_with_point_biserial(report: &DistractorReport, pb: Option<f32>) -> bool {
    match pb {
        None => true,
        Some(r) => {
            // 点二列高 → 正确答案选择率应该在组间上升；只做方向性提示
            let answer = report.options.iter().find(|o| o.is_answer).map(|o| o.option.clone());
            let pick = |g: &AbilityGroup| {
                g.points
                    .iter()
                    .find(|p| Some(&p.option) == answer.as_ref())
                    .map(|p| p.rate)
                    .unwrap_or(0.0)
            };
            if r >= 0.0 {
                pick(&report.trace_lines[0]) >= pick(&report.trace_lines[2]) - 0.05
            } else {
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report_for(raws: Vec<Option<String>>, answer: &str, totals: &[f32]) -> DistractorReport {
        let set = vec!["A".to_string(), "B".to_string(), "C".to_string(), "D".to_string()];
        analyze_item("T1", &raws, answer, &set, totals)
    }

    #[test]
    fn nonfunctioning_distractor_detected() {
        // A 是答案，D 无人选
        let raws: Vec<Option<String>> = ["A", "A", "A", "B", "B", "A", "C", "A", "B", "A"]
            .into_iter()
            .map(|s| Some(s.to_string()))
            .chain(std::iter::once(None))
            .collect();
        let totals = [10.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0];
        let r = report_for(raws, "A", &totals);
        assert_eq!(r.omit_count, 1);
        let d = r.options.iter().find(|o| o.option == "D").unwrap();
        assert!(d.non_functioning, "D 无人选 → 非功能性干扰项");
        assert!(r.suggest_three_option);
        assert!(r.findings.iter().any(|f| f.contains("非功能性干扰项")));
    }

    #[test]
    fn healthy_distractor_declines_with_ability() {
        // B：低分组选得多、高分组选得少 → 健康干扰项
        let mut raws: Vec<Option<String>> = Vec::new();
        for i in 0..12 {
            raws.push(Some(if i < 4 { "A" } else { "B" }.to_string()));
        }
        let totals: Vec<f32> = (0..12).map(|i| 12.0 - i as f32).collect();
        let r = report_for(raws, "A", &totals);
        let top_b = r.trace_lines[0].points.iter().find(|p| p.option == "B").unwrap().rate;
        let bottom_b = r.trace_lines[2].points.iter().find(|p| p.option == "B").unwrap().rate;
        assert!(bottom_b > top_b, "低分组选 B 应更多：top={top_b} bottom={bottom_b}");
        assert!(r.findings.iter().any(|f| f.contains("健康的好干扰项")));
    }

    #[test]
    fn suspicious_top_group_choice_flags_ambiguity() {
        // 高分组大量选 C（干扰项）→ 歧义嫌疑
        let mut raws: Vec<Option<String>> = Vec::new();
        for i in 0..9 {
            raws.push(Some(if i < 3 { "C" } else { "A" }.to_string()));
        }
        let totals: Vec<f32> = (0..9).map(|i| 9.0 - i as f32).collect();
        let r = report_for(raws, "A", &totals);
        assert!(r.suspicious, "高分组选干扰项 ≥15% 应标歧义嫌疑");
        assert!(r.findings.iter().any(|f| f.contains("歧义")));
    }

    #[test]
    fn omit_not_counted_in_option_denominator() {
        let raws: Vec<Option<String>> = vec![
            Some("A".into()),
            None,
            Some("A".into()),
            Some("B".into()),
        ];
        let totals = [4.0, 3.0, 2.0, 1.0];
        let r = report_for(raws, "A", &totals);
        assert_eq!(r.n_valid, 3);
        let a = r.options.iter().find(|o| o.option == "A").unwrap();
        assert!((a.rate - 2.0 / 3.0).abs() < 1e-6, "omit 不进分母：{}", a.rate);
    }

    #[test]
    fn trace_consistency_helper() {
        let raws: Vec<Option<String>> = (0..6)
            .map(|i| Some(if i < 3 { "A" } else { "B" }.to_string()))
            .collect();
        let totals: Vec<f32> = (0..6).map(|i| 6.0 - i as f32).collect();
        let r = report_for(raws, "A", &totals);
        assert!(trace_consistent_with_point_biserial(&r, Some(0.8)));
    }
}
