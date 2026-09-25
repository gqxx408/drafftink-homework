//! 订正追踪的工具函数。
//!
//! 大白话：这里只负责两件小事——① 算某次作业“逾期了多少天”，② 根据订正状态挑
//! 一个格子背景色。谁要画格子、谁要看列表，都直接调这两个函数就行。

use chrono::{Local, NaiveDate};

/// 计算某次作业“逾期了多少天”用于订正追踪。
///
/// 约定：[`Assignment.date`] 是 `YYYY-MM-DD`。老师给学生 3 天订正期，
/// 所以逾期天数 = (今天 - 作业日) - 3。没逾期 / 日期解析失败都返回 0。
/// 返回的永远是 > 0 才表示真的逾期了。
pub fn overdue_days(assignment_date: &str) -> i64 {
    let Ok(date) = NaiveDate::parse_from_str(assignment_date, "%Y-%m-%d") else {
        return 0;
    };
    let today = Local::now().date_naive();
    let overdue = (today - date).num_days() - 3;
    overdue.max(0)
}

/// 根据“订正状态 + 逾期天数”挑一个格子背景色。
///
/// - `待订正` 且逾期 > 3 天 → 浅红（重点提醒）
/// - `待订正` 且逾期 1~3 天 → 浅黄（刚过期，留意）
/// - `二次订正` → 深一点的红色（反复不过关）
/// - 其他情况（无需订正 / 已订正 / 没逾期）→ 无背景色（`None`）
pub fn correction_color(correction_status: &str, overdue: i64) -> Option<egui::Color32> {
    match correction_status {
        "待订正" if overdue > 3 => Some(egui::Color32::from_rgb(255, 200, 200)),
        "待订正" if (1..=3).contains(&overdue) => Some(egui::Color32::from_rgb(255, 255, 200)),
        "二次订正" => Some(egui::Color32::from_rgb(255, 150, 150)),
        _ => None,
    }
}