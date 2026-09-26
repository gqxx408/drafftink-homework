//! 班级多维表格（类似 Airtable 的多维表）。
//!
//! 大白话：左边固定一列是学生（姓名+学号），一列是作业。一行 = 一个学生，
//! 一行里的每一格 = 这个学生 × 那次作业的“提交状态”。横着可以一直往右滚动。
//! 老师在格子里点下拉框选状态，改会先记进该标签自己的 `dirty_matrix`（未保存区），
//! 点“保存所有修改”才一次性写进数据库，并且互不影响别的标签。

use crate::commands::{DbCommand, HubCommand, HubSyncItem};
use crate::db::{Assignment, LocalWarning, ExamType, Submission};
use crate::ui::correction::{correction_color, overdue_days};
use crate::ui::tabs::ClassTabData;
use chrono::Local;
use eframe::egui;
use std::collections::HashMap;
use tokio::sync::mpsc;

/// 一行 = 一个学生（标准成绩表：姓名在左、作业在右）。
/// 渲染前用 `build_student_rows` 从班级标签数据整理出来，就为了“每行一个学生”的纵向结构。
struct StudentRow {
    student_id: i32,
    name: String,
    student_no: String,
    /// 按作业 id 索引到这一格的内容（key = assignment_id）。
    grades: HashMap<i32, GradeCell>,
}

/// 一格 = 某学生 × 某次作业的画板内容。只读展示，编辑仍写回 `class_data.dirty_matrix`。
#[derive(Clone)]
struct GradeCell {
    status: String,          // 已交 / 未交 / 补交 / 免做 / 未录
    score: Option<String>,   // 成绩原样字符串（数字或等级）
    correction_status: String,
}

/// 把班级标签里的学生、作业、提交矩阵整理成“一行一个学生”的渲染数据。
fn build_student_rows(cd: &ClassTabData) -> Vec<StudentRow> {
    cd.students
        .iter()
        .map(|st| {
            let mut grades = HashMap::new();
            for a in &cd.assignments {
                let key = (a.id, st.id);
                // 未保存区优先，其次数据库已有，都没有就按空白格
                let sub = cd.dirty_matrix.get(&key).or_else(|| cd.matrix.get(&key));
                let (status, score, corr) = match sub {
                    Some(s) => (s.status.clone(), s.score.clone(), s.correction_status.clone()),
                    None => ("未录".to_string(), None, "无需订正".to_string()),
                };
                grades.insert(
                    a.id,
                    GradeCell {
                        status,
                        score,
                        correction_status: corr,
                    },
                );
            }
            StudentRow {
                student_id: st.id,
                name: st.name.clone(),
                student_no: st.student_number.clone(),
                grades,
            }
        })
        .collect()
}


// ===================== 键盘流录入：状态 / 选区 / 撤销 =====================

/// 成绩表的键盘流/选区/撤销状态（挂在 `ClassTabData` 上，纯 UI 态，不进库）。
///
/// 为什么挂在班级标签而不是 App 全局：切标签时焦点/选区自然隔离，
/// 两个班的撤销栈也互不干扰；重新打开标签时 `Default` 自动重置。
#[derive(Debug, Clone, Default)]
pub struct GridViewState {
    /// 当前键盘聚焦单元格：(student_id, assignment_id, field)。
    pub focus: Option<(i32, i32, CellField)>,
    /// 选区锚点（矩形起点的行列索引；Shift+点击/方向键从这里扩展）。
    pub sel_anchor: Option<(usize, usize)>,
    /// 选区矩形：((min_row, min_col), (max_row, max_col))。
    pub selection: Option<SelectionRect>,
    /// 撤销栈（最近改动的批次在栈顶）。
    pub undo_stack: Vec<UndoBatch>,
    /// 重做栈（撤销后压入；产生新操作时清空）。
    pub redo_stack: Vec<UndoBatch>,
    /// 下一帧要请求键盘焦点的控件（成绩框）：避免同帧 request_focus 冲突。
    pub pending_focus: Option<(i32, i32, CellField)>,
}

/// 单元格内的字段：键盘流 Tab 在这三者间循环（状态 → 成绩 → 订正）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellField {
    /// 提交状态（已交/未交/补交/免做）
    Status,
    /// 成绩（A/B/C 或数字）
    Score,
    /// 订正状态（无需/待订正/已订正/二次订正）
    Correction,
}

impl CellField {
    fn label(self) -> &'static str {
        match self {
            CellField::Status => "提交状态",
            CellField::Score => "成绩",
            CellField::Correction => "订正状态",
        }
    }
}

/// 一批可撤销的改动。
///
/// `before`/`after` 是受影响格子**改动前后**的快照：
/// key = (assignment_id, student_id)（与 `dirty_matrix` 的键序一致）；
/// value = `None` 表示当时该格不在 dirty_matrix 里——撤销时应**删除** dirty 条目
/// （等于把格子还原成 matrix 原值，而不是往 dirty 里塞一份旧值）。
#[derive(Debug, Clone)]
pub struct UndoBatch {
    pub label: String,
    pub before: Vec<((i32, i32), Option<Submission>)>,
    pub after: Vec<((i32, i32), Option<Submission>)>,
}

/// 作业列按日期排序（与表格渲染顺序保持一致，键盘移动才不会错位）。
fn sorted_assignments(cd: &ClassTabData) -> Vec<Assignment> {
    let mut a = cd.assignments.clone();
    a.sort_by(|x, y| x.date.cmp(&y.date));
    a
}

/// 对一批 key 取"改前/改后"快照：dirty 优先，没有则 None（= 当前生效值就是 matrix）。
fn snapshot_keys(cd: &ClassTabData, keys: &[(i32, i32)]) -> Vec<((i32, i32), Option<Submission>)> {
    keys.iter()
        .map(|k| (*k, cd.dirty_matrix.get(k).cloned()))
        .collect()
}

/// 取当前生效的 Submission（dirty 优先，否则 matrix）。
fn cell_of(cd: &ClassTabData, key: (i32, i32)) -> Option<&Submission> {
    cd.dirty_matrix.get(&key).or_else(|| cd.matrix.get(&key))
}

/// 对一批格子做一次可撤销的批量编辑。
///
/// - 先快照改前值，再对每个格子取/建 dirty 条目并调用 `f`；
/// - 改后与改前**完全相同则不入栈**（幂等：批量把"已交"改成"已交"不该占撤销栈）；
/// - 产生新操作时清空 redo 栈（标准撤销语义）。
///
/// 返回实际发生变化的格子数。
fn batch_edit<F>(cd: &mut ClassTabData, keys: &[(i32, i32)], label: &str, mut f: F) -> usize
where
    F: FnMut(&mut Submission, usize),
{
    if keys.is_empty() {
        return 0;
    }
    let before = snapshot_keys(cd, keys);
    // 每格的基线：matrix 有就用 matrix 的，否则新建空白格（与点下拉框的语义一致）。
    let bases: Vec<Submission> = keys
        .iter()
        .map(|k| cd.matrix.get(k).cloned().unwrap_or_else(|| new_cell(k.0, k.1)))
        .collect();
    for (idx, k) in keys.iter().enumerate() {
        let e = cd.dirty_matrix.entry(*k).or_insert_with(|| bases[idx].clone());
        f(e, idx);
    }
    let after = snapshot_keys(cd, keys);
    if before == after {
        return 0;
    }
    cd.grid_state.undo_stack.push(UndoBatch {
        label: label.to_string(),
        before,
        after,
    });
    cd.grid_state.redo_stack.clear();
    keys.len()
}

/// 单格可撤销提交（点下拉框/成绩框的现有路径改走这里，让单格编辑也能 Ctrl+Z）。
fn commit_cell<F>(cd: &mut ClassTabData, key: (i32, i32), label: &str, f: F) -> bool
where
    F: FnOnce(&mut Submission),
{
    let mut f = Some(f);
    batch_edit(cd, &[key], label, |s, _| {
        if let Some(g) = f.take() {
            g(s);
        }
    }) > 0
}

/// 撤销一步：把栈顶批次的 `before` 写回（Some → 覆盖 dirty；None → 删除 dirty 条目）。
fn undo_once(cd: &mut ClassTabData, status_message: &mut String) {
    let Some(batch) = cd.grid_state.undo_stack.pop() else {
        *status_message = "没有可撤销的操作".to_string();
        return;
    };
    for (k, snap) in &batch.before {
        match snap {
            Some(s) => {
                cd.dirty_matrix.insert(*k, s.clone());
            }
            None => {
                cd.dirty_matrix.remove(k);
            }
        }
    }
    let label = batch.label.clone();
    cd.grid_state.redo_stack.push(batch);
    *status_message = format!("已撤销：{label}");
}

/// 重做一步：把 `after` 写回。
fn redo_once(cd: &mut ClassTabData, status_message: &mut String) {
    let Some(batch) = cd.grid_state.redo_stack.pop() else {
        *status_message = "没有可重做的操作".to_string();
        return;
    };
    for (k, snap) in &batch.after {
        match snap {
            Some(s) => {
                cd.dirty_matrix.insert(*k, s.clone());
            }
            None => {
                cd.dirty_matrix.remove(k);
            }
        }
    }
    let label = batch.label.clone();
    cd.grid_state.undo_stack.push(batch);
    *status_message = format!("已重做：{label}");
}

/// 值循环：当前值在列表里就取下一个，不在（"未录"）就取第一个。
fn cycle_value(cur: &str, list: &[&str]) -> String {
    match list.iter().position(|v| *v == cur) {
        Some(p) => list[(p + 1) % list.len()].to_string(),
        None => list[0].to_string(),
    }
}

const STATUS_CYCLE: [&str; 4] = ["未交", "已交", "补交", "免做"];
const STATUS_DIGITS: [&str; 4] = ["已交", "未交", "补交", "免做"];
const CORR_CYCLE: [&str; 4] = ["无需订正", "待订正", "已订正", "二次订正"];

/// 选区矩形：((min_row, min_col), (max_row, max_col)) 的类型别名。
pub type SelectionRect = ((usize, usize), (usize, usize));

/// 选区矩形是否覆盖 (r, c)。
fn in_selection(sel: &Option<SelectionRect>, r: usize, c: usize) -> bool {
    match sel {
        Some(((r0, c0), (r1, c1))) => r >= *r0 && r <= *r1 && c >= *c0 && c <= *c1,
        None => false,
    }
}

/// 键盘流录入：在渲染表格前统一处理按键。
///
/// **不吞键的前提**（任务书 §10）：下拉展开（popup 打开）或任何控件（成绩框）持有
/// 键盘焦点时，按键全部交给它们；这里只处理"网格空闲"状态的按键。
/// 本机成绩框的 Enter/↑/↓ 在 `cell()` 里就地处理（它自己有焦点）。
fn handle_grid_keys(ctx: &egui::Context, cd: &mut ClassTabData, status_message: &mut String) {
    let popup_open = ctx.memory(|m| m.any_popup_open());
    let widget_focused = ctx.memory(|m| m.focused()).is_some();
    if popup_open || widget_focused {
        return;
    }
    let sids: Vec<i32> = cd.students.iter().map(|s| s.id).collect();
    let aids: Vec<i32> = sorted_assignments(cd).iter().map(|a| a.id).collect();
    let (nr, nc) = (sids.len(), aids.len());
    if nr == 0 || nc == 0 {
        return;
    }

    ctx.input(|i| {
        let mods = i.modifiers;

        // ---- 撤销 / 重做（无需焦点也可用）----
        if mods.ctrl && i.key_pressed(egui::Key::Z) {
            if mods.shift {
                redo_once(cd, status_message);
            } else {
                undo_once(cd, status_message);
            }
            return;
        }
        if mods.ctrl && i.key_pressed(egui::Key::Y) {
            redo_once(cd, status_message);
            return;
        }

        // 注意：这里不长期持有 &mut grid_state——下面多处要调 batch_edit(cd,..)，
        // NLL 下 &mut gs 活到它的最后一次使用，会把整个函数区间都占住（E0499）。
        // 所以一律直接写 cd.grid_state.xxx，借用随语句即用即还。

        // ---- Esc：清焦点与选区 ----
        if i.key_pressed(egui::Key::Escape) {
            if cd.grid_state.focus.is_some() || cd.grid_state.selection.is_some() {
                cd.grid_state.focus = None;
                cd.grid_state.selection = None;
                cd.grid_state.sel_anchor = None;
                cd.grid_state.pending_focus = None;
            }
            return;
        }

        // ---- Ctrl+A：全表选中 ----
        if mods.ctrl && i.key_pressed(egui::Key::A) {
            cd.grid_state.sel_anchor = Some((0, 0));
            cd.grid_state.selection = Some(((0, 0), (nr - 1, nc - 1)));
            *status_message = format!("已选 {nr}×{nc} 个单元格");
            return;
        }

        let Some((sid, aid, field)) = cd.grid_state.focus else {
            return;
        };
        let Some(ri) = sids.iter().position(|&x| x == sid) else {
            return;
        };
        let Some(ci) = aids.iter().position(|&x| x == aid) else {
            return;
        };
        let key = (aid, sid);

        // ---- 数字 1-4 直接设值 / Space 循环（状态与订正两个字段生效）----
        if !mods.any() {
            let digit = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
            ]
            .iter()
            .position(|k| i.key_pressed(*k))
            .map(|p| p + 1);
            if let Some(n) = digit {
                match field {
                    CellField::Status => {
                        let v = STATUS_DIGITS[n - 1].to_string();
                        let n_cells = batch_edit(cd, &[key], "键盘标记状态", |s, _| {
                            s.status = v.clone();
                        });
                        *status_message = format!("已标记 {n_cells} 个单元格（未保存）");
                        return;
                    }
                    CellField::Correction => {
                        let v = CORR_CYCLE[n - 1].to_string();
                        let n_cells = batch_edit(cd, &[key], "键盘标记订正", |s, _| {
                            s.correction_status = v.clone();
                        });
                        *status_message = format!("已标记 {n_cells} 个单元格（未保存）");
                        return;
                    }
                    CellField::Score => {}
                }
            }
            if i.key_pressed(egui::Key::Space) {
                match field {
                    CellField::Status => {
                        let cur = cell_of(cd, key).map(|s| s.status.clone()).unwrap_or_default();
                        let v = cycle_value(&cur, &STATUS_CYCLE);
                        let label = v.clone();
                        let n_cells = batch_edit(cd, &[key], "键盘循环状态", |s, _| {
                            s.status = label.clone();
                        });
                        *status_message = format!("已标记 {n_cells} 个单元格（未保存）");
                        return;
                    }
                    CellField::Correction => {
                        let cur = cell_of(cd, key)
                            .map(|s| s.correction_status.clone())
                            .unwrap_or_default();
                        let v = cycle_value(&cur, &CORR_CYCLE);
                        let label = v.clone();
                        let n_cells = batch_edit(cd, &[key], "键盘循环订正", |s, _| {
                            s.correction_status = label.clone();
                        });
                        *status_message = format!("已标记 {n_cells} 个单元格（未保存）");
                        return;
                    }
                    CellField::Score => {}
                }
            }
        }

        // ---- 方向键：移动焦点；Shift+方向键：扩展选区 ----
        let moved = if i.key_pressed(egui::Key::ArrowUp) {
            ri.checked_sub(1).map(|r| (r, ci))
        } else if i.key_pressed(egui::Key::ArrowDown) {
            (ri + 1 < nr).then_some((ri + 1, ci))
        } else if i.key_pressed(egui::Key::ArrowLeft) {
            ci.checked_sub(1).map(|c| (ri, c))
        } else if i.key_pressed(egui::Key::ArrowRight) {
            (ci + 1 < nc).then_some((ri, ci + 1))
        } else {
            None
        };
        if let Some((r2, c2)) = moved {
            if mods.shift {
                let a = cd.grid_state.sel_anchor.unwrap_or((ri, ci));
                cd.grid_state.selection = Some((
                    (a.0.min(r2), a.1.min(c2)),
                    (a.0.max(r2), a.1.max(c2)),
                ));
            } else {
                cd.grid_state.focus = Some((sids[r2], aids[c2], field));
                cd.grid_state.sel_anchor = Some((r2, c2));
                cd.grid_state.selection = None;
                if field == CellField::Score {
                    cd.grid_state.pending_focus = cd.grid_state.focus;
                }
            }
            return;
        }

        // ---- Tab / Shift+Tab：字段循环（状态 → 成绩 → 订正 → 右一格状态）----
        if i.key_pressed(egui::Key::Tab) {
            let (nf, dc) = if mods.shift {
                match field {
                    CellField::Status => (CellField::Correction, -1isize),
                    CellField::Score => (CellField::Status, 0),
                    CellField::Correction => (CellField::Score, 0),
                }
            } else {
                match field {
                    CellField::Status => (CellField::Score, 0),
                    CellField::Score => (CellField::Correction, 0),
                    CellField::Correction => (CellField::Status, 1),
                }
            };
            let c2 = (ci as isize + dc).clamp(0, nc as isize - 1) as usize;
            if dc != 0 && c2 == ci {
                return; // 到头停住
            }
            cd.grid_state.focus = Some((sid, aids[c2], nf));
            if nf == CellField::Score {
                cd.grid_state.pending_focus = cd.grid_state.focus;
            }
            return;
        }

        // ---- Enter：提交当前值并移到下一行同列的第一个字段 ----
        // （闭包最后一个分支，后面没有别的按键要处理，不必显式 return。）
        if i.key_pressed(egui::Key::Enter) && ri + 1 < nr {
            cd.grid_state.focus = Some((sids[ri + 1], aid, CellField::Status));
            cd.grid_state.sel_anchor = Some((ri + 1, ci));
            cd.grid_state.selection = None;
        }
    });
}

/// 状态栏提示：聚焦了哪一格 / 选了多少格。
fn focus_hint(cd: &ClassTabData) -> String {
    let gs = &cd.grid_state;
    if let Some((sid, aid, field)) = gs.focus {
        let name = cd
            .students
            .iter()
            .find(|s| s.id == sid)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| format!("学生{sid}"));
        let date = cd
            .assignments
            .iter()
            .find(|a| a.id == aid)
            .map(|a| a.date.clone())
            .unwrap_or_default();
        return format!("聚焦：{name} / {date} / {}", field.label());
    }
    if let Some(((r0, c0), (r1, c1))) = gs.selection {
        return format!(
            "已选 {}×{} 个单元格",
            r1 - r0 + 1,
            c1 - c0 + 1
        );
    }
    String::new()
}

/// 班级视图的整体渲染：左侧固定列 + 右侧滚动表格。
/// 只依赖某个班级标签自己的数据（`class_data`），不碰全局，所以标签之间互不干扰。
pub fn show_class_view(
    ctx: &egui::Context,
    class_data: &mut ClassTabData,
    db_tx: &mpsc::Sender<DbCommand>,
    hub_tx: &mpsc::Sender<HubCommand>,
    warnings: &HashMap<i32, Vec<LocalWarning>>,
    sync_healthy: bool,
    status_message: &mut String,
) {
    // 左侧学生列不再单独用 ScrollArea，已并入下方中央表格的整体滚动里（见 grid_table）。
    // -- 订正追踪侧边面板：开关在工具栏 --------------
    // 面板要在中央表格之前声明，egui 才会并排（右栏 / 中间表格）
    if class_data.show_correction_panel {
        correction_panel(ctx, class_data, status_message);
    }

    // ---------- 键盘流录入：统一在渲染前处理按键（见 handle_grid_keys） ----------
    handle_grid_keys(ctx, class_data, status_message);

    // ---------- 右侧：工具栏 + 横向滚动作业列 ----------
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.strong(format!("{} 名学生", class_data.students.len()));
            ui.label(format!("· {} 次作业", class_data.assignments.len()));
            ui.separator();
            if ui.button("➕ 添加作业").clicked() {
                class_data.show_add_assignment_dialog = true;
            }
            ui.separator();
            import_button(ui, class_data, db_tx, status_message);
            ui.separator();
            paste_scores_button(ui, class_data, status_message);
            ui.separator();
            save_all_button(ui, class_data, db_tx, hub_tx, status_message);
            ui.separator();
            ui.toggle_value(&mut class_data.show_correction_panel, "📋 订正追踪");
            ui.separator();
            // 手动刷新预警：让后台重拉这个班的中枢预警并重上色
            if ui.button("🔄 刷新预警").clicked() {
                if let Err(e) = hub_tx.try_send(HubCommand::RefreshWarnings {
                    class_id: class_data.class_id,
                }) {
                    *status_message = format!("刷新命令排队失败（后台可能繁忙）：{e}");
                } else {
                    *status_message = "正在刷新预警...".to_string();
                }
            }
        });
        ui.separator();

        // ---- 状态栏提示：聚焦了哪一格 / 选了多少格（纯 UI 态）----
        let hint = focus_hint(class_data);
        if !hint.is_empty() {
            ui.label(egui::RichText::new(hint).small().weak());
        }

        let mut assignments = class_data.assignments.clone();
        // 按日期排一下顺序，作业列从左到右就是按时间走的
        assignments.sort_by(|a, b| a.date.cmp(&b.date));
        // 把学生 + 作业 + 提交矩阵整理成“一行一个学生”的纵向成绩表数据
        let rows = build_student_rows(class_data);

        if assignments.is_empty() {
            // 空作业：整块居中给一句占位提示，避免右侧一大片空白
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    ui.label(egui::RichText::new("📭 暂无作业").size(22.0).strong());
                    ui.add_space(8.0);
                    ui.weak("请先导入作业，或在上方工具栏添加作业");
                });
            });
        } else {
            // 有作业才画表格：整体垂直滚动 + 右侧内部水平滚动 + 左侧固定列
            grid_table(ui, class_data, &rows, &assignments, warnings, sync_healthy);
        }
    });

    // 添加作业弹窗放在面板渲染之外，Window 悬浮在最上层
    if class_data.show_add_assignment_dialog {
        add_assignment_dialog(ctx, class_data, db_tx, status_message);
    }

    // 预警详情弹窗：点击学生名旁的圆点弹出（key 是本班学生的本地 id）
    if let Some(sn) = class_data.show_warning_detail {
        let student_name = class_data
            .students
            .iter()
            .find(|s| s.id == sn)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let class_id = class_data.class_id;
        warning_detail_window(
            ctx,
            sn,
            &student_name,
            warnings,
            class_id,
            hub_tx,
            status_message,
            &mut class_data.show_warning_detail,
        );
    }
}

/// “添加作业”弹窗：输入日期 + 内容，确定后把一条 `AddAssignment` 交给后台。
/// 后台成功后会回传 `AssignmentAdded`，届时新作业自动追加为一列。
fn add_assignment_dialog(
    ctx: &egui::Context,
    class_data: &mut ClassTabData,
    db_tx: &mpsc::Sender<DbCommand>,
    status_message: &mut String,
) {
    // 日期留空时默认填今天，方便老师直接回车
    if class_data.new_assignment_date.is_empty() {
        class_data.new_assignment_date = Local::now().format("%Y-%m-%d").to_string();
    }

    let mut submit = false;
    egui::Window::new("添加新作业")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("日期：");
                ui.text_edit_singleline(&mut class_data.new_assignment_date);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("内容：");
                ui.text_edit_singleline(&mut class_data.new_assignment_content);
            });
            ui.add_space(6.0);
            // 作业类型：同步成绩到中枢时按难度归一化，所以新增时要选一次（默认常规）。
            // 选项由 ExamType::ALL 驱动：往 ALL 里加一个变体，这里就自动多一个选项。
            ui.horizontal(|ui| {
                ui.label("类型：");
                egui::ComboBox::from_id_source("new_assignment_exam_type")
                    .selected_text(class_data.new_assignment_exam_type.menu_label())
                    .show_ui(ui, |ui| {
                        for et in crate::db::ExamType::ALL {
                            ui.selectable_value(
                                &mut class_data.new_assignment_exam_type,
                                et,
                                et.menu_label(),
                            );
                        }
                    });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("取消").clicked() {
                    class_data.show_add_assignment_dialog = false;
                    class_data.new_assignment_content.clear();
                }
                if ui.button("确定添加").clicked() {
                    submit = true;
                }
            });
        });

    if submit {
        let date = class_data.new_assignment_date.trim().to_string();
        let content = class_data.new_assignment_content.trim().to_string();
        if date.is_empty() || content.is_empty() {
            *status_message = "日期和内容都不能为空".to_string();
            return;
        }
        // 用 try_send（非阻塞），避免阻塞主线程
        match db_tx.try_send(DbCommand::AddAssignment {
            class_id: class_data.class_id,
            date,
            content,
            exam_type: class_data.new_assignment_exam_type,
        }) {
            Ok(()) => {
                class_data.show_add_assignment_dialog = false;
                class_data.new_assignment_content.clear();
                *status_message = "正在添加作业...".to_string();
            }
            Err(e) => *status_message = format!("添加失败（后台繁忙）：{e}"),
        }
    }
}

/// 表格尺寸：左侧固定两列（姓名带预警圆点 / 学号）+ 作业列宽 + 行高 + 表头高。
const NAME_W: f32 = 150.0; // 姓名列
const NO_W: f32 = 92.0;    // 学号列
const COL_W: f32 = 128.0;  // 每次作业的成绩列
const ROW_H: f32 = 58.0;
/// 表头高三行：日期行 + 类型标签/标题首行 + 标题折行（最长两行，超出裁剪）。
const HDR_H: f32 = 64.0;

/// “整体一张表、统一滚动”的纵向成绩表本体。
///
/// 每行 = 一个学生：左侧固定“姓名（含预警圆点）+ 学号”两列，右侧是每次作业的成绩格。
/// 全部放进同一个 `both` 滚动区，所以左右天然同步；表头单独固定一行置顶，
/// 用 `grid_scroll_x` 和正文对齐横向滚动位置。
///
/// 本版新增：单元格点击聚焦（蓝框）、Shift+点击/方向键矩形选区（半透明蓝叠加）、
/// 列头 ☰ 菜单（全班标记/清空成绩/向下填充）、选区右键批量菜单——全部只写 dirty_matrix。
fn grid_table(
    ui: &mut egui::Ui,
    class_data: &mut ClassTabData,
    students: &[StudentRow],
    assignments: &[Assignment],
    warnings: &HashMap<i32, Vec<LocalWarning>>,
    sync_healthy: bool,
) {
    let hdr_bg = egui::Color32::from_rgb(235, 240, 250);
    let selection_tint = egui::Color32::from_rgba_premultiplied(60, 120, 255, 40);

    // 右键/菜单里攒下的批量动作：渲染完表格再统一执行（避免边画边改数据）。
    let mut pending: Option<GridAction> = None;

    // ---- 表头固定行（置顶）----
    let hout = egui::ScrollArea::horizontal()
        .id_source("grid_hscroll")
        .horizontal_scroll_offset(class_data.grid_scroll_x)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                header_cell(ui, "hdr_name", NAME_W, hdr_bg, |ui| {
                    ui.add_space(6.0);
                    ui.strong("姓名");
                });
                header_cell(ui, "hdr_no", NO_W, hdr_bg, |ui| {
                    ui.add_space(6.0);
                    ui.strong("学号");
                });
                for (col_idx, a) in assignments.iter().enumerate() {
                    // 整列在选区内 → 表头也高亮
                    let col_selected = (0..students.len()).any(|r| {
                        in_selection(&class_data.grid_state.selection, r, col_idx)
                    });
                    let rect = header_cell(ui, ("hdr", a.id), COL_W, hdr_bg, |ui| {
                        // child Ui 继承的是父级**横向**布局，先切纵向，行与行才能从上往下排。
                        ui.vertical(|ui| {
                            // 第一行：日期 + ☰ 菜单（右缘）
                            ui.horizontal(|ui| {
                                ui.strong(egui::RichText::new(&a.date).small());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        // 列头菜单：全班标记 / 清空成绩 / 向下填充
                                        ui.menu_button("☰", |ui| {
                                            column_menu(ui, a.id, students, &mut pending);
                                        });
                                    },
                                );
                            });
                            // 类型标签 + 作业内容：同一行放不下时标题**自动换行**
                            //（顶满列宽折行，最多两行；再长由 header_cell 裁剪兜底）。
                            ui.horizontal_wrapped(|ui| {
                                exam_type_tag(ui, &a.exam_type);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&a.title).small().weak(),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                    });
                    if col_selected {
                        ui.painter().rect_filled(rect, 6.0, selection_tint);
                    }
                    // 表头右键 = 同一个列菜单
                    let resp = ui.interact(
                        rect,
                        egui::Id::new(("hdr", a.id)),
                        egui::Sense::click(),
                    );
                    resp.context_menu(|ui| column_menu(ui, a.id, students, &mut pending));
                }
            });
        });
    class_data.grid_scroll_x = hout.state.offset.x;
    ui.separator();

    // ---- 正文：一个 both 滚动区把 [姓名 + 学号 + 作业列 + 学生行] 一起滚动 ----
    let main_out = egui::ScrollArea::both()
        .id_source("grid_main")
        .auto_shrink([false, false])
        .horizontal_scroll_offset(class_data.grid_scroll_x)
        .show(ui, |ui| {
            for (row_idx, st) in students.iter().enumerate() {
                let bg = row_bg(row_idx);
                ui.horizontal(|ui| {
                    // 左侧姓名列：学生姓名 + 预警圆点（点击展开详情）
                    data_cell(ui, ("name", st.student_id), NAME_W, bg, |ui| {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(&st.name);
                            ui.add_space(3.0);
                            warning_dot(
                                ui,
                                st.student_id,
                                warnings,
                                !sync_healthy,
                                &mut class_data.show_warning_detail,
                            );
                        });
                    });
                    // 学号列
                    data_cell(ui, ("no", st.student_id), NO_W, bg, |ui| {
                        ui.add_space(4.0);
                        ui.weak(&st.student_no);
                    });
                    // 作业列：每格一个“状态 + 分数 + 订正”编辑区
                    let next_student = students.get(row_idx + 1).map(|s| s.student_id);
                    let prev_student = if row_idx > 0 {
                        students.get(row_idx - 1).map(|s| s.student_id)
                    } else {
                        None
                    };
                    for (col_idx, a) in assignments.iter().enumerate() {
                        // 焦点字段只对"焦点格那一列"生效，其它列一律 None
                        let focus_field = class_data
                            .grid_state
                            .focus
                            .filter(|(sid, aid, _)| *sid == st.student_id && *aid == a.id)
                            .map(|(_, _, f)| f);
                        let cell_focused = class_data
                            .grid_state
                            .focus
                            .map(|(sid, aid, _)| sid == st.student_id && aid == a.id)
                            .unwrap_or(false);
                        let rect = data_cell(ui, ("cell", a.id, st.student_id), COL_W, bg, |ui| {
                            cell(
                                ui,
                                class_data,
                                a,
                                st,
                                focus_field,
                                row_idx,
                                col_idx,
                                next_student,
                                prev_student,
                            );
                        });
                        // 选区：半透明蓝叠加在原背景之上（订正色仍透出来）
                        if in_selection(&class_data.grid_state.selection, row_idx, col_idx) {
                            ui.painter().rect_filled(rect, 5.0, selection_tint);
                        }
                        // 聚焦格：蓝色 2px 描边
                        if cell_focused {
                            ui.painter()
                                .rect_stroke(rect, 5.0, egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(37, 99, 235)));
                        }
                        // 点击：聚焦 / Shift+点击扩展选区；右键：批量菜单
                        let resp = ui.interact(
                            rect,
                            egui::Id::new(("cellbg", a.id, st.student_id)),
                            egui::Sense::click(),
                        );
                        if resp.clicked() {
                            let shift = ui.input(|i| i.modifiers.shift);
                            let gs = &mut class_data.grid_state;
                            if shift {
                                let anchor =
                                    gs.sel_anchor.unwrap_or((row_idx, col_idx));
                                gs.selection = Some((
                                    (anchor.0.min(row_idx), anchor.1.min(col_idx)),
                                    (anchor.0.max(row_idx), anchor.1.max(col_idx)),
                                ));
                                // 选区时把焦点钉在锚点格，Esc/单击才清
                            } else {
                                gs.selection = None;
                                gs.sel_anchor = Some((row_idx, col_idx));
                                gs.focus = Some((st.student_id, a.id, CellField::Status));
                            }
                        }
                        resp.context_menu(|ui| {
                            selection_menu(
                                ui,
                                class_data,
                                row_idx,
                                col_idx,
                                st.student_id,
                                a.id,
                                students,
                                assignments,
                                &mut pending,
                            );
                        });
                    }
                });
                ui.add_space(2.0);
            }
        });
    class_data.grid_scroll_x = main_out.state.offset.x;

    // ---- 渲染完统一执行菜单攒下的批量动作（只写 dirty_matrix）----
    if let Some(action) = pending.take() {
        apply_grid_action(class_data, action);
    }
}

/// 表头里的作业类型标签：一个带颜色的小图标 + 中文类型名（常规/模考/期末考…）。
fn exam_type_tag(ui: &mut egui::Ui, et: &ExamType) {
    let (icon, color) = match et {
        ExamType::Regular => ("📝", egui::Color32::from_rgb(59, 130, 246)),
        // 回家作业：青绿色，与常规作业明确区分（日常主项，出现频率最高）
        ExamType::Homework => ("✏️", egui::Color32::from_rgb(13, 148, 136)),
        ExamType::Quiz => ("🧪", egui::Color32::from_rgb(16, 185, 129)),
        ExamType::Mock => ("📖", egui::Color32::from_rgb(245, 158, 11)),
        ExamType::Final => ("🎓", egui::Color32::from_rgb(139, 92, 246)),
        ExamType::Competition => ("🏆", egui::Color32::from_rgb(225, 29, 72)),
    };
    ui.colored_label(color, format!("{icon} {}", et.label()));
}

/// 交替行背景色：偶数行浅蓝，奇数行白色。
fn row_bg(i: usize) -> egui::Color32 {
    if i.is_multiple_of(2) {
        egui::Color32::from_rgb(246, 249, 255)
    } else {
        egui::Color32::WHITE
    }
}

/// 画一个表头格：固定尺寸的圆角背景 + 在矩形内放内容。返回矩形（选区高亮用）。
///
/// `id_salt`：同一父 Ui 里会连续创建多个子 Ui，必须给唯一的 id 防冲突。
fn header_cell(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    width: f32,
    bg: egui::Color32,
    add_content: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, HDR_H), egui::Sense::hover());
    ui.painter().rect_filled(rect, 6.0, bg);
    // 固定矩形内画内容：必须用 `child_ui` 而不是 `allocate_ui_at_rect`——
    // 后者在内容溢出矩形时会把**溢出宽度计入父光标**（egui 文档明说
    // "If the contents overflow, more space will be allocated"），而表头里的
    // 日期+类型标签+菜单容易超列宽，会把后续表头列越推越右，跟数据列错位。
    // `child_ui` 只在矩形内布局、不推进父光标，列距恒等于 width + 间距。
    // （不额外收窄裁剪：内容靠 wrap/布局自身保证不超宽，裁剪交给滚动区。）
    let mut child = ui.child_ui_with_id_source(
        rect,
        *ui.layout(),
        (egui::Id::new("grid_hdr_cell"), id_salt),
        None,
    );
    add_content(&mut child);
    rect
}

/// 画一个数据格：固定尺寸的行背景 + 在矩形内放内容（行背景会在订正色之下）。
/// 返回矩形（点击聚焦 / 选区叠加 / 聚焦描边都要用它）。
fn data_cell(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    width: f32,
    bg: egui::Color32,
    add_content: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_H), egui::Sense::hover());
    ui.painter().rect_filled(rect, 5.0, bg);
    // 同 header_cell：内容溢出不推进父光标，保证列距恒定（与表头逐列对齐）。
    let mut child = ui.child_ui_with_id_source(
        rect,
        *ui.layout(),
        (egui::Id::new("grid_data_cell"), id_salt),
        None,
    );
    add_content(&mut child);
    rect
}

/// 一个格子 = 一个学生 × 一次作业：提交状态下拉 + 分数输入框 + 订正状态下拉。
///
/// 读取顺序：先看“未保存区 dirty_matrix”，没有再看数据库里的 matrix。所有改动走
/// `commit_cell`（带撤销快照）写 `dirty_matrix`，不直接触库。
///
/// 键盘流支持：本格被聚焦（`focus_field` 有值）时画浅蓝高亮；成绩框持有键盘焦点时
/// Enter/↑/↓ 提交并上下移行（全局键盘处理在成绩框持焦时让路，见 `handle_grid_keys`）。
#[allow(clippy::too_many_arguments)]
fn cell(
    ui: &mut egui::Ui,
    class_data: &mut ClassTabData,
    assignment: &Assignment,
    row: &StudentRow,
    focus_field: Option<CellField>,
    _row_idx: usize,
    _col_idx: usize,
    next_student: Option<i32>,
    prev_student: Option<i32>,
) {
    let key = (assignment.id, row.student_id);

    // 这一格当前显示内容（直接读 StudentRow 预整理好的这格）
    let gc = row.grades.get(&assignment.id);
    let current = gc
        .map(|g| g.status.clone())
        .unwrap_or_else(|| "未录".to_string());
    let current_score = gc.and_then(|g| g.score.clone());
    let current_corr = gc
        .map(|g| g.correction_status.clone())
        .unwrap_or_else(|| "无需订正".to_string());

    let mut picked = current.clone();
    let mut picked_corr = current_corr.clone();
    let mut changed = false;
    let mut commit_score: Option<String> = None;
    let mut commit_move: Option<i32> = None; // 成绩框 Enter/↑/↓ 后要移到的那行学生

    // 背景色：订正状态 + 逾期天数一起决定
    let bg = correction_color(&current_corr, overdue_days(&assignment.date));

    // 分数输入缓冲（还没回车/失焦时暂存 score_edits，避免每帧刷新丢字）
    let mut score_buf = class_data
        .score_edits
        .get(&key)
        .cloned()
        .unwrap_or_else(|| current_score.unwrap_or_default());

    let mut frame = egui::Frame::none()
        .rounding(egui::Rounding::same(5.0))
        .inner_margin(egui::Margin::symmetric(3.0, 2.0));
    if let Some(color) = bg {
        frame = frame.fill(color);
    }
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 2.0);
        ui.vertical(|ui| {
            // 第一行：提交状态 + 分数输入（当前字段是这俩之一 → 浅蓝底高亮）
            let hl_first = matches!(focus_field, Some(CellField::Status | CellField::Score));
            let first = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
                if hl_first {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgba_premultiplied(60, 120, 255, 30))
                        .rounding(egui::Rounding::same(3.0))
                        .show(ui, |ui| add(ui));
                } else {
                    add(ui);
                }
            };
            first(ui, &mut |ui| {
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_source(("grid", assignment.id, row.student_id))
                        .width(52.0)
                        .selected_text(&current)
                        .show_ui(ui, |ui| {
                            for opt in ["已交", "未交", "补交", "免做", "未录"] {
                                if ui
                                    .selectable_value(&mut picked, opt.to_string(), opt)
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                    let score_id = egui::Id::new(("cell_score", row.student_id, assignment.id));
                    let score_resp = egui::TextEdit::singleline(&mut score_buf)
                        .id_source(score_id)
                        .desired_width(44.0)
                        .hint_text("分数")
                        .show(ui);
                    // 下一帧要把键盘焦点交给这个成绩框（来自键盘流 Tab/方向键）
                    if class_data.grid_state.pending_focus
                        == Some((row.student_id, assignment.id, CellField::Score))
                    {
                        ui.memory_mut(|m| m.request_focus(score_id));
                        class_data.grid_state.pending_focus = None;
                    }
                    // 成绩框持有焦点时：Enter/↓ 提交并下移一行；↑ 提交并上移一行；
                    // Tab（无 Shift）提交并切到本格订正状态，Shift+Tab 切回提交状态。
                    // （全局键盘处理器在控件持焦时让路，所以这些键必须就地处理。）
                    if score_resp.response.has_focus() {
                        let (enter, down, up, tab, shift) = ui.input(|i| {
                            (
                                i.key_pressed(egui::Key::Enter),
                                i.key_pressed(egui::Key::ArrowDown),
                                i.key_pressed(egui::Key::ArrowUp),
                                i.key_pressed(egui::Key::Tab),
                                i.modifiers.shift,
                            )
                        });
                        if enter || down {
                            commit_score = Some(score_buf.trim().to_string());
                            commit_move = next_student;
                        } else if up {
                            commit_score = Some(score_buf.trim().to_string());
                            commit_move = prev_student;
                        } else if tab {
                            commit_score = Some(score_buf.trim().to_string());
                            let nf = if shift { CellField::Status } else { CellField::Correction };
                            class_data.grid_state.focus =
                                Some((row.student_id, assignment.id, nf));
                        }
                    }
                    // 失焦也要提交（点别处 = 认可这一格的输入）
                    if score_resp.response.lost_focus() && commit_score.is_none() {
                        commit_score = Some(score_buf.trim().to_string());
                    }
                });
            });
            // 第二行：订正状态（当前字段是订正 → 浅蓝底高亮）
            let hl_second = matches!(focus_field, Some(CellField::Correction));
            let second = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
                if hl_second {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgba_premultiplied(60, 120, 255, 30))
                        .rounding(egui::Rounding::same(3.0))
                        .show(ui, |ui| add(ui));
                } else {
                    add(ui);
                }
            };
            second(ui, &mut |ui| {
                egui::ComboBox::from_id_source(("corr", assignment.id, row.student_id))
                    .width(90.0)
                    .selected_text(&current_corr)
                    .show_ui(ui, |ui| {
                        for opt in ["无需订正", "待订正", "已订正", "二次订正"] {
                            if ui
                                .selectable_value(&mut picked_corr, opt.to_string(), opt)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });
        });
    });

    // 分数还没提交时也要写回缓冲，保住输入光标位置
    class_data.score_edits.insert(key, score_buf.clone());

    // 真有改动才写进未保存区（带撤销快照；基线沿用数据库那行，保留其它信息）
    if changed || commit_score.is_some() {
        let status_changed = changed;
        let score = commit_score.clone();
        let label = if commit_score.is_some() { "录入成绩" } else { "改提交/订正状态" };
        let picked = picked.clone();
        let picked_corr = picked_corr.clone();
        commit_cell(class_data, key, label, |sub| {
            if status_changed {
                sub.status = picked;
                sub.correction_status = picked_corr;
            }
            if let Some(sc) = score {
                sub.score = if sc.is_empty() { None } else { Some(sc) };
                // 录了分就等于交了：老师的录入习惯是"打个分"，不会先翻状态。
                // 不自动置的话，保存进库的是 (未交, 90)——预警把有分的学生当缺交算。
                auto_submitted_when_scored(sub);
            }
        });
        if commit_score.is_some() {
            // 已提交 → 清掉该格缓冲，下一帧按提交后的值重新初始化
            class_data.score_edits.remove(&key);
        }
    }

    // 成绩框里按了 Enter/↓/↑：提交后把焦点移到目标行第一个字段（到头就停住）。
    // 注意 next_student/prev_student 为 None 表示没有那一行，这里直接不动。
    if let Some(target) = commit_move {
        let gs = &mut class_data.grid_state;
        gs.focus = Some((target, assignment.id, CellField::Status));
        gs.selection = None;
    }
}

/// 订正追踪侧边面板：列出当前班所有“还没订正完”的记录，可一键标成已订正。
fn correction_panel(
    ctx: &egui::Context,
    class_data: &mut ClassTabData,
    status_message: &mut String,
) {
    // 先快照只读数据（学生、作业、格子集合），避免闭包里跟“写 dirty_matrix”抢借用
    let students = class_data.students.clone();
    let assignments = class_data.assignments.clone();
    let mut keys: Vec<(i32, i32)> = class_data.matrix.keys().copied().collect();
    keys.extend(class_data.dirty_matrix.keys().copied());
    keys.sort_unstable();
    keys.dedup();

    // 过滤：只留“还需订正”的记录（不含无需订正 / 已订正）
    let mut rows: Vec<CorrRow> = Vec::new();
    for key in keys {
        let corr = class_data
            .dirty_matrix
            .get(&key)
            .map(|s| s.correction_status.clone())
            .or_else(|| class_data.matrix.get(&key).map(|s| s.correction_status.clone()));
        let Some(corr) = corr else { continue };
        if corr == "无需订正" || corr == "已订正" {
            continue;
        }
        let Some(student) = students.iter().find(|s| s.id == key.1) else { continue };
        let Some(assignment) = assignments.iter().find(|a| a.id == key.0) else { continue };
        rows.push(CorrRow {
            key,
            student_name: student.name.clone(),
            student_no: student.student_number.clone(),
            assignment_label: format!("{} {}", assignment.date, assignment.title),
            overdue: overdue_days(&assignment.date),
            corr,
        });
    }
    // 最久没订正的排上面
    rows.sort_by_key(|r| std::cmp::Reverse(r.overdue));

    let mut wants_close = false;
    let mut mark: Option<(i32, i32)> = None;
    egui::SidePanel::right("correction_panel")
        .resizable(true)
        .default_width(360.0)
        .min_width(300.0)
        .show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.strong(format!("订正追踪 · {} 条待处理", rows.len()));
                if ui.small_button("✖ 关闭").clicked() {
                    wants_close = true;
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("correction_grid")
                    .striped(true)
                    .num_columns(6)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.strong("学生");
                        ui.strong("学号");
                        ui.strong("作业");
                        ui.strong("逾期");
                        ui.strong("订正状态");
                        ui.strong("操作");
                        ui.end_row();
                        for row in &rows {
                            ui.label(&row.student_name);
                            ui.label(&row.student_no);
                            ui.label(&row.assignment_label);
                            ui.label(if row.overdue > 0 {
                                format!("{} 天", row.overdue)
                            } else {
                                "-".into()
                            });
                            ui.label(&row.corr);
                            if ui.small_button("标记已订正").clicked() {
                                mark = Some(row.key);
                            }
                            ui.end_row();
                        }
                    });
            });
        });

    if wants_close {
        class_data.show_correction_panel = false;
    }
    // “标记已订正”写进未保存区；下次渲染这条自动从列表消失，点“保存所有修改”才写库
    if let Some(key) = mark {
        let base = class_data.matrix.get(&key).cloned();
        let entry = class_data.dirty_matrix.entry(key).or_insert_with(|| match base {
            Some(b) => b,
            None => new_cell(key.0, key.1),
        });
        entry.correction_status = "已订正".to_string();
        *status_message = "已标记为「已订正」，记得点“保存所有修改”写库".to_string();
    }
}

/// 订正面板中一行要展示的信息。
struct CorrRow {
    key: (i32, i32),
    student_name: String,
    student_no: String,
    assignment_label: String,
    overdue: i64,
    corr: String,
}

/// 一个“还没录过”的空白单元格（保存时状态为“未录”的格子会被跳过）。
fn new_cell(assignment_id: i32, student_id: i32) -> Submission {
    Submission {
        assignment_id,
        student_id,
        status: "未录".to_string(),
        score: Some(String::new()),
        correction_status: "无需订正".to_string(),
        wrong_questions: Some(String::new()),
    }
}

/// “导入学生名单”：弹原生文件对话框选 xlsx，把一个导入命令交给后台。
/// 后台读完文件再写库；成功后会回传事件，界面随即自动刷新该班级标签。
fn import_button(
    ui: &mut egui::Ui,
    class_data: &ClassTabData,
    db_tx: &mpsc::Sender<DbCommand>,
    status_message: &mut String,
) {
    if ui.button("📂 导入学生名单 (xlsx)").clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Excel", &["xlsx", "xls"])
            .pick_file()
        {
            let file_path = path.to_string_lossy().to_string();
            let class_id = class_data.class_id;
            let existing = class_data.students.len();
            // 用 try_send（非阻塞）把命令排给后台，避免阻塞主线程
            match db_tx.try_send(DbCommand::ImportStudentsFromXlsx { class_id, file_path }) {
                Ok(()) => {
                    if existing > 0 {
                        *status_message = format!(
                            "已有 {existing} 名学生，导入会追加（不会删除现有学生），正在导入..."
                        );
                    } else {
                        *status_message = "正在导入学生名单...".to_string();
                    }
                }
                Err(e) => *status_message = format!("导入排队失败（后台可能繁忙）：{e}"),
            }
        }
    }
}

/// “保存所有修改”：把未保存区 `dirty_matrix` 里改过的格子一次交给后台写库，成功后清空未保存区。
/// 顺手把这一批的“成绩/缺交”发给中枢后台同步（有成绩→发成绩；未交→记缺交）。
fn save_all_button(
    ui: &mut egui::Ui,
    class_data: &mut ClassTabData,
    db_tx: &mpsc::Sender<DbCommand>,
    hub_tx: &mpsc::Sender<HubCommand>,
    status_message: &mut String,
) {
    if ui.button("保存所有修改").clicked() {
        let mut saved = 0usize;
        let mut failed = 0usize;
        let mut hub_items: Vec<HubSyncItem> = Vec::new();
        for ((assign_id, stud_id), sub) in class_data.dirty_matrix.iter() {
            // “未录” = 老师没动过，不写空记录
            if sub.status == "未录" {
                continue;
            }
            let ok = db_tx.try_send(DbCommand::SaveSubmission {
                assignment_id: *assign_id,
                student_id: *stud_id,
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

            // 中枢同步（按学号当 student_id；缺交/成绩二选一）
            if let Some(student_number) = class_data
                .students
                .iter()
                .find(|s| s.id == *stud_id)
                .map(|s| s.student_number.clone())
            {
                // 找到这次作业的类型（同步到中枢时按难度归一化）——找不到就按常规兜底
                let exam_type = class_data
                    .assignments
                    .iter()
                    .find(|a| a.id == *assign_id)
                    .map(|a| a.exam_type)
                    .unwrap_or(crate::db::ExamType::Regular);
                if sub.status == "未交" {
                    hub_items.push(HubSyncItem {
                        student_number,
                        assignment_id: assign_id.to_string(),
                        exam_type,
                        score: None,
                    });
                } else if let Some(score) = sub
                    .score
                    .as_deref()
                    .and_then(|x| x.trim().parse::<f32>().ok())
                {
                    hub_items.push(HubSyncItem {
                        student_number,
                        assignment_id: assign_id.to_string(),
                        exam_type,
                        score: Some(score),
                    });
                }
            }
        }
        // 有要同步的内容就把整个批次丢给中枢后台（连不上它会自己跳过，不影响保存）
        if !hub_items.is_empty() {
            if let Err(e) = hub_tx.try_send(HubCommand::SyncBatch { items: hub_items }) {
                eprintln!("[Hub] 同步命令排队失败：{e}");
            }
        }
        // 成绩已提交中枢，预警可能变化 → 顺手触发一次刷新（连不上就忽略，圆点保持原状）
        if saved > 0 {
            let _ = hub_tx.try_send(HubCommand::RefreshWarnings {
                class_id: class_data.class_id,
            });
        }
        if failed > 0 {
            *status_message = format!("部分保存失败：成功{saved}条，{failed}条排队失败");
        } else {
            *status_message = format!("已保存 {saved} 条修改；撤销栈已清空");
            // 全部排队成功 → 清空未保存区；标签的“●”也会跟着消失。
            // 数据已入库，撤销/重做栈里记的都是"未保存区"的快照，此时已无意义，
            // 清空以免老师 Ctrl+Z 把"已入库"的状态改回未保存态造成错觉。
            //
            // ⚠️ 同时把刚保存的值**写回 matrix**：数据库写入是异步的，matrix 还是
            // 上一次加载时的旧快照——不清 dirty 又不回写的话，界面会"弹回"旧值
            // （老师看到的就是"已交保存后变回未交"）。回写是乐观的，与"assume
            // 排队即成功"的既有语义一致；真实失败下次刷新班级数据时会纠正。
            for ((assign_id, stud_id), sub) in class_data.dirty_matrix.iter() {
                if sub.status == "未录" {
                    continue; // 未录的格子没保存过，matrix 保持原值
                }
                class_data.matrix.insert((*assign_id, *stud_id), sub.clone());
            }
            class_data.dirty_matrix.clear();
            class_data.score_edits.clear(); // 分数缓冲一并清掉，下一帧按回写后的值重新初始化
            class_data.grid_state.undo_stack.clear();
            class_data.grid_state.redo_stack.clear();
        }
    }
}

/// 把空字符串还原成 None（数据库里就不存空成绩/错题）。
fn to_optional(t: Option<String>) -> Option<String> {
    match t {
        Some(s) => {
            let x = s.trim().to_string();
            if x.is_empty() {
                None
            } else {
                Some(x)
            }
        }
        None => None,
    }
}

/// 录了分就等于交了：往「未交/未录」的格子里填了非空分数 → 自动置为「已交」。
///
/// 为什么必须有：老师批量录成绩时只打分、不翻状态下拉（「📋 粘贴成绩」的提示语
/// 也明说"只填成绩"）。不自动置的话，保存进库的是 `(未交, 90)`——成绩在库里、
/// 人却按缺交算，预警把有分的学生当缺交，圆点全错。
/// 已交/补交/免做保持不动；清空分数不回退状态（老师可能想保留"交了但没分"）。
fn auto_submitted_when_scored(sub: &mut Submission) {
    if sub.score.is_some() && matches!(sub.status.as_str(), "未交" | "未录" | "") {
        sub.status = "已交".to_string();
    }
}

/// 学生姓名旁的预警圆点：按预警状态与严重级上色。
///
/// 规则（与需求表一一对应）：
/// - 有 ≥1 条 Open 且其中含 High → 红
/// - 有 ≥1 条 Open，全部 Medium/Low → 黄
/// - 没有 Open，但存在 Acknowledged → 绿
/// - 没有任何预警记录 → 灰（不占视觉注意力）
///
/// ⚠️ **不再因为"没连上同事"就把圆点全部抹灰**（旧版是那样，是集中式中枢时代的遗留）：
/// 现在预警由本机引擎算，同事不在线时本机数据照样出预警——这正是"离线自治"的验收点
/// （A 关机 → B 本地仍有色）。同步通道降级只在**没有预警**时的 hover 文案里说明。
///
/// 点击圆点会打开该生的预警详情窗口。
fn warning_dot(
    ui: &mut egui::Ui,
    student_id: i32,
    warnings: &HashMap<i32, Vec<LocalWarning>>,
    sync_degraded: bool,
    detail: &mut Option<i32>,
) {
    let list = warnings.get(&student_id).cloned().unwrap_or_default();
    let any_open_high = list
        .iter()
        .any(|w| w.status == "Open" && w.severity.eq_ignore_ascii_case("High"));
    let any_open = list.iter().any(|w| w.status == "Open");
    let any_ack = list.iter().any(|w| w.status == "Acknowledged");

    let (color, radius, tip) = if any_open_high {
        (egui::Color32::from_rgb(220, 38, 38), 6.0, "有高危预警，点击查看") // 红
    } else if any_open {
        (egui::Color32::from_rgb(234, 179, 8), 6.0, "有预警未处理，点击查看") // 黄
    } else if any_ack {
        (egui::Color32::from_rgb(34, 197, 94), 5.0, "预警已确认") // 绿
    } else if sync_degraded {
        // 灰但把话说清楚：不是"没人需要关注"，而是"暂时只看到本机数据"。
        (
            egui::Color32::from_rgb(209, 213, 219),
            4.0,
            "暂无预警（未连上同事：目前只按本机数据判断）",
        )
    } else {
        (egui::Color32::from_rgb(209, 213, 219), 4.0, "暂无预警") // 灰
    };

    let has_any = !list.is_empty();
    let resp = ui
        .allocate_response(egui::vec2(12.0, 12.0), egui::Sense::click())
        .on_hover_text(tip);
    ui.painter().circle_filled(resp.rect.center(), radius, color);
    if resp.clicked() && has_any {
        *detail = Some(student_id);
    }
}

/// 预警详情窗口：列出某学生的每条预警（原因 + 严重级 + 时间 + 状态 + 确认按钮）。
/// 对 Open 的预警提供“确认”按钮，点击后交给后台把本地状态翻成 Acknowledged。
///
/// 参数都是绘制该窗口所需的上下文，拆成结构体反而要多写一层搬运，故允许超参。
#[allow(clippy::too_many_arguments)]
fn warning_detail_window(
    ctx: &egui::Context,
    student_id: i32,
    student_name: &str,
    warnings: &HashMap<i32, Vec<LocalWarning>>,
    class_id: i32,
    hub_tx: &mpsc::Sender<HubCommand>,
    status_message: &mut String,
    open: &mut Option<i32>,
) {
    let list: Vec<LocalWarning> = warnings.get(&student_id).cloned().unwrap_or_default();
    let open_count = list.iter().filter(|w| w.status == "Open").count();
    if list.is_empty() {
        *open = None;
        return;
    }

    let mut close = false;
    // 记录“点确认”的 warning_id，等这帧画完再发命令（避免在 UI 借用在循环里发命令）
    let mut to_ack: Option<String> = None;

    egui::Window::new(format!(
        "⚠️ {student_name} 的预警（{open_count} 条未处理）"
    ))
    .collapsible(false)
    .resizable(true)
    .default_width(360.0)
    // 固定屏幕居中（与「添加作业」弹窗一致）：egui 的 Window 会记住上次被
    // 拖到的位置，不锚定的话位置会到处乱飘。锚定后不可拖动，只能调整大小。
    .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
    .show(ctx, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            for w in &list {
                let status_color = match w.status.as_str() {
                    "Open" => egui::Color32::from_rgb(220, 38, 38),
                    _ => egui::Color32::from_rgb(34, 197, 94),
                };
                let sev_color = match w.severity.to_ascii_uppercase().as_str() {
                    "HIGH" => egui::Color32::from_rgb(220, 38, 38),
                    "MEDIUM" => egui::Color32::from_rgb(234, 179, 8),
                    _ => egui::Color32::from_rgb(120, 120, 120),
                };

                // 顶行：严重级 + 状态 各自带色块（存储保持英文，界面显示中文）
                ui.horizontal(|ui| {
                    ui.colored_label(sev_color, severity_zh(&w.severity));
                    ui.separator();
                    ui.colored_label(status_color, status_zh(&w.status));
                    ui.separator();
                    ui.weak(format_time(&w.created_at));
                    // Open 预警才给“确认”按钮
                    if w.status == "Open"
                        && ui
                            .small_button("确认")
                            .on_hover_text("标记为已处理，圆点会变绿")
                            .clicked()
                    {
                        to_ack = Some(w.warning_id.clone());
                    }
                });
                // 原因（reason 已用换行拼成多行；学科前缀也翻成中文）
                for sig in w.reason.lines() {
                    let sig = sig.trim();
                    if !sig.is_empty() {
                        ui.label(reason_zh(sig));
                    }
                }
                ui.separator();
            }
        });
        ui.horizontal(|ui| {
            if ui.button("关闭").clicked() {
                close = true;
            }
        });
    });

    // 点了“确认”：交给中枢后台去 ack，成功后它会重拉预警、圆点自动变绿
    if let Some(warning_id) = to_ack {
        match hub_tx.try_send(HubCommand::AcknowledgeWarning { class_id, warning_id }) {
            Ok(()) => *status_message = "已发送确认请求...".to_string(),
            Err(e) => *status_message = format!("确认命令排队失败（后台可能繁忙）：{e}"),
        }
    }
    if close {
        *open = None;
    }
}

/// 严重度的中文显示名（库里存英文便于代码比较，只在界面翻译）。
fn severity_zh(s: &str) -> &str {
    match s.to_ascii_uppercase().as_str() {
        "HIGH" => "高危",
        "MEDIUM" => "中等",
        "LOW" => "低",
        _ => s,
    }
}

/// 预警状态的中文显示名。
fn status_zh(s: &str) -> &str {
    match s {
        "Open" => "未处理",
        "Acknowledged" => "已确认",
        _ => s,
    }
}

/// 原因行开头的学科前缀翻译（引擎落库时是 "Math：..."，界面显示 "数学：..."）。
fn reason_zh(line: &str) -> String {
    for (en, zh) in [
        ("Math", "数学"),
        ("Chinese", "语文"),
        ("English", "英语"),
        ("Other", "综合"),
    ] {
        for colon in ["：", ":"] {
            if let Some(rest) = line.strip_prefix(format!("{en}{colon}").as_str()) {
                return format!("{zh}{colon}{rest}");
            }
        }
    }
    line.to_string()
}


// ===================== 批量操作（列头 ☰ / 选区右键） =====================

/// 菜单里攒下的一个批量动作：渲染阶段只"记账"，表格画完统一执行。
/// 这样闭包里不用抓 `&mut ClassTabData`，借用干净，动作也不会边画边生效。
struct GridAction {
    label: &'static str,
    keys: Vec<(i32, i32)>,
    op: GridOp,
}

enum GridOp {
    /// 整批写提交状态
    SetStatus(String),
    /// 整批写订正状态
    SetCorr(String),
    /// 整批清空成绩
    ClearScores,
    /// 把本列所有"未交"改成"已交"（老师常用：默认都交了）
    UnsubmittedToSubmitted,
    /// 向下填充：把锚点行的整格值复制到本列其余行
    FillDown { assignment_id: i32, from_row: usize },
}

/// 列头 ☰ 菜单（也用于表头右键）。作用域 = 本列所有学生。
fn column_menu(ui: &mut egui::Ui, assignment_id: i32, students: &[StudentRow], pending: &mut Option<GridAction>) {
    let keys: Vec<(i32, i32)> = students.iter().map(|s| (assignment_id, s.student_id)).collect();
    if keys.is_empty() {
        return;
    }
    if ui.button("全班标记 已交").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "全班标记已交", keys: keys.clone(), op: GridOp::SetStatus("已交".into()) });
    }
    if ui.button("全班标记 未交").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "全班标记未交", keys: keys.clone(), op: GridOp::SetStatus("未交".into()) });
    }
    ui.separator();
    if ui.button("把本列所有未交改为已交").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "未交改为已交", keys: keys.clone(), op: GridOp::UnsubmittedToSubmitted });
    }
    if ui.button("清空本列成绩").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "清空本列成绩", keys: keys.clone(), op: GridOp::ClearScores });
    }
    if ui.button("向下填充（第 1 行 → 全列）").clicked() {
        ui.close_menu();
        *pending = Some(GridAction {
            label: "向下填充",
            keys: keys.clone(),
            op: GridOp::FillDown { assignment_id, from_row: 0 },
        });
    }
    ui.separator();
    if ui.button("全班标记 已订正").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "全班标记已订正", keys: keys.clone(), op: GridOp::SetCorr("已订正".into()) });
    }
    if ui.button("全班标记 待订正").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "全班标记待订正", keys: keys.clone(), op: GridOp::SetCorr("待订正".into()) });
    }
}

/// 选区（或单击格）右键批量菜单。
///
/// 作用域解析：有 `selection` 用选区矩形；没有就用当前右键的格子本身——
/// 老师不用先框选也能对单格批量改。
#[allow(clippy::too_many_arguments)]
fn selection_menu(
    ui: &mut egui::Ui,
    class_data: &ClassTabData,
    row_idx: usize,
    col_idx: usize,
    student_id: i32,
    assignment_id: i32,
    students: &[StudentRow],
    assignments: &[Assignment],
    pending: &mut Option<GridAction>,
) {
    let gs = &class_data.grid_state;
    let sids: Vec<i32> = students.iter().map(|s| s.student_id).collect();
    let aids: Vec<i32> = assignments.iter().map(|a| a.id).collect();
    let keys: Vec<(i32, i32)> = match gs.selection {
        Some(((r0, c0), (r1, c1))) => (r0..=r1)
            .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
            .filter_map(|(r, c)| {
                let sid = sids.get(r).copied()?;
                let aid = aids.get(c).copied()?;
                Some((aid, sid))
            })
            .collect(),
        None => vec![(assignment_id, student_id)],
    };
    ui.label(format!("{} 个单元格", keys.len()));
    ui.separator();
    let mark_status = |ui: &mut egui::Ui, v: &str, pending: &mut Option<GridAction>| {
        if ui.button(format!("标记 {v}")).clicked() {
            ui.close_menu();
            *pending = Some(GridAction { label: "批量标记状态", keys: keys.clone(), op: GridOp::SetStatus(v.into()) });
        }
    };
    mark_status(ui, "已交", pending);
    mark_status(ui, "未交", pending);
    mark_status(ui, "补交", pending);
    mark_status(ui, "免做", pending);
    ui.separator();
    let mark_corr = |ui: &mut egui::Ui, v: &str, pending: &mut Option<GridAction>| {
        if ui.button(format!("订正：{v}")).clicked() {
            ui.close_menu();
            *pending = Some(GridAction { label: "批量标记订正", keys: keys.clone(), op: GridOp::SetCorr(v.into()) });
        }
    };
    mark_corr(ui, "已订正", pending);
    mark_corr(ui, "待订正", pending);
    mark_corr(ui, "二次订正", pending);
    ui.separator();
    if ui.button("清空成绩").clicked() {
        ui.close_menu();
        *pending = Some(GridAction { label: "批量清空成绩", keys, op: GridOp::ClearScores });
    }
    let _ = (row_idx, col_idx);
}

/// 执行菜单攒下的批量动作：全部走 `batch_edit`（一次动作 = 一个撤销批次）。
fn apply_grid_action(cd: &mut ClassTabData, action: GridAction) {
    let GridAction { label, keys, op } = action;
    let n = match op {
        GridOp::SetStatus(v) => {
            batch_edit(cd, &keys, label, |s, _| s.status = v.clone())
        }
        GridOp::SetCorr(v) => {
            batch_edit(cd, &keys, label, |s, _| s.correction_status = v.clone())
        }
        GridOp::ClearScores => {
            batch_edit(cd, &keys, label, |s, _| s.score = None)
        }
        GridOp::UnsubmittedToSubmitted => {
            // 只动"当前是未交"的格子：先按生效值筛一遍
            let targets: Vec<(i32, i32)> = keys
                .into_iter()
                .filter(|k| cell_of(cd, *k).map(|s| s.status == "未交").unwrap_or(false))
                .collect();
            batch_edit(cd, &targets, label, |s, _| s.status = "已交".to_string())
        }
        GridOp::FillDown { assignment_id, from_row } => {
            // 源行：锚点行的当前整格值（dirty 优先）
            let sid = cd.students.get(from_row).map(|s| s.id);
            let Some(sid) = sid else { return };
            let src_key = (assignment_id, sid);
            let (st, sc, co) = match cell_of(cd, src_key) {
                Some(s) => (s.status.clone(), s.score.clone(), s.correction_status.clone()),
                None => ("未录".to_string(), None, "无需订正".to_string()),
            };
            batch_edit(cd, &keys, label, |s, _| {
                s.status = st.clone();
                s.score = sc.clone();
                s.correction_status = co.clone();
            })
        }
    };
    if n > 0 {
        // 老师看得到结果的提示（未保存 ● 由 dirty_matrix 非空自动出现）
        tracing::info!(cells = n, action = label, "批量操作完成（未保存）");
    }
}

// ===================== 粘贴成绩（通道：剪贴板 → dirty_matrix） =====================

/// 工具栏「📋 粘贴成绩」：把剪贴板里的成绩块（Excel 复制出来的一列/一块）
/// 从锚点开始按学生行顺序填进"成绩"字段。
///
/// 锚点优先级：选区左上角 → 焦点格 → 都没有则提示"请先点选起始单元格"。
/// 只写 score，不动提交/订正状态；一次粘贴 = 一个撤销批次。
fn paste_scores_button(
    ui: &mut egui::Ui,
    class_data: &mut ClassTabData,
    status_message: &mut String,
) {
    if ui.button("📋 粘贴成绩").on_hover_text(
        "先复制 Excel 里的一列分数，再点选起始单元格，点这里批量填入（只填成绩，不动状态）",
    ).clicked() {
        let gs = &class_data.grid_state;
        let anchor = gs
            .selection
            .map(|((r, c), _)| (r, c))
            .or(gs.sel_anchor);
        let Some((row0, col0)) = anchor else {
            *status_message = "请先点选起始单元格，再粘贴".to_string();
            return;
        };
        let text = match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(t) => t,
            Err(e) => {
                *status_message = format!("读剪贴板失败：{e}");
                return;
            }
        };
        if text.trim().is_empty() {
            *status_message = "剪贴板是空的".to_string();
            return;
        }

        let sids: Vec<i32> = class_data.students.iter().map(|s| s.id).collect();
        let aids: Vec<i32> = sorted_assignments(class_data).iter().map(|a| a.id).collect();

        // 按行切（兼容 \r\n）、按 \t 切列；列向右偏移、行向下填充，越界部分忽略。
        let rows: Vec<Vec<&str>> = text
            .lines()
            .map(|l| l.trim_end_matches('\r').split('\t').collect())
            .collect();

        // 键与值对齐后一次批量写入（= 一个撤销批次）
        let mut keys: Vec<(i32, i32)> = Vec::new();
        let mut values: Vec<String> = Vec::new();
        for (dr, line) in rows.iter().enumerate() {
            let Some(&sid) = sids.get(row0 + dr) else { break };
            for (dc, cell) in line.iter().enumerate() {
                let Some(&aid) = aids.get(col0 + dc) else { break };
                keys.push((aid, sid));
                values.push(cell.trim().to_string());
            }
        }
        if keys.is_empty() {
            *status_message = "没有可粘贴的内容（检查锚点是否越界）".to_string();
            return;
        }
        let n = batch_edit(class_data, &keys, "粘贴成绩", |s, idx| {
            s.score = if values[idx].is_empty() { None } else { Some(values[idx].clone()) };
            // 与单格录入同一语义：填了分就是交了（见 auto_submitted_when_scored）。
            auto_submitted_when_scored(s);
        });
        *status_message = if n > 0 {
            format!("已粘贴 {n} 个成绩（未保存）")
        } else {
            "粘贴的内容与当前值相同，未改动".to_string()
        };
    }
}

/// 把预警的时间转成易读的本地日期时间（yyyy-MM-dd HH:mm）。
fn format_time(when: &chrono::DateTime<chrono::Utc>) -> String {
    when.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Assignment, Student};

    /// 无头布局回归：表头格与数据格必须**逐列 X 对齐**。
    ///
    /// 复刻 grid_table 的真实写法（含长标题折行的表头、真实 cell 内容），
    /// 跑一帧后断言：同一次作业列的表头 left == 每一行数据格 left。
    /// 守护 egui `allocate_ui_at_rect`"内容溢出计入父光标"的坑（曾导致表头逐列右漂）。
    #[test]
    fn test_header_and_data_columns_stay_aligned() {
        let mut cd = fixture(3, 2);
        let rows = build_student_rows(&cd);
        let assignments: Vec<Assignment> = cd.assignments.clone();
        let _warnings: std::collections::HashMap<i32, Vec<LocalWarning>> =
            std::collections::HashMap::new();

        let hdr_bg = egui::Color32::from_rgb(235, 240, 250);
        let white = egui::Color32::WHITE;

        let mut header_lefts: Vec<f32> = Vec::new();
        let mut row_lefts: Vec<Vec<f32>> = vec![Vec::new(); assignments.len()];

        egui::__run_test_ui(|ui| {
            // ---- 表头行：照抄 grid_table ----
            ui.horizontal(|ui| {
                header_cell(ui, "h_name", NAME_W, hdr_bg, |ui| {
                    ui.strong("姓名");
                });
                header_cell(ui, "h_no", NO_W, hdr_bg, |ui| {
                    ui.strong("学号");
                });
                for a in &assignments {
                    let rect = header_cell(ui, ("h", a.id), COL_W, hdr_bg, |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.strong(egui::RichText::new(&a.date).small());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.menu_button("☰", |_| {});
                                    },
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                exam_type_tag(ui, &a.exam_type);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&a.title).small().weak(),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                    });
                    header_lefts.push(rect.left());
                }
            });
            ui.separator();

            // ---- 数据行：照抄 grid_table（含真实 cell 内容）----
            for (ri, st) in rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    data_cell(ui, ("n", st.student_id), NAME_W, white, |ui| {
                        ui.label(&st.name);
                    });
                    data_cell(ui, ("no", st.student_id), NO_W, white, |ui| {
                        ui.weak(&st.student_no);
                    });
                    for (ci, a) in assignments.iter().enumerate() {
                        let rect = data_cell(
                            ui,
                            ("c", a.id, st.student_id),
                            COL_W,
                            white,
                            |ui| {
                                cell(ui, &mut cd, a, st, None, ri, ci, None, None);
                            },
                        );
                        row_lefts[ci].push(rect.left());
                    }
                });
            }
        });

        // 断言：每次作业列，表头 left 与三行数据格 left 全部一致（±0.6px 容差）
        assert_eq!(
            header_lefts.len(),
            assignments.len(),
            "表头格数量不对"
        );
        for (ci, &hl) in header_lefts.iter().enumerate() {
            for (ri, &dl) in row_lefts[ci].iter().enumerate() {
                assert!(
                    (hl - dl).abs() < 0.6,
                    "第 {ci} 列错位：表头 left={hl:.1}，第 {ri} 行数据格 left={dl:.1}"
                );
            }
        }
    }

    /// 构造一个最小可用的 ClassTabData（纯内存，不碰库）。
    fn fixture(students: usize, assignments: usize) -> ClassTabData {
        let mk_students = || {
            (0..students)
                .map(|i| Student {
                    id: 100 + i as i32,
                    class_id: 1,
                    student_number: format!("2024{:03}", i + 1),
                    name: format!("学生{}", i + 1),
                })
                .collect()
        };
        let mk_assignments = || {
            (0..assignments)
                .map(|i| Assignment {
                    id: 10 + i as i32,
                    date: format!("2026-09-{:02}", i + 1),
                    title: format!("作业{}", i + 1),
                    exam_type: ExamType::Regular,
                })
                .collect()
        };
        ClassTabData {
            class_id: 1,
            students: mk_students(),
            assignments: mk_assignments(),
            matrix: HashMap::new(),
            dirty_matrix: HashMap::new(),
            semester_stats: None,
            show_correction_panel: false,
            show_add_assignment_dialog: false,
            new_assignment_date: String::new(),
            new_assignment_content: String::new(),
            new_assignment_exam_type: ExamType::Regular,
            grid_scroll_x: 0.0,
            score_edits: HashMap::new(),
            show_warning_detail: None,
            grid_state: GridViewState::default(),
        }
    }

    /// 单格编辑：改前不在 dirty → 撤销应**删除** dirty 条目（还原 matrix 原值），
    /// 而不是留一份旧值在未保存区。
    #[test]
    fn test_undo_removes_dirty_entry_created_by_edit() {
        let mut cd = fixture(2, 1);
        let key = (10, 100);
        assert!(commit_cell(&mut cd, key, "改状态", |s| s.status = "已交".into()));
        assert_eq!(cd.dirty_matrix.get(&key).unwrap().status, "已交");

        // 撤销：格子原本不在 dirty 里 → 撤销后 dirty 必须为空
        undo_once(&mut cd, &mut String::new());
        assert!(cd.dirty_matrix.is_empty(), "撤销应删除新建的 dirty 条目");
        assert_eq!(cd.grid_state.redo_stack.len(), 1);
    }

    /// 录了分就等于交了：往「未交/未录」的格子填分数 → 自动置「已交」。
    /// 这是"保存后 (未交, 90)"回归的锁定测试——预警按状态算缺交，状态错了圆点全错。
    #[test]
    fn test_score_entry_auto_submits_unsubmitted_cell() {
        let mut cd = fixture(1, 1);
        let key = (10, 100);
        // 只录分数（不动状态下拉）——老师最常用的路径。
        commit_cell(&mut cd, key, "录入成绩", |s| {
            s.score = Some("90".into());
            auto_submitted_when_scored(s);
        });
        let sub = cd.dirty_matrix.get(&key).unwrap();
        assert_eq!(sub.status, "已交", "未交格子录了分必须自动变已交");
        assert_eq!(sub.score.as_deref(), Some("90"));

        // 空分数（清空成绩）不触发：保持原状态。
        let mut cd2 = fixture(1, 1);
        commit_cell(&mut cd2, key, "录入成绩", |s| {
            s.score = None;
            auto_submitted_when_scored(s);
        });
        assert_ne!(
            cd2.dirty_matrix.get(&key).map(|s| s.status.as_str()),
            Some("已交"),
            "清空分数不得自动置已交"
        );

        // 已是「免做」的格子录分数：尊重老师的选择，不改状态。
        let mut cd3 = fixture(1, 1);
        commit_cell(&mut cd3, key, "标记免做", |s| s.status = "免做".into());
        commit_cell(&mut cd3, key, "录入成绩", |s| {
            s.score = Some("88".into());
            auto_submitted_when_scored(s);
        });
        assert_eq!(cd3.dirty_matrix.get(&key).unwrap().status, "免做");
    }

    /// 改前已有 dirty 条目 → 撤销把那条快照原样写回（不删）。
    #[test]
    fn test_undo_restores_previous_dirty_snapshot() {
        let mut cd = fixture(1, 1);
        let key = (10, 100);
        commit_cell(&mut cd, key, "第一步", |s| s.status = "已交".into());
        commit_cell(&mut cd, key, "第二步", |s| s.status = "补交".into());
        assert_eq!(cd.dirty_matrix.get(&key).unwrap().status, "补交");

        undo_once(&mut cd, &mut String::new());
        assert_eq!(cd.dirty_matrix.get(&key).unwrap().status, "已交");
        undo_once(&mut cd, &mut String::new());
        assert!(cd.dirty_matrix.is_empty());

        // 重做两次，回到"补交"
        redo_once(&mut cd, &mut String::new());
        redo_once(&mut cd, &mut String::new());
        assert_eq!(cd.dirty_matrix.get(&key).unwrap().status, "补交");
    }

    /// 批量编辑 = 一个撤销批次；幂等批量（值没变）不占撤销栈。
    #[test]
    fn test_batch_edit_is_one_undo_batch_and_idempotent() {
        let mut cd = fixture(3, 1);
        let keys: Vec<(i32, i32)> = (0..3).map(|i| (10, 100 + i)).collect();
        let n = batch_edit(&mut cd, &keys, "全班标记已交", |s, _| {
            s.status = "已交".into();
        });
        assert_eq!(n, 3);
        assert_eq!(cd.grid_state.undo_stack.len(), 1, "一次批量 = 一个撤销批次");

        // 再来一次相同批量：值没变 → 不入栈
        let n2 = batch_edit(&mut cd, &keys, "全班标记已交", |s, _| {
            s.status = "已交".into();
        });
        assert_eq!(n2, 0);
        assert_eq!(cd.grid_state.undo_stack.len(), 1);

        // 撤销一次 → 三格全回原状
        undo_once(&mut cd, &mut String::new());
        assert!(cd.dirty_matrix.is_empty());
    }

    /// "未交改为已交"只动未交的格子。
    #[test]
    fn test_unsubmitted_to_submitted_filters() {
        let mut cd = fixture(3, 1);
        let keys: Vec<(i32, i32)> = (0..3).map(|i| (10, 100 + i)).collect();
        batch_edit(&mut cd, &keys, "混排", |s, idx| {
            s.status = if idx == 1 { "未交".into() } else { "已交".into() };
        });
        // 模拟列菜单：先筛未交，再批量置已交
        let targets: Vec<(i32, i32)> = keys
            .iter()
            .filter(|k| cell_of(&cd, **k).map(|s| s.status == "未交").unwrap_or(false))
            .copied()
            .collect();
        assert_eq!(targets, vec![(10, 101)]);
        batch_edit(&mut cd, &targets, "未交改为已交", |s, _| {
            s.status = "已交".into();
        });
        for k in keys {
            assert_eq!(cell_of(&cd, k).unwrap().status, "已交");
        }
    }

    /// 值循环：未知值（"未录"）从列表第一个开始。
    #[test]
    fn test_cycle_value() {
        assert_eq!(cycle_value("未交", &STATUS_CYCLE), "已交");
        assert_eq!(cycle_value("免做", &STATUS_CYCLE), "未交");
        assert_eq!(cycle_value("未录", &STATUS_CYCLE), "未交");
        assert_eq!(cycle_value("待订正", &CORR_CYCLE), "已订正");
    }

    /// 选区判定：Shift 扩出的矩形（含乱序锚点）。
    #[test]
    fn test_in_selection() {
        let sel = Some(((1, 1), (3, 2)));
        assert!(in_selection(&sel, 1, 1));
        assert!(in_selection(&sel, 3, 2));
        assert!(in_selection(&sel, 2, 2));
        assert!(!in_selection(&sel, 0, 1));
        assert!(!in_selection(&sel, 3, 3));
        assert!(!in_selection(&None, 0, 0));
    }

    /// 新操作清空 redo 栈（标准撤销语义）。
    #[test]
    fn test_new_edit_clears_redo_stack() {
        let mut cd = fixture(1, 1);
        let key = (10, 100);
        commit_cell(&mut cd, key, "一", |s| s.status = "已交".into());
        undo_once(&mut cd, &mut String::new());
        assert!(!cd.grid_state.redo_stack.is_empty());
        commit_cell(&mut cd, key, "二", |s| s.status = "补交".into());
        assert!(cd.grid_state.redo_stack.is_empty(), "新操作必须清空重做栈");
    }
}
