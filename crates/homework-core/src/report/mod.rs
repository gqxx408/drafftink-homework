//! 学期末总评报告的「数据准备 + 渲染」模块。
//!
//! 阶段 0 把原来散在 egui 端 `app.rs` 里的纯函数（`compute_dimensions` /
//! `make_comment` / `build_report`）抽到这里，使 PDF 数据准备与 UI 无关、
//! 可独立测试；真正的绘制（含雷达图）在 [`semester_pdf`]。

pub mod semester_pdf;

pub use semester_pdf::{
    AssignmentScoreRow, DimensionData, ExamScoreRow, SemesterReport, resolve_cjk_font_path,
};

use crate::db::models::StudentSemesterStat;
use semester_pdf::today_iso;

/// 六维仪表的默认权重（合计 100）。用于合成"综合得分"。
///
/// 为什么过程维度占这么高：教育部《义务教育质量评价指南》要求"强化过程评价"，
/// 而本项目的数据里**过程记录远比考试分可靠**——作业提交/订正是每次都有的事实，
/// 考试只有期中期末两次。把权重压向过程，也顺带抑制了"一次考差拖低整学期评价"的情况。
pub const DIMENSION_WEIGHTS: [f32; 6] = [22.0, 22.0, 24.0, 14.0, 12.0, 6.0];

/// 根据 SELECT 出的学生统计数据，按本期 6 个维度公式算出一组仪表数据。
///
/// 大白话：这里只依赖传入的“这个班级的统计”，不读 App 的全局状态，
/// 所以每个班级导出时都用它自己的数据。
pub fn compute_dimensions(
    stats: &[StudentSemesterStat],
    student_id: i32,
) -> Option<[DimensionData; 6]> {
    if stats.is_empty() {
        return None;
    }
    let my_index = stats.iter().position(|s| s.student_id == student_id)?;

    let names = dimension_names();
    let score_based = is_score_based();
    // 全班六维一次算完（原始值 / 班均 / 百分位），再取目标学生那一份。
    let (class_values, class_avgs, percents) = rank_dimensions(stats, &score_based);

    let mut dims = Vec::with_capacity(6);
    for i in 0..names.len() {
        dims.push(DimensionData {
            name: names[i].to_string(),
            student_score: class_values[my_index][i],
            class_avg: class_avgs[i],
            lead_rate: percents[my_index][i],
            // 本函数只负责六维原始值/班均/分维百分位；综合得分与综合百分位
            // 需要横向比较全班后才有意义，由 [`compute_class_percentiles`] 补齐。
            weighted_score: 0.0,
            overall_percentile: 0.0,
        });
    }

    dims.try_into().ok()
}

/// 六个维度的中文名（顺序即权重顺序）。
fn dimension_names() -> [&'static str; 6] {
    ["提交率", "订正完成率", "成绩水平", "进步幅度", "作业规范度", "缺交控制"]
}

/// 哪些维度由"百分制成绩"驱动：成绩水平(i=2)、进步幅度(i=3)。
/// 缺交/无成绩的同学在这两维上值是 0（没数据），若计入班均会把全班均分拉到个位数。
/// 因此这两维的班均只在"有成绩"的同学中求均值，其余维度按全体同学计。
fn is_score_based() -> [bool; 6] {
    [false, false, true, true, false, false]
}

/// 六个维度的打分函数（都是 0~100 的分数）。
fn dimension_metrics() -> [fn(&StudentSemesterStat) -> f32; 6] {
    [
        // 1. 提交率 = 已交次数 / 应交次数 × 100（应交扣掉免做，见 below）
        |s| {
            let due = (s.assignment_count - s.exempt).max(1);
            if s.assignment_count > 0 {
                (s.submitted as f32 / due as f32 * 100.0).min(100.0)
            } else {
                0.0
            }
        },
        // 2. 订正完成率：没有需订正记录则算 100，否则 已订正/需订正 × 100
        |s| {
            if s.need_correct == 0 {
                100.0
            } else {
                s.corrected as f32 / s.need_correct as f32 * 100.0
            }
        },
        // 3. 成绩水平 = 难度归一化后的百分制平均分（worker 已算好）
        |s| s.avg_score,
        // 4. 进步幅度 = 后半平均 - 前半平均 + 50（截断到 0~100）
        |s| (s.second_half_avg - s.first_half_avg + 50.0).clamp(0.0, 100.0),
        // 5. 作业规范度 = 100 - 补交×5 - 未交×10（最低 0）
        |s| (100.0 - s.makeup as f32 * 5.0 - s.absent as f32 * 10.0).max(0.0),
        // 6. 缺交控制 = 100 - 未交×10（最低 0，越少越好，反向维度）
        |s| (100.0 - s.absent as f32 * 10.0).max(0.0),
    ]
}

/// 一次算完全班六维的原始值 / 班均 / 百分位。
///
/// 抽出来是因为百分位必须**横向比较全班**，不能在 `compute_dimensions`
/// 的逐维度循环里各算一次（那样每维会重扫一遍 stats，班均与百分位口径也会漂移）。
fn rank_dimensions(
    stats: &[StudentSemesterStat],
    score_based: &[bool; 6],
) -> (Vec<[f32; 6]>, [f32; 6], Vec<[f32; 6]>) {
    let metrics = dimension_metrics();
    let n = stats.len();
    let mut class_values = vec![[0f32; 6]; n];
    let mut class_avgs = [0f32; 6];
    let mut percents = vec![[0f32; 6]; n];

    for i in 0..6 {
        let values: Vec<f32> = stats.iter().map(|s| metrics[i](s)).collect();

        // 成绩类维度（成绩水平 / 进步幅度）只在"有成绩"的同学中求班均与百分位：
        // 缺交生在这两维值是 0（无数据而非表现差），算进去会把班均拉到个位数，
        // 并让他们在"成绩水平"这一维永远拿 0 百分位。
        let peer_indexes: Vec<usize> = if score_based[i] {
            (0..n).filter(|&k| stats[k].has_grades).collect()
        } else {
            (0..n).collect()
        };
        let peers: Vec<f32> = peer_indexes.iter().map(|&k| values[k]).collect();

        class_avgs[i] = if peers.is_empty() {
            0.0
        } else {
            peers.iter().sum::<f32>() / peers.len() as f32
        };

        for (idx, value) in values.iter().enumerate() {
            class_values[idx][i] = *value;
            percents[idx][i] = percentile_above(&peers, *value);
        }
    }
    (class_values, class_avgs, percents)
}

/// 「超过了班内 xx% 的同学」：比自己**低**的同学占同侪的比例（0~100）。
///
/// 口径说明（与旧 `lead_rate` 的三处差异，都是为了让数字站得住）：
/// 1. **分母是同侪人数，不含自己**（`n − 1`）。这样全班第一拿100%、最后拿 0%，
///    读起来是"我超过了所有/没超过任何人"；旧式 `(n − rank) × 100 / n`
///    用 n 做分母，45 人里第一名只能得 97，像 bug。
/// 2. **全程 f32，不做整数截断**。旧实现 `(n - rank) * 100 / n` 是整数运算，
///    45×100/46 这类值会向下掉 1~2 个百分点，展示时又是四舍五入，误差叠加。
/// 3. **并列时同分不算"被超越"**：只数严格低于自己的，同分彼此不占位。
///    因此并列组内所有人得到同一个值，且该值对应并列组**末尾**位置（保守、不夸大），
///    与 Excel `PERCENTRANK.INC` 的取向一致。
///
/// 边界：`n ≤ 1`（无人可超越）返回 100.0——数值上"超过了 100%"并不通顺，
/// 文案层应改写成"高于全班平均"之类表述，这里只负责给数字。
pub fn percentile_above(peers: &[f32], mine: f32) -> f32 {
    let n = peers.len();
    if n <= 1 {
        return 100.0;
    }
    let lower = peers.iter().filter(|v| **v < mine).count();
    (lower as f32 * 100.0) / ((n - 1) as f32)
}

/// 六维加权综合得分（0 ~ 100）。
///
/// 只用"有成绩"的维度做归一化：缺交生在成绩水平/进步幅度上值是 0（无数据），
/// 若直接加权会把综合分整体压低，让"过程全勤但缺考"的学生看起来比"过程一般但考得好"的
/// 更差——而数据缺失本不该等同于表现差。所以这里按**该生实际有数据的维度权重之和**归一。
pub fn weighted_composite(values: &[f32; 6], has_grades: bool) -> f32 {
    let mut sum = 0.0;
    let mut weight_used = 0.0;
    for i in 0..6 {
        // i=2（成绩水平）、i=3（进步幅度）是成绩驱动维度；无成绩时跳过。
        let skip = !has_grades && (i == 2 || i == 3);
        if skip {
            continue;
        }
        sum += values[i].clamp(0.0, 100.0) * DIMENSION_WEIGHTS[i];
        weight_used += DIMENSION_WEIGHTS[i];
    }
    if weight_used <= 0.0 {
        0.0
    } else {
        (sum / weight_used).clamp(0.0, 100.0)
    }
}

/// 为一个班级的所有学生算出六维数据 **+ 六维综合得分在班内的百分位**。
///
/// 报告要展示"超过了班内 xx% 的同学"，必须有一把**统一的尺子**；
/// 若直接用六维各自的百分位，会出现"提交率超过 90%、成绩水平只超过 40%"
/// 这种互相矛盾的表述，家长无从判断。所以这里以加权综合分为唯一定尺。
pub fn compute_class_percentiles(
    stats: &[StudentSemesterStat],
) -> Vec<([DimensionData; 6], f32)> {
    if stats.is_empty() {
        return Vec::new();
    }
    let score_based = is_score_based();
    let (class_values, class_avgs, percents) = rank_dimensions(stats, &score_based);

    // 综合得分向量 → 在班内比百分位
    let composites: Vec<f32> = stats
        .iter()
        .enumerate()
        .map(|(idx, s)| weighted_composite(&class_values[idx], s.has_grades))
        .collect();
    // 综合分的同侪池：与成绩维度一致，只含有成绩的同学（否则缺交生恒为最低）
    let peers: Vec<f32> = stats
        .iter()
        .enumerate()
        .filter(|(_, s)| s.has_grades)
        .map(|(idx, _)| composites[idx])
        .collect();

    let names = dimension_names();
    stats
        .iter()
        .enumerate()
        .map(|(idx, _s)| {
            let dims: [DimensionData; 6] = std::array::from_fn(|i| DimensionData {
                name: names[i].to_string(),
                student_score: class_values[idx][i],
                class_avg: class_avgs[i],
                lead_rate: percents[idx][i],
                weighted_score: composites[idx],
                overall_percentile: percentile_above(&peers, composites[idx]),
            });
            (dims, composites[idx])
        })
        .collect()
}

/// 根据聚合数据拼出“总评”段落的一句话与平均等级。
///
/// `percentile` 是六维综合得分在班内的百分位（见 [`compute_class_percentiles`]），
/// 为 `None` 时（班内无可比同侪）自动省略“超过了 xx%”这句，避免写出无依据的对比。
pub fn make_comment(s: &StudentSemesterStat, percentile: Option<f32>) -> String {
    // 提交率分母排除"免做"：免做是老师主动安排的，不该算成学生没交。
    let due = (s.assignment_count - s.exempt).max(1);
    let sub_rate = if s.assignment_count > 0 {
        (s.submitted as f32 / due as f32 * 100.0).min(100.0)
    } else {
        0.0
    };
    let cor_rate = if s.need_correct == 0 {
        100.0
    } else {
        s.corrected as f32 / s.need_correct as f32 * 100.0
    };
    // 等级用于总评措辞（页面里仍以分数/百分位呈现，见 ExamScoreRow）
    let grade = if s.avg_score >= 85.0 {
        "A"
    } else if s.avg_score >= 70.0 {
        "B"
    } else if s.avg_score >= 60.0 {
        "C"
    } else {
        "D"
    };
    // 百分位措辞：满分/归零/中间档三档，避免"超过了 0% 的同学"这种反直觉表达。
    let rank_phrase = match percentile {
        None => String::new(),
        Some(p) if p >= 100.0 => "综合表现位于班级最前列".to_string(),
        Some(p) if p <= 0.0 => "综合表现需要继续努力".to_string(),
        Some(p) => format!("综合表现超过了班内 {:.0}% 的同学", p),
    };
    format!(
        "本学期共完成作业 {} 次，提交率 {:.0}%，平均等级 {}。订正完成率 {:.0}%{}。{}{}。",
        s.assignment_count,
        sub_rate,
        grade,
        cor_rate,
        if cor_rate >= 85.0 { "，做得很好" } else { "，还有提升空间" },
        rank_phrase,
        if s.avg_score >= 70.0 { "整体表现良好" } else { "整体表现需继续加油" },
    )
}

/// 把一张学生统计组装成一份可导出的 `SemesterReport`。
///
/// `class_name` 由调用方直接传入（原 egui 端从 `&[Class]` + `selected_class_id`
/// 推导，抽到核心层后改为调用方提供，单一职责）；`assignments` 是该生每次作业的
/// “成绩/等第/订正”明细（由调用方挑选），用于 PDF 的“作业明细”表；
/// `exams` 是期中/期末/模考分数行（用户要求期中期末以分数呈现、不转等级）。
pub fn build_report(
    stats: &StudentSemesterStat,
    dims: [DimensionData; 6],
    class_name: &str,
    semester: &str,
    exams: Vec<ExamScoreRow>,
    assignments: Vec<AssignmentScoreRow>,
) -> SemesterReport {
    // 自动生成一句由数据驱动的总评；百分位取六维综合得分那一把尺（dims[0] 已带）。
    let overall = make_comment(stats, Some(dims[0].overall_percentile));
    // 注意事项：根据数据自动挑告警项
    let mut warnings = Vec::new();
    let late = stats.absent + stats.makeup;
    if late > 0 {
        warnings.push(format!("有 {late} 次未交/补交记录，下次记得按时完成"));
    }
    if stats.need_correct > stats.corrected {
        warnings.push(format!(
            "还有 {} 次错题订正未完成，建议假期重点复习",
            stats.need_correct - stats.corrected
        ));
    }
    if stats.exempt > 3 {
        warnings.push("本学期免做次数偏多，注意保持作业节奏".to_string());
    }

    SemesterReport {
        student_name: stats.student_name.clone(),
        student_id: stats.student_number.clone(),
        class_name: class_name.to_string(),
        semester: semester.to_string(),
        date: today_iso(),
        overall_comment: overall,
        dimensions: dims,
        exams,
        assignments,
        warnings,
        // 教师寄语由调用方（facade::export_pdf）从教师录入的评语里按学生注入；
        // 这里留空串，报告侧见到空就整块省略「教师寄语」，不印空框。
        teacher_comment: String::new(),
        trend_data: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::StudentSemesterStat;

    fn stat(student_id: i32, avg: f32, has_grades: bool) -> StudentSemesterStat {
        StudentSemesterStat {
            student_id,
            student_name: format!("S{student_id}"),
            student_number: format!("{student_id:03}"),
            assignment_count: 10,
            submitted: 9,
            absent: 1,
            makeup: 0,
            exempt: 0,
            need_correct: 2,
            corrected: 1,
            avg_score: avg,
            first_half_avg: avg,
            second_half_avg: avg,
            has_grades,
        }
    }

    /// `compute_dimensions` 必须对每个学生在 0~100 给出 6 维，且自身值落在数组里。
    #[test]
    fn test_compute_dimensions_basic() {
        let stats = vec![stat(1, 88.0, true), stat(2, 60.0, true)];
        let dims = compute_dimensions(&stats, 1).expect("应有维度");
        assert_eq!(dims.len(), 6);
        // 成绩水平维（i=2）应等于该生 avg_score
        assert_eq!(dims[2].student_score, 88.0);
        // 缺交控制维（i=5）：100 - 1×10 = 90
        assert_eq!(dims[5].student_score, 90.0);
    }

    #[test]
    fn test_compute_dimensions_empty() {
        let empty: Vec<StudentSemesterStat> = vec![];
        assert!(compute_dimensions(&empty, 1).is_none());
    }

    /// `build_report` 必须以传入的 class_name 落库，并带等第列。
    #[test]
    fn test_build_report_class_name_and_assignments() {
        let s = stat(1, 90.0, true);
        let dims = core::array::from_fn(|_| DimensionData::default());
        let assignments = vec![AssignmentScoreRow {
            date: "2026-03-01".into(),
            title: "单元测".into(),
            score: Some("95".into()),
            grade_level: Some("优".into()),
            correction_status: "已订正".into(),
        }];
        let rep = build_report(
            &s,
            dims,
            "高三(1)班",
            "2025 秋季学期",
            Vec::new(),
            assignments.clone(),
        );
        assert_eq!(rep.class_name, "高三(1)班");
        assert_eq!(rep.assignments.len(), 1);
        assert_eq!(rep.assignments[0].grade_level.as_deref(), Some("优"));
        // 学期必须来自参数，不能再是硬编码字符串
        assert_eq!(rep.semester, "2025 秋季学期");
    }

    /// 百分位口径：全班第一名必须拿100%、最后一名拿 0%。
    ///
    /// 这是本轮修掉的核心 bug——旧算法 `(n − rank) × 100 / n` 用 n 做分母，
    /// 45 人班第一名只得 97，报告里写"超过了 97% 的同学"读起来像 bug。
    #[test]
    fn test_percentile_above_first_and_last() {
        let peers = [50.0, 60.0, 70.0, 80.0, 90.0];
        assert_eq!(
            percentile_above(&peers, 90.0),
            100.0,
            "最高分应超过其余所有同学"
        );
        assert_eq!(
            percentile_above(&peers, 50.0),
            0.0,
            "最低分不应超过任何同学"
        );
        assert_eq!(percentile_above(&peers, 70.0), 50.0, "中位数应恰好50%");
    }

    /// 并列时同分不算被超越，且并列组内所有人得到同一个值。
    #[test]
    fn test_percentile_above_ties_share_value() {
        let peers = [90.0, 90.0, 70.0, 60.0];
        // 两人并列第一：都只超过 70/60 两人 → 2/(4-1) = 66.7%
        let a = percentile_above(&peers, 90.0);
        let b = percentile_above(&peers, 90.0);
        assert_eq!(a, b, "并列者必须同值");
        assert!((a - 66.666_666).abs() < 0.01, "并列者应取并列组末尾位置");
    }

    /// 无人可超越的边界：单人或全班同分时不应panic。
    #[test]
    fn test_percentile_above_degenerate() {
        assert_eq!(percentile_above(&[], 80.0), 100.0);
        assert_eq!(percentile_above(&[80.0], 80.0), 100.0);
    }

    /// 综合得分：无成绩的学生不应被"成绩水平=0"拖到最低，
    /// 综合分应按实际有数据的维度权重归一。
    #[test]
    fn test_weighted_composite_skips_score_dims_without_grades() {
        // 过程全勤、成绩维度为 0（无数据）
        let values = [100.0, 100.0, 0.0, 0.0, 100.0, 100.0];
        let with_grades = weighted_composite(&values, true);
        let without_grades = weighted_composite(&values, false);
        assert!(
            without_grades > with_grades,
            "无成绩时若按 0 分计入，综合分会明显更低（{without_grades} vs {with_grades}）"
        );
        assert!((0.0..=100.0).contains(&without_grades));
    }

    /// 综合得分百分位：班级整体同分时不应出现荒诞的"超过了 0%"以外的分层。
    #[test]
    fn test_compute_class_percentiles_uniform_class() {
        // 全班四维完全相同 → 综合分全等→ 百分位应全为 0（`percentile_above` 的保守口径）
        let stats: Vec<StudentSemesterStat> = (1..=3).map(|i| stat(i, 80.0, true)).collect();
        let all = compute_class_percentiles(&stats);
        assert_eq!(all.len(), 3);
        for (dims, composite) in &all {
            assert!(*composite > 0.0);
            assert_eq!(
                dims[0].overall_percentile, 0.0,
                "全班同分时不报百分位，避免误读"
            );
        }
    }

    /// 权重合计必须是 100，否则综合分会被悄悄放大或缩小。
    #[test]
    fn test_dimension_weights_sum_to_100() {
        let sum: f32 = DIMENSION_WEIGHTS.iter().sum();
        assert!((sum - 100.0).abs() < 0.01, "六维权重合计应约等于 100，当前 {sum}");
    }

    /// 总评文案必须带"超过了班内 xx% 的同学"（用户明确要求）。
    #[test]
    fn test_make_comment_includes_percentile_phrase() {
        let s = stat(1, 88.0, true);
        let text = make_comment(&s, Some(72.0));
        assert!(
            text.contains("超过了班内 72% 的同学"),
            "总评应包含百分位表述，实际为：{text}"
        );
    }

    /// 百分位为 0 / 100 时不能写出"超过了 0% 的同学"这种反直觉句子。
    #[test]
    fn test_make_comment_extreme_percentiles() {
        let s = stat(1, 88.0, true);
        assert!(
            !make_comment(&s, Some(0.0)).contains("超过了班内 0%"),
            "最低分不该写成'超过了 0% 的同学'"
        );
        assert!(
            make_comment(&s, Some(100.0)).contains("班级最前列"),
            "最高分应改用'班级最前列'表述"
        );
        // 无可比同侪时整句省略
        assert!(
            !make_comment(&s, None).contains("超过了班内"),
            "无依据时不应出现对比表述"
        );
    }
}
