//! 左侧边栏：班级列表 + 作业列表 + 新建班级。
//!
//! 大白话：这里像一排“抽屉”。最上面是班级抽屉，点一个班级抽出它的学生和作业；
//! 中间是作业抽屉，点一个作业抽出该次作业的填写页；最底下放着“新建班级”按钮。

use crate::app::MyApp;
use crate::commands::DbCommand;
use eframe::egui;

/// 渲染整个左侧侧边栏。
pub fn show_sidebar(ctx: &egui::Context, app: &mut MyApp) {
    egui::SidePanel::left("sidebar")
        .resizable(true)
        .default_width(250.0)
        .show(ctx, |ui| {
            // ---------- 上半部分：班级列表 ----------
            ui.heading("班级");

            // 深色突出被选中的班级
            let classes_empty = app.classes.is_empty();
            if classes_empty {
                ui.label("还没有班级，请在下方新建");
            }
            // 先把“被点击的班级 id”记下来，循环结束再处理，
            // 避免一边借用班级列表一边又要改动整个 app。
            let mut clicked_class: Option<i32> = None;
            for class in &app.classes {
                let selected = Some(class.id) == app.selected_class_id;
                let label = if selected {
                    egui::RichText::new(&class.name)
                        .strong()
                        .color(egui::Color32::from_rgb(240, 180, 40))
                } else {
                    egui::RichText::new(&class.name)
                };
                if ui.selectable_label(selected, label).clicked() {
                    clicked_class = Some(class.id);
                }
            }
            if let Some(class_id) = clicked_class {
                app.selected_class_id = Some(class_id);
                app.selected_assignment_id = None;
                app.editing_submissions.clear();
                // 点了班级 → 让后台去加载这个班的学生和作业
                app.send_command(DbCommand::GetStudentsByClass { class_id });
                app.send_command(DbCommand::GetAssignmentsByClass { class_id });
                app.send_command(DbCommand::GetSemesterStats { class_id });
                let class_name = app
                    .classes
                    .iter()
                    .find(|c| c.id == class_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                app.status_message = format!("已切换到班级「{class_name}」");
            }

            ui.separator();

            // ---------- 下半部分：作业列表 ----------
            ui.heading(format!(
                "作业{}",
                if classes_empty { "" } else { "（最近创建在上面）" }
            ));

            let no_assignment = app.assignments.is_empty();
            if no_assignment {
                ui.label("该班级还没有作业");
            }

            // 先把“被点击的作业 id”记下来，循环结束再处理，
            // 避免一边借用作业列表一边又要改动整个 app。
            let mut clicked_assignment: Option<i32> = None;
            for a in &app.assignments {
                let selected = Some(a.id) == app.selected_assignment_id;
                let label = format!("{} · {} {}", a.date, a.subject, a.title);
                if ui.selectable_label(selected, label).clicked() {
                    clicked_assignment = Some(a.id);
                }
            }
            if let Some(id) = clicked_assignment {
                app.selected_assignment_id = Some(id);
                // 点了作业 → 让后台去加载这次作业每个学生的提交记录
                app.send_command(DbCommand::GetSubmissionsByAssignment { assignment_id: id });
                app.rebuild_editing();
                let title = app
                    .assignments
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| a.title.clone())
                    .unwrap_or_default();
                app.status_message = format!("已选中作业「{title}」");
            }

            ui.separator();

            // ---------- 底部：新建班级 ----------
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut app.new_class_name);
                if ui.button("+ 新建班级").clicked() {
                    let name = app.new_class_name.trim().to_string();
                    if name.is_empty() {
                        // 空名称时也要有反馈，不然看起来像“点按钮没反应”
                        app.status_message = "请先在上面的输入框里输入班级名称".to_string();
                    } else {
                        // 先建班、再顺手刷新班级列表（后台按顺序处理）
                        let name_for_msg = name.clone();
                        app.send_command(DbCommand::AddClass { name });
                        app.send_command(DbCommand::GetClasses);
                        app.new_class_name.clear();
                        app.status_message = format!("正在新建班级「{name_for_msg}」...");
                    }
                }
            });
        });
}