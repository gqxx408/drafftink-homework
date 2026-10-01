//! 学期末总评报告的「数据准备 + 渲染」模块。
//!
//! 阶段 0 把原来散在 egui 端 `app.rs` 里的纯函数（`compute_dimensions` /
//! `make_comment` / `build_report`）抽到这里，使 PDF 数据准备与 UI 无关、
//! 可独立测试；真正的绘制（含雷达图）在 [`semester_pdf`]。

pub mod semester_pdf;

pub use semester_pdf::{AssignmentScoreRow, DimensionData, SemesterReport, resolve_cjk_font_path};

use crate::db::models::StudentSemesterStat;
use semester_pdf::today_iso;

/// 根据 SELECT 出的学生统计数据，按本期 6 个维度公式算出一组仪表数据。
///
/// 大白话：这里只依赖传入的“这个班级的统计”，不读 App 的全局状态，
/// 所以每个班级标签导出时都用它自己的数据。
pub fn compute_dimensions(
    stats: &[StudentSemesterStat],
    student_id: i32,
) -> Option<[DimensionData; 6]> {
    if stats.is_empty() {
        return None;
    }
    let my_index = stats.iter().position(|s| s.student_id == student_id)?;

    // 6 个维度对应的打分函数（都是 0~100 的分数）
    let metrics: [fn(&StudentSemesterStat) -> f32; 6] = [
        // 1. 提交率 = 已交次数 / 总作业次数 × 100
        |s| if s.assignment_count > 0 { s.submitted as f32 / s.assignment_count as f32 * 100.0 } else { 0.0 },
        // 2. 订正完成率：没有需订正记录则算 100，否则 已订正/需订正 × 100
        |s| if s.need_correct == 0 { 100.0 } else { s.corrected as f32 / s.need_correct as f32 * 100.0 },
        // 3. 成绩水平 = 百分制平均分（worker 已算好）
        |s| s.avg_score,
        // 4. 进步幅度 = 后半平均 - 前半平均 + 50（截断到 0~100）
        |s| (s.second_half_avg - s.first_half_avg + 50.0).clamp(0.0, 100.0),
        // 5. 作业规范度 = 100 - 补交×5 - 未交×10（最低 0）
        |s| (100.0 - s.makeup as f32 * 5.0 - s.absent as f32 * 10.0).max(0.0),
        // 6. 缺交控制 = 100 - 未交×10（最低 0，越少越好，反向维度）
        |s| (100.0 - s.absent as f32 * 10.0).max(0.0),
    ];
    let names = ["提交率", "订正完成率", "成绩水平", "进步幅度", "作业规范度", "缺交控制"];
    // 哪些维度由"百分制成绩"驱动：成绩水平(i=2)、进步幅度(i=3)。
    // 缺交/无成绩的同学在这两维上值是 0（没数据），若计入班均会把全班均分拉到个位数。
    // 因此这两维的班均只在"有成绩"的同学中求均值，其余维度按全体同学计。
    let score_based = [false, false, true, true, false, false];

    let mut dims = Vec::with_capacity(6);
    for (i, (name, metric)) in names.iter().zip(metrics.iter()).enumerate() {
        // 全班级这一维的值（按统计数组顺序）
        let class_values: Vec<f32> = stats.iter().map(metric).collect();
        let my = class_values[my_index];
        // 班级平均：成绩类维度排除"无成绩"同学
        let avg = if score_based[i] {
            let vals: Vec<f32> = stats
                .iter()
                .zip(class_values.iter())
                .filter(|(s, _)| s.has_grades)
                .map(|(_, v)| *v)
                .collect();
            if vals.is_empty() {
                0.0
            } else {
                vals.iter().sum::<f32>() / vals.len() as f32
            }
        } else {
            class_values.iter().sum::<f32>() / class_values.len() as f32
        };
        // 领先率：排名（自己占 1 个位，前面是严格高于自己的同学），
        // 领先率 = (班级总人数 - 排名) × 100 / 班级总人数
        let n = class_values.len();
        let rank = class_values.iter().filter(|v| **v > my).count() + 1;
        let lead = ((n - rank) * 100 / n) as f32;

        dims.push(DimensionData {
            name: (*name).to_string(),
            student_score: my,
            class_avg: avg,
            lead_rate: lead,
        });
    }

    dims.try_into().ok()
}

/// 根据聚合数据拼出“总评”段落的一句话与平均等级。
pub fn make_comment(s: &StudentSemesterStat) -> String {
    let sub_rate = if s.assignment_count > 0 {
        s.submitted as f32 / s.assignment_count as f32 * 100.0
    } else {
        0.0
    };
    let cor_rate = if s.need_correct == 0 {
        100.0
    } else {
        s.corrected as f32 / s.need_correct as f32 * 100.0
    };
    let grade = if s.avg_score >= 85.0 {
        "A"
    } else if s.avg_score >= 70.0 {
        "B"
    } else if s.avg_score >= 60.0 {
        "C"
    } else {
        "D"
    };
    format!(
        "本学期共完成作业 {} 次，提交率 {:.0}%，平均等级 {}。订正完成率 {:.0}%{}。整体表现{}。",
        s.assignment_count,
        sub_rate,
        grade,
        cor_rate,
        if cor_rate >= 85.0 { "，做得很好" } else { "，还有提升空间" },
        if s.avg_score >= 70.0 { "良好" } else { "需继续加油" }
    )
}

/// 把一张学生统计组装成一份可导出的 `SemesterReport`。
///
/// `class_name` 由调用方直接传入（原 egui 端从 `&[Class]` + `selected_class_id`
/// 推导，抽到核心层后改为调用方提供，单一职责）；`assignments` 是该生每次作业的
/// “成绩/等第/订正”明细（由调用方挑选），用于 PDF 的“作业明细”表。
pub fn build_report(
    stats: &StudentSemesterStat,
    dims: [DimensionData; 6],
    class_name: &str,
    assignments: Vec<AssignmentScoreRow>,
) -> SemesterReport {
    // 自动生成一句由数据驱动的总评
    let overall = make_comment(stats);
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
        semester: "2026 春季学期".to_string(),
        date: today_iso(),
        overall_comment: overall,
        dimensions: dims,
        assignments,
        warnings,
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
        let rep = build_report(&s, dims, "高三(1)班", assignments.clone());
        assert_eq!(rep.class_name, "高三(1)班");
        assert_eq!(rep.assignments.len(), 1);
        assert_eq!(rep.assignments[0].grade_level.as_deref(), Some("优"));
    }
}
