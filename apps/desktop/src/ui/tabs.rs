//! 多标签页系统 + 主页内容（类似浏览器的标签栏）。
//!
//! 大白话：把界面当成浏览器，顶部一排标签可以随时打开/关闭。
//! “主页”里点一下某个班级卡片，就会新开一个班级标签页，进去就是那张多维表格。

use crate::app::MyApp;
use crate::commands::DbCommand;
use crate::db::{Assignment, ExamType, Student, StudentSemesterStat, Submission};
use eframe::egui;
use std::collections::HashMap;

/// 一个标签页里到底装什么。
#[derive(Debug, Clone, PartialEq)]
pub enum TabContent {
    /// 主页：账户名 + 班级卡片列表
    Home,
    /// 某个班级的多维表格视图
    Class { class_id: i32 },
}

/// 一个班级标签自己的学期统计（供导出 PDF 用）。
///
/// 大白话：里面装着这个班每一名学生的“提交率 / 平均等级 / 进步幅度”等聚合结果，
/// 导出时只需要用当前标签里自己的这份，就不会用到别班的统计了。
#[derive(Debug, Clone, Default)]
pub struct SemesterStats {
    /// 这个班每一名学生的学期统计
    pub per_student: Vec<StudentSemesterStat>,
}

/// 一个班级标签页自己独占的数据。
///
/// 大白话：以前全班的数据都存在 App 里，同时开两个班就会互相覆盖。
/// 现在每个班级标签都“抱着一份自己的数据”，互不干扰。
#[derive(Debug, Clone)]
pub struct ClassTabData {
    pub class_id: i32,
    pub students: Vec<Student>,
    pub assignments: Vec<Assignment>,
    /// 数据库里已有的提交矩阵：key = (作业号, 学号)，value = 该格子的提交
    pub matrix: HashMap<(i32, i32), Submission>,
    /// 还没保存的修改：老师只改了这里的格子，点“保存”才写库
    pub dirty_matrix: HashMap<(i32, i32), Submission>,
    /// 这个班的学生学期统计（导出 PDF 用）：None = 还没从数据库拉到
    pub semester_stats: Option<SemesterStats>,
    /// 是否打开“订正追踪”侧边面板（每个班的开关各自独立）
    pub show_correction_panel: bool,
    /// “添加作业”弹窗：是否打开 / 日期 / 内容 / 作业类型
    pub show_add_assignment_dialog: bool,
    pub new_assignment_date: String,
    pub new_assignment_content: String,
    /// 新建作业的默认类型（默认常规；老师在下拉框里改）
    pub new_assignment_exam_type: ExamType,
    /// 横向滚动作业列时的网格状态（表头与正文共用这个值保持对齐）
    pub grid_scroll_x: f32,
    /// 编辑中的字段缓冲：key = (作业号, 学号)，value = 当前编辑值。
    /// 键盘流 Enter/Tab 提交进 `dirty_matrix`；Esc 丢弃（还原原值）。
    /// 成绩/提交状态/订正状态三个字段共用（两态模型下同一时刻只编辑一个字段）。
    pub edit_bufs: HashMap<(i32, i32, crate::ui::grid_view::CellField), String>,
    /// 正在查看预警详情的学生本地 id（None = 没打开弹窗）
    pub show_warning_detail: Option<i32>,
    /// 成绩表的键盘流/选区/撤销状态（纯 UI 态，不进库）。
    /// 挂在班级标签上：切标签自动重置焦点，且两个班互不干扰。
    pub grid_state: crate::ui::grid_view::GridViewState,
    /// 等第阈值（来自配置，默认 90/80/60）。成绩录入时按此推导等第，
    /// 老师手填的等第优先于推导值。
    pub grade_thresholds: crate::config::GradeThresholds,
}

/// 一个标签页：标题 + 内容 + 是否有未保存的修改 + 班级标签自己的数据。
#[derive(Debug, Clone)]
pub struct Tab {
    pub title: String,
    pub content: TabContent,
    pub dirty: bool,
    /// 只有 `Class` 类型的标签才有的独立数据；`Home` 标签这里永远是 None
    pub class_data: Option<ClassTabData>,
}

/// 在面板最顶部画一排标签。`show_tab_bar` 外部已经包了一层 TopBottomPanel。
pub fn show_tab_bar(ui: &mut egui::Ui, app: &mut MyApp) {
    ui.horizontal(|ui| {
        // 先把要用到的数据读成“快照”，避免后面一边改 app 一边借 app
        let titles: Vec<String> = app.tabs.iter().map(|t| t.title.clone()).collect();
        // 有没有未保存修改：看班级标签自己的 dirty_matrix 里是不是还有没保存的格子
        let dirts: Vec<bool> = app
            .tabs
            .iter()
            .map(|t| {
                t.class_data
                    .as_ref()
                    .map(|d| !d.dirty_matrix.is_empty())
                    .unwrap_or(false)
            })
            .collect();
        let count = app.tabs.len();
        let active = app.active_tab;

        // 记录点击结果，等这一排标签画完再统一生效（避免借用冲突）
        let mut clicked: Option<usize> = None;
        let mut to_close: Option<usize> = None;

        for i in 0..count {
            let is_active = i == active;
            // 选中/未选中的字体和底色（浅蓝 = 当前标签，浅灰 = 其他）
            let fg = if is_active {
                egui::Color32::from_rgb(20, 40, 80)
            } else {
                egui::Color32::from_rgb(90, 90, 95)
            };
            let bg = if is_active {
                egui::Color32::from_rgb(230, 240, 255)
            } else {
                egui::Color32::from_rgb(235, 235, 238)
            };

            // 标题带上“●”表示还没保存
            let mut label = titles[i].clone();
            if dirts[i] {
                label.push_str(" ●");
            }

            egui::Frame::none()
                .fill(bg)
                .rounding(egui::Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                        // 点标题 → 切换到这个标签
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(&label).color(fg))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            clicked = Some(i);
                        }
                        // 点“✕” → 关闭这个标签
                        if ui.small_button("✕").clicked() {
                            to_close = Some(i);
                        }
                    });
                });
            ui.add_space(4.0);
        }

        // 右边一个“+”按钮：新开一个主页标签
        if ui.button("+ 新建标签").clicked() {
            app.open_home();
        }

        // 画完后统一生效
        if let Some(i) = clicked {
            app.activate_tab(i);
        }
        if let Some(i) = to_close {
            app.close_tab(i);
        }
    });
}

/// 主页内容：账号名 + 班级卡片列表 + 新建班级。
pub fn show_home(ctx: &egui::Context, app: &mut MyApp) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.add_space(10.0);
        ui.label(egui::RichText::new("作业管理").size(24.0).strong());
        let teacher_name = app
            .current_user
            .as_ref()
            .map(|u| u.display_name.clone())
            .unwrap_or_default();
        ui.label(format!("老师：{teacher_name}"));
        ui.separator();
        ui.strong("我的班级");

        // 点班级卡片 → 打开/切换到对应的班级标签页
        let class_snapshot: Vec<(i32, String)> =
            app.classes.iter().map(|c| (c.id, c.name.clone())).collect();
        let mut opened_class: Option<i32> = None;

        if class_snapshot.is_empty() {
            ui.label("还没有班级，先在下面新建一个吧。");
        }
        for (cid, cname) in &class_snapshot {
            let card = egui::Frame::none()
                .fill(egui::Color32::from_rgb(240, 244, 255))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(200, 210, 235)))
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(&**cname).strong());
                });
            if card.response.interact(egui::Sense::click()).clicked() {
                opened_class = Some(*cid);
            }
            ui.add_space(6.0);
        }

        if let Some(cid) = opened_class {
            let cname = app
                .classes
                .iter()
                .find(|c| c.id == cid)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            app.ensure_class_tab(cid, cname);
        }

        ui.add_space(16.0);
        ui.strong("新建班级");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut app.home_new_class_name);
            if ui.button("+ 新建班级").clicked() {
                let name = app.home_new_class_name.trim().to_string();
                if name.is_empty() {
                    app.status_message = "请先输入班级名称".to_string();
                } else {
                    // 建班要带上当前老师 id，后续班级列表也只查这个老师自己的
                    let tid = app.current_teacher_id();
                    app.send_command(DbCommand::AddClass {
                        teacher_id: tid,
                        name: name.clone(),
                    });
                    app.send_command(DbCommand::GetClasses { teacher_id: tid });
                    app.home_new_class_name.clear();
                    app.status_message = format!("正在新建班级「{name}」...");
                }
            }
        });
    });
}