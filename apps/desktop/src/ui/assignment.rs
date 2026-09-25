//! 中央作业登记表格：状态 / 成绩 / 错题录入。
//!
//! 大白话：像一张 Excel 表格，老师一行对应一个学生，直接在格子里点下拉框选状态、
//! 打字填成绩和错题号，最后点“保存所有修改”一次性写进数据库。

use crate::app::MyApp;
use crate::commands::DbCommand;
use crate::db::Submission;
use eframe::egui;

/// 把数据库里读到的提交记录，转成“可编辑”的版本（保证成绩/错题是可改的文本框）。
pub(crate) fn editable_from(sub: &Submission, assignment_id: i32) -> Submission {
    Submission {
        id: sub.id,
        // 当前作业就是正在编辑的那次作业
        assignment_id,
        student_id: sub.student_id,
        status: if sub.status.is_empty() {
            "未录".to_string()
        } else {
            sub.status.clone()
        },
        // 编辑用的成绩统一存成 Some 字符串（空字符串 = 还没填）
        score: Some(sub.score.clone().unwrap_or_default()),
        correction_status: sub.correction_status.clone(),
        wrong_questions: Some(sub.wrong_questions.clone().unwrap_or_default()),
        hub_synced: false,
    }
}

/// 一个“从未录过”的空白编辑行（状态默认“未录”，保存时会被跳过）。
pub(crate) fn default_editable(assignment_id: i32, student_id: i32) -> Submission {
    Submission {
        id: 0,
        assignment_id,
        student_id,
        status: "未录".to_string(),
        score: Some(String::new()),
        correction_status: "无需订正".to_string(),
        wrong_questions: Some(String::new()),
        hub_synced: false,
    }
}

/// 数一数错题号里有几个题号（按逗号分隔，忽略空白）。
fn wrong_count(text: &str) -> usize {
    text.split(',').filter(|s| !s.trim().is_empty()).count()
}

/// 把编辑里的空字符串还原成 None（没有成绩/错题就存空）。
fn to_optional(text: Option<String>) -> Option<String> {
    match text {
        Some(s) => {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        None => None,
    }
}

/// 渲染中央区的作业登记表格。在 `egui::CentralPanel` 内部调用。
pub fn show_assignment_table(ui: &mut egui::Ui, app: &mut MyApp) {
    // 没选中作业时，只给个提示
    let Some(assignment_id) = app.selected_assignment_id else {
        ui.label("请先在左侧选择一个班级和一次作业");
        return;
    };

    // 顶部：当前作业信息
    if let Some(a) = app.assignments.iter().find(|a| a.id == assignment_id) {
        ui.horizontal(|ui| {
            ui.heading(&a.title);
            ui.label(format!("（{} · 科目：{}）", a.date, a.subject));
        });
    }
    ui.separator();

    // 表格放在可滚动区域里，学生很多也不会把窗口撑爆
    egui::ScrollArea::vertical()
        .max_height(460.0)
        .show(ui, |ui| {
            egui::Grid::new("students_table")
                .striped(true)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    // 表头
                    for header in ["姓名", "学号", "作业状态", "成绩", "错题数", "错题题号"] {
                        ui.strong(header);
                    }
                    ui.end_row();

                    // 每一行对应一个学生
                    for student in &app.students {
                        // 从“正在编辑”的集合里取出这个学生的那一份；还没有就建一份空白的
                        let entry = app
                            .editing_submissions
                            .entry(student.id)
                            .or_insert_with(|| default_editable(assignment_id, student.id));

                        ui.label(&student.name);
                        ui.label(&student.student_number);

                        // --- 作业状态：下拉框 ---
                        egui::ComboBox::from_id_source(("status", student.id))
                            .selected_text(entry.status.clone())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut entry.status, "已交".to_string(), "已交");
                                ui.selectable_value(&mut entry.status, "未交".to_string(), "未交");
                                ui.selectable_value(&mut entry.status, "补交".to_string(), "补交");
                                ui.selectable_value(&mut entry.status, "免做".to_string(), "免做");
                            });

                        // --- 成绩：文本框（内容会一直保存着，跟着这个学生走）---
                        let score = entry.score.get_or_insert_with(String::new);
                        ui.text_edit_singleline(score);

                        // --- 错题处理：先保证有可输入的缓冲，再顺便算个数 ---
                        let wq = entry.wrong_questions.get_or_insert_with(String::new);
                        let count = wrong_count(wq);
                        ui.label(if count > 0 {
                            count.to_string()
                        } else {
                            "-".to_string()
                        });
                        ui.text_edit_singleline(wq);

                        ui.end_row();
                    }
                });
        });

    ui.separator();

    // 底部：一次性保存所有修改
    if ui.button("保存所有修改").clicked() {
        let mut saved = 0usize;
        let mut failed = 0usize;
        let tx = app.db_tx.clone();
        for (student_id, sub) in app.editing_submissions.iter() {
            // 状态还是“未录”的 = 老师没动过，跳过它，不写空记录
            if sub.status == "未录" {
                continue;
            }
            // 用 try_send：非阻塞，避免在 tokio 运行时里因 blocking_send 而 panic
            let ok = tx.try_send(DbCommand::SaveSubmission {
                assignment_id,
                student_id: *student_id,
                status: sub.status.clone(),
                score: to_optional(sub.score.clone()),
                correction_status: sub.correction_status.clone(),
                wrong_questions: to_optional(sub.wrong_questions.clone()),
            });
            if ok.is_ok() {
                saved += 1;
            } else {
                failed += 1;
            }
        }
        app.status_message = if failed > 0 {
            format!("部分保存失败：成功 {saved} 条，{failed} 条排队失败")
        } else {
            format!("已发送 {saved} 条保存请求，后台正在写入")
        };
    }
}