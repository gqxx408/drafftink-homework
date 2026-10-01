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
    grade_level: Option<String>, // 等第（优/良/及格/待及格），可为空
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
                let (status, score, grade_level, corr) = match sub {
                    Some(s) => (
                        s.status.clone(),
                        s.score.clone(),
                        s.grade_level.clone(),
                        s.correction_status.clone(),
                    ),
                    None => ("未录".to_string(), None, None, "无需订正".to_string()),
                };
                grades.insert(
                    a.id,
                    GradeCell {
                        status,
                        score,
                        grade_level,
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
    /// 当前选中格子：(student_id, assignment_id)。None = 焦点不在表格上。
    pub focused_cell: Option<(i32, i32)>,
    /// 两态模型：导航（格子选中、无控件激活）vs 编辑（单活动控件激活）。
    pub mode: CellMode,
    /// 活动字段：导航态下 Enter/F2 进入编辑的目标字段（Alt+数字/Alt+左右可切换）。
    pub active_field: CellField,
    /// 选区锚点（矩形起点的行列索引；Shift+点击/方向键从这里扩展）。
    pub sel_anchor: Option<(usize, usize)>,
    /// 选区矩形：((min_row, min_col), (max_row, max_col))。
    pub selection: Option<SelectionRect>,
    /// 撤销栈（最近改动的批次在栈顶）。
    pub undo_stack: Vec<UndoBatch>,
    /// 重做栈（撤销后压入；产生新操作时清空）。
    pub redo_stack: Vec<UndoBatch>,
    /// 下一帧要请求键盘焦点的编辑控件 (sid, aid, field)：进入编辑后由
    /// `cell()` 消费并对编辑控件 `request_focus`（显式 `.id()`，不用焦点链）。
    pub pending_focus: Option<(i32, i32, CellField)>,
    /// 是否“展开全部”手风琴：开启后每个单元格都渲染四行完整控件
    /// （状态/成绩/等第/订正），关闭则只有聚焦格（或本就聚焦的行）展开。
    /// 默认关闭——100 人班级下默认视图只渲染廉价 Label，聚焦格才重。
    pub expand_all: bool,
}

/// 键盘流两态模型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellMode {
    /// 导航态：格子选中、无控件激活——方向键/Tab 移动格子，打字进编辑。
    #[default]
    Navigating,
    /// 编辑态：某字段的单一活动控件激活——按键全部服务编辑，不移动格子。
    Editing(CellField),
}

/// 单元格内的字段（两态模型的活动字段）。
///
/// 顺序即手风琴展开后四行的视觉顺序（上→下）：状态 → 成绩 → 等第 → 订正。
/// `field_step` / `field_by_digit` 的 ORDER 数组也按此顺序，务必保持一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellField {
    /// 提交状态（已交/未交/补交/免做）
    #[default]
    Status,
    /// 成绩（A/B/C 或数字）
    Score,
    /// 等第（优/良/及格/待及格）：与成绩相互独立，可分数自动推导也可老师手填
    GradeLevel,
    /// 订正状态（无需/待订正/已订正/二次订正）
    Correction,
}

impl CellField {
    fn label(self) -> &'static str {
        match self {
            CellField::Status => "提交状态",
            CellField::Score => "成绩",
            CellField::GradeLevel => "等第",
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

/// 反向循环（编辑态下拉 ↑ 用）。
fn cycle_value_rev(cur: &str, list: &[&str]) -> String {
    match list.iter().position(|v| *v == cur) {
        Some(0) => list[list.len() - 1].to_string(),
        Some(p) => list[p - 1].to_string(),
        None => list[0].to_string(),
    }
}

const STATUS_CYCLE: [&str; 4] = ["未交", "已交", "补交", "免做"];
const STATUS_DIGITS: [&str; 4] = ["已交", "未交", "补交", "免做"];
const CORR_CYCLE: [&str; 4] = ["无需订正", "待订正", "已订正", "二次订正"];

/// 选区矩形：((min_row, min_col), (max_row, max_col)) 的类型别名。
pub type SelectionRect = ((usize, usize), (usize, usize));

/// Tab 字段循环（纯函数，可无头测试）：Status → Score → Correction → 右一格 Status。
/// 返回 (新字段, 列位移)；0 = 留在本列，1 = 右移一格，-1 = 左移一格。
/// 按键语义（从 egui 输入翻译而来，与具体按键绑定解耦）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridKey {
    Up,
    Down,
    Left,
    Right,
    Tab,
    BackTab,
    Enter,
    F2,
    Escape,
    Delete,
    Space,
    /// 数字档位 1..=9（1-4 = 提交状态档位；Alt+1/2/3 = 进入对应字段编辑）
    Digit(usize),
    /// 可打印字符（Ctrl 组合键的 Key 翻译，如 Ctrl+A/Z/Y）
    Char(char),
    /// 文本输入事件（可能一帧合并多个字符，如快速敲 "85"）
    Text(String),
}

/// 修饰键（无 egui 依赖的最小子集）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// 按键决策结果：调用方按 variant 执行 UI 动作。
#[derive(Debug, Clone, PartialEq)]
pub enum KeyEffect {
    /// 移动焦点格子（dr, dc）；已做边界检查，越界不会出现
    Move { dr: isize, dc: isize },
    /// Shift+方向：扩展矩形选区
    ExtendSelection { dr: isize, dc: isize },
    /// 进入编辑（字段, 预填文本——直接打字时带上当帧全部字符）
    EnterEdit { field: CellField, prefill: Option<String> },
    /// 直接设置提交状态（1-4 档位）
    SetStatus(&'static str),
    /// 空格循环提交状态
    CycleStatus,
    /// 清空本格三字段（Delete）
    ClearCell,
    /// 全表选中（Ctrl+A）
    SelectAll,
    Undo,
    Redo,
    /// 清除格子焦点与选区（Esc）
    ExitFocus,
    /// 编辑态：提交缓冲并移动（dr, dc），active_field 保持不变
    SubmitMove { dr: isize, dc: isize },
    /// 编辑态（下拉）：↑↓ 在选项间移动——不移动格子、不提交
    CycleOption { delta: isize },
    /// 编辑态：按键已被编辑控件消费（文本输入/光标移动/全选/文本撤销等）
    Consumed,
    /// 编辑态：取消编辑还原原值，回导航态（Esc）
    CancelEdit,
    /// 编辑态：切换活动字段并重进编辑（Alt+←/→/数字）——不离开编辑态，
    /// 否则 Alt+→ 走一步就卡死，永远到不了订正（Bug 2 根因）
    SwitchEdit { field: CellField },
    /// 忽略
    Ignored,
}

/// 字段循环顺序（Alt+←/→ 用）：Status → Score → GradeLevel → Correction → 回绕。
///
/// 用 `rem_euclid(4)` 而非 `%`，保证 Alt+← 在 Status 处也**闭合回绕**（不会卡死）。
fn field_step(field: CellField, delta: isize) -> CellField {
    const ORDER: [CellField; 4] = [
        CellField::Status,
        CellField::Score,
        CellField::GradeLevel,
        CellField::Correction,
    ];
    let i = ORDER.iter().position(|f| *f == field).unwrap_or(0) as isize;
    ORDER[(i + delta).rem_euclid(4) as usize]
}

/// 字段档位（Alt+数字用）：1 = 状态，2 = 成绩，3 = 等第，4 = 订正。
fn field_by_digit(n: usize) -> Option<CellField> {
    [
        CellField::Status,
        CellField::Score,
        CellField::GradeLevel,
        CellField::Correction,
    ]
    .get(n.checked_sub(1)?)
    .copied()
}

/// 按键决策（纯函数，无 egui 依赖）：两态模型的核心。
///
/// - `Navigating`：方向键/Tab 移动格子（Shift+方向扩展选区）；可打印字符进入
///   成绩编辑并预填；空格循环提交状态；1-4 直接设状态；Enter/F2 进入活动字段
///   编辑；Alt+数字/Alt+左右 切换活动字段并进入编辑；Delete 清格；Ctrl+A 全选。
/// - `Editing(field)`：↑↓ 在下拉里移动选项、在输入框里移动光标（均不移动格子）；
///   Enter/Tab = 提交 + 移动且 **active_field 保持不变**；Esc = 取消还原；
///   其余字符/Ctrl+A/Ctrl+Z 全部视为文本编辑，由输入框自己消费。
#[allow(clippy::too_many_arguments)]
fn handle_key(
    mode: &CellMode,
    active_field: CellField,
    key: GridKey,
    mods: KeyMods,
    row: usize,
    col: usize,
    n_rows: usize,
    n_cols: usize,
) -> KeyEffect {
    match mode {
        CellMode::Navigating => navigate_key(key, mods, active_field, row, col, n_rows, n_cols),
        CellMode::Editing(field) => editing_key(*field, key, mods),
    }
}

/// 导航态按键决策。
fn navigate_key(
    key: GridKey,
    mods: KeyMods,
    active_field: CellField,
    row: usize,
    col: usize,
    n_rows: usize,
    n_cols: usize,
) -> KeyEffect {
    // Ctrl 组合优先：A=全选，Z/Y=撤销重做；其余 Ctrl 组合忽略
    if mods.ctrl {
        return match key {
            GridKey::Char('z') if mods.shift => KeyEffect::Redo,
            GridKey::Char('z') => KeyEffect::Undo,
            GridKey::Char('y') => KeyEffect::Redo,
            GridKey::Char('a') => KeyEffect::SelectAll,
            _ => KeyEffect::Ignored,
        };
    }
    // Alt+数字（1/2/3/4）= 进入对应字段编辑；Alt+←/→ = 切换活动字段并进入编辑
    if mods.alt {
        return match key {
            GridKey::Digit(n) => match field_by_digit(n) {
                Some(f) => KeyEffect::EnterEdit { field: f, prefill: None },
                None => KeyEffect::Ignored,
            },
            GridKey::Left => KeyEffect::EnterEdit {
                field: field_step(active_field, -1),
                prefill: None,
            },
            GridKey::Right => KeyEffect::EnterEdit {
                field: field_step(active_field, 1),
                prefill: None,
            },
            _ => KeyEffect::Ignored,
        };
    }
    // 方向键 / Tab（Shift+方向 = 扩展选区）；越界不移动
    let delta = match key {
        GridKey::Up => Some((-1, 0)),
        GridKey::Down => Some((1, 0)),
        GridKey::Left => Some((0, -1)),
        GridKey::Right => Some((0, 1)),
        GridKey::Tab => Some((0, 1)),
        GridKey::BackTab => Some((0, -1)),
        _ => None,
    };
    if let Some((dr, dc)) = delta {
        let (r2, c2) = (row as isize + dr, col as isize + dc);
        if r2 < 0 || c2 < 0 || r2 >= n_rows as isize || c2 >= n_cols as isize {
            return KeyEffect::Ignored;
        }
        return if mods.shift {
            KeyEffect::ExtendSelection { dr, dc }
        } else {
            KeyEffect::Move { dr, dc }
        };
    }
    match key {
        GridKey::Enter | GridKey::F2 => KeyEffect::EnterEdit { field: active_field, prefill: None },
        GridKey::Space => KeyEffect::CycleStatus,
        GridKey::Digit(n) if (1..=4).contains(&n) => KeyEffect::SetStatus(STATUS_DIGITS[n - 1]),
        // 5-9 兜底：某些后端不发 Text 事件时数字也能进成绩编辑
        GridKey::Digit(n) if (5..=9).contains(&n) => KeyEffect::EnterEdit {
            field: CellField::Score,
            prefill: Some(char::from_digit(n as u32, 10).unwrap_or('0').to_string()),
        },
        // 直接打字：仅纯数字进成绩编辑（egui 快速敲字会合并成一帧一个 Text 事件）。
        // 限定数字而非 is_ascii_graphic：成绩只能是数字；字母/拼音/符号/中文都没有意义，
        // 且会触发 IME 拼音被当成字面量预填的「拼音重复」问题——已由 handle_grid_keys
        // 收集端先行拦截，这里再收紧一层做双保险。
        GridKey::Text(s) if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) => {
            KeyEffect::EnterEdit { field: CellField::Score, prefill: Some(s) }
        }
        GridKey::Delete => KeyEffect::ClearCell,
        GridKey::Escape => KeyEffect::ExitFocus,
        _ => KeyEffect::Ignored,
    }
}

/// 编辑态按键决策：方向键/Enter/Tab 全部服务编辑，绝不移动格子（除非提交伴随移动）。
fn editing_key(field: CellField, key: GridKey, mods: KeyMods) -> KeyEffect {
    match key {
        GridKey::Escape => KeyEffect::CancelEdit,
        // Alt+←/→/数字：编辑态内直接切换活动字段（循环闭合，不经过导航态）
        GridKey::Left if mods.alt => KeyEffect::SwitchEdit { field: field_step(field, -1) },
        GridKey::Right if mods.alt => KeyEffect::SwitchEdit { field: field_step(field, 1) },
        GridKey::Digit(n) if mods.alt => match field_by_digit(n) {
            Some(f) => KeyEffect::SwitchEdit { field: f },
            None => KeyEffect::Consumed,
        },
        GridKey::Enter => KeyEffect::SubmitMove { dr: 1, dc: 0 },
        GridKey::Tab if !mods.shift => KeyEffect::SubmitMove { dr: 0, dc: 1 },
        GridKey::Tab => KeyEffect::SubmitMove { dr: 0, dc: -1 },
        GridKey::BackTab => KeyEffect::SubmitMove { dr: 0, dc: -1 },
        // ↑↓：下拉 = 移动选项；输入框 = 光标移动——均不移动格子
        GridKey::Up => {
            if matches!(field, CellField::Status | CellField::Correction) {
                KeyEffect::CycleOption { delta: -1 }
            } else {
                KeyEffect::Consumed
            }
        }
        GridKey::Down => {
            if matches!(field, CellField::Status | CellField::Correction) {
                KeyEffect::CycleOption { delta: 1 }
            } else {
                KeyEffect::Consumed
            }
        }
        // ←→ 光标、字符输入、空格、Delete、Ctrl+A/Ctrl+Z（文本全选/撤销）：
        // 全部是文本编辑语义，由输入框自己消费
        GridKey::Left | GridKey::Right => KeyEffect::Consumed,
        GridKey::Char(_) | GridKey::Text(_) | GridKey::Digit(_) | GridKey::Space
        | GridKey::Delete => KeyEffect::Consumed,
        GridKey::F2 => KeyEffect::Ignored,
    }
}

/// 编辑缓冲的初始值：未保存区优先，其次数据库行，最后按字段给默认。
fn current_field_value(cd: &ClassTabData, key: (i32, i32), field: CellField) -> String {
    let sub = cell_of(cd, key);
    match field {
        CellField::Score => sub.and_then(|s| s.score.clone()).unwrap_or_default(),
        CellField::Status => sub.map(|s| s.status.clone()).unwrap_or_else(|| "未录".into()),
        CellField::GradeLevel => {
            sub.and_then(|s| s.grade_level.clone()).unwrap_or_default()
        }
        CellField::Correction => sub
            .map(|s| s.correction_status.clone())
            .unwrap_or_else(|| "无需订正".into()),
    }
}

/// 编辑态提交：把缓冲写进未保存区（与基线不同才写），然后把焦点移到目标格。
/// active_field / 编辑态保持不变——"85 Enter 92 Enter" 连续打分流水线的前提。
/// `target_*` 为 None（到头了）时原地不动，仍保持编辑态。
fn submit_and_move(
    cd: &mut ClassTabData,
    key: (i32, i32),
    field: CellField,
    target_cell: Option<(i32, i32)>,
    target_pos: Option<(usize, usize)>,
) {
    let buf_key = (key.1, key.0, field); // 统一键序：(学号, 作业号, 字段)
    let buf = cd.edit_bufs.get(&buf_key).cloned().unwrap_or_default();
    let baseline = current_field_value(cd, key, field);
    if buf != baseline {
        let b = buf.clone();
        // 阈值先拷出来：提交闭包会长期借用 cd，不能再从闭包里读 cd.grade_thresholds
        let th = cd.grade_thresholds;
        commit_cell(cd, key, "键盘流编辑", |sub| match field {
            CellField::Score => {
                sub.score = if b.is_empty() { None } else { Some(b) };
                auto_submitted_when_scored(sub);
                // 录分数时按配置阈值自动推导等第——仅当当前等第为空，
                // 绝不覆盖老师手填值（哪怕老师填的跟推导不一致）。
                if sub.grade_level.is_none() {
                    sub.grade_level = derive_grade_from_score(sub.score.as_deref(), &th);
                }
            }
            CellField::GradeLevel => {
                sub.grade_level = if b.is_empty() { None } else { Some(b) };
            }
            CellField::Status => sub.status = b,
            CellField::Correction => sub.correction_status = b,
        });
    }
    cd.edit_bufs.remove(&buf_key); // 该字段的缓冲用完即弃
    if let (Some(cell), Some(pos)) = (target_cell, target_pos) {
        cd.grid_state.focused_cell = Some(cell);
        cd.grid_state.sel_anchor = Some(pos);
        cd.grid_state.pending_focus = Some((cell.0, cell.1, field));
        cd.grid_state.mode = CellMode::Editing(field);
        // 预填新格同字段缓冲（基线），避免空框；仅当该字段缓冲尚不存在才填
        let cur = current_field_value(cd, (cell.1, cell.0), field);
        cd.edit_bufs.entry((cell.0, cell.1, field)).or_insert(cur);
    }
}

/// 选区矩形是否覆盖 (r, c)。
fn in_selection(sel: &Option<SelectionRect>, r: usize, c: usize) -> bool {
    match sel {
        Some(((r0, c0), (r1, c1))) => r >= *r0 && r <= *r1 && c >= *c0 && c <= *c1,
        None => false,
    }
}

/// 数字键位 1-4 → egui 按键。
fn num_key(n: usize) -> egui::Key {
    match n {
        1 => egui::Key::Num1,
        2 => egui::Key::Num2,
        3 => egui::Key::Num3,
        _ => egui::Key::Num4,
    }
}

/// 键盘流唯一入口：导航态与编辑态的按键**都在这里统一处理**（两态模型）。
///
/// 每帧在渲染前调用一次——`cell()` 只负责按状态渲染控件，不再处理任何按键。
/// 这样彻底避免了旧版「在每格预渲染里处理 Enter/Tab」导致的同帧多格竞态
/// （连跳两格 / 被提前消费），也正是修复 "Tab 跳不进输入框 / 方向键被抢" 的根治点。
fn handle_grid_keys(ctx: &egui::Context, cd: &mut ClassTabData, status_message: &mut String) {
    let sids: Vec<i32> = cd.students.iter().map(|s| s.id).collect();
    let aids: Vec<i32> = sorted_assignments(cd).iter().map(|a| a.id).collect();
    let (nr, nc) = (sids.len(), aids.len());
    if nr == 0 || nc == 0 {
        return;
    }

    // 下拉弹窗展开：按键归弹窗自身处理（↑↓/Enter 在弹窗内移动/确认）。
    if ctx.memory(|m| m.any_popup_open()) {
        return;
    }

    // 无格子焦点：仅撤销/重做仍可用
    let Some((sid, aid)) = cd.grid_state.focused_cell else {
        ctx.input_mut(|i| {
            let ctrl = i.modifiers.ctrl;
            if ctrl && i.key_pressed(egui::Key::Z) {
                if i.modifiers.shift {
                    redo_once(cd, status_message);
                } else {
                    undo_once(cd, status_message);
                }
            }
            if ctrl && i.key_pressed(egui::Key::Y) {
                redo_once(cd, status_message);
            }
        });
        return;
    };
    let Some(ri) = sids.iter().position(|&x| x == sid) else {
        return;
    };
    let Some(ci) = aids.iter().position(|&x| x == aid) else {
        return;
    };

    // 翻译 egui 输入 → GridKey（每帧只取第一个命中的键；修饰键走 RawInput.modifiers）
    let (key, mods) = ctx.input_mut(|i| {
        let mods = KeyMods {
            ctrl: i.modifiers.ctrl,
            shift: i.modifiers.shift,
            alt: i.modifiers.alt,
        };
        // 优先级 1：只拦 1-4（状态档位）。⚠️ 5-9/0 必须放行给文本事件——
        // 此前把 5-9 也翻成 Digit 却没人接，敲 "85" 全被吞，成绩永远进不了编辑。
        for n in 1..=4usize {
            if i.key_pressed(num_key(n)) {
                return (Some(GridKey::Digit(n)), mods);
            }
        }
        // 优先级 2：功能键与方向键
        let funcs = [
            (egui::Key::Enter, GridKey::Enter),
            (egui::Key::F2, GridKey::F2),
            (egui::Key::Escape, GridKey::Escape),
            (egui::Key::Delete, GridKey::Delete),
            (egui::Key::Space, GridKey::Space),
            (egui::Key::ArrowUp, GridKey::Up),
            (egui::Key::ArrowDown, GridKey::Down),
            (egui::Key::ArrowLeft, GridKey::Left),
            (egui::Key::ArrowRight, GridKey::Right),
            (
                egui::Key::Tab,
                if mods.shift { GridKey::BackTab } else { GridKey::Tab },
            ),
        ];
        if let Some((_, gk)) = funcs.into_iter().find(|(k, _)| i.key_pressed(*k)) {
            return (Some(gk), mods);
        }
        // 优先级 3：Ctrl 组合（A/Z/Y；普通字母走下面的文本事件）
        if mods.ctrl {
            for (k, gk) in [
                (egui::Key::A, GridKey::Char('a')),
                (egui::Key::Z, GridKey::Char('z')),
                (egui::Key::Y, GridKey::Char('y')),
            ] {
                if i.key_pressed(k) {
                    return (Some(gk), mods);
                }
            }
            return (None, mods);
        }
        // 优先级 4：可打印字符（收集当帧全部文本事件——快速敲字会合并进同一帧）
        //
        // ⚠️ IME 安全护栏（修复「输入法切换词时拼音不断重复」）：
        // 本帧一旦出现任意 IME 合成事件（启用/预编辑/提交/禁用），说明老师正在用中文
        // 输入法，此时自定义键盘流必须整体让位——所有按键都交给「当前已聚焦的 TextEdit」
        // 独占处理。否则拼音/候选会被当成字面量捕获并预填进成绩格，与 TextEdit 自身的
        // IME 处理叠加，造成「拼音不断重复」（并会串到同视图内其它 TextEdit）。
        if i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))) {
            return (None, mods);
        }
        let typed: String = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        // 仅允许纯数字进入成绩编辑预填：成绩本就是数字；
        // 放宽成 is_ascii_graphic 会让 IME 拼音字母在未聚焦文本框时被捕获并预填成绩，
        // 正是「拼音重复」的根因。字母/符号/中文一律忽略（进编辑态后用 TextEdit 正常输入）。
        let typed: String = typed.chars().filter(|c| c.is_ascii_digit()).collect();
        if !typed.is_empty() {
            return (Some(GridKey::Text(typed)), mods);
        }
        (None, mods)
    });
    let Some(key) = key else { return };

    // 两态分支：导航态走导航决策，编辑态走编辑决策。
    // 两者共用同一套翻译与纯函数，区别只在「效果如何落地」。
    match &cd.grid_state.mode {
        CellMode::Navigating => {
            let effect = handle_key(
                &CellMode::Navigating,
                cd.grid_state.active_field,
                key,
                mods,
                ri,
                ci,
                nr,
                nc,
            );
            apply_nav_effect(cd, effect, (sid, aid), (ri, ci), &sids, &aids, status_message);
        }
        CellMode::Editing(field) => {
            let effect = handle_key(
                &CellMode::Editing(*field),
                *field,
                key,
                mods,
                ri,
                ci,
                nr,
                nc,
            );
            apply_edit_effect(ctx, cd, effect, (sid, aid), (ri, ci), &sids, &aids);
        }
    }
}

/// 执行导航态决策（[`handle_key`] 的 Navigating 分支）。
fn apply_nav_effect(
    cd: &mut ClassTabData,
    effect: KeyEffect,
    cell: (i32, i32),
    pos: (usize, usize),
    sids: &[i32],
    aids: &[i32],
    status_message: &mut String,
) {
    let (sid, aid) = cell;
    let (row, col) = pos;
    let (nr, nc) = (sids.len(), aids.len());
    // 不长期持有 &mut cd.grid_state——EnterEdit 分支要读 cd（current_field_value），
    // NLL 下长借用会把整个 match 区间占住。一律随用随还。
    match effect {
        KeyEffect::Move { dr, dc } => {
            let (r2, c2) = ((row as isize + dr) as usize, (col as isize + dc) as usize);
            cd.grid_state.focused_cell = Some((sids[r2], aids[c2]));
            cd.grid_state.sel_anchor = Some((r2, c2));
            cd.grid_state.selection = None;
        }
        KeyEffect::ExtendSelection { dr, dc } => {
            let (r2, c2) = ((row as isize + dr) as usize, (col as isize + dc) as usize);
            let a = cd.grid_state.sel_anchor.unwrap_or(pos);
            cd.grid_state.selection = Some((
                (a.0.min(r2), a.1.min(c2)),
                (a.0.max(r2), a.1.max(c2)),
            ));
        }
        KeyEffect::EnterEdit { field, prefill } => {
            let cur = current_field_value(cd, (aid, sid), field);
            let buf = prefill.map(|c| c.to_string()).unwrap_or(cur);
            cd.edit_bufs.insert((sid, aid, field), buf);
            cd.grid_state.mode = CellMode::Editing(field);
            cd.grid_state.active_field = field;
            cd.grid_state.pending_focus = Some((sid, aid, field));
            *status_message = format!("编辑中：{}", field.label());
        }
        KeyEffect::SetStatus(v) => {
            let n = batch_edit(cd, &[(aid, sid)], "键盘标记状态", |s, _| s.status = v.to_string());
            *status_message = format!("已标记 {n} 个单元格（未保存）");
        }
        KeyEffect::CycleStatus => {
            let cur = cell_of(cd, (aid, sid))
                .map(|s| s.status.clone())
                .unwrap_or_default();
            let v = cycle_value(&cur, &STATUS_CYCLE);
            let n = batch_edit(cd, &[(aid, sid)], "键盘循环状态", |s, _| s.status = v.clone());
            *status_message = format!("已标记 {n} 个单元格（未保存）");
        }
        KeyEffect::ClearCell => {
            batch_edit(cd, &[(aid, sid)], "清空本格", |s, _| {
                s.status = "未录".to_string();
                s.score = None;
                s.grade_level = None;
                s.correction_status = "无需订正".to_string();
            });
            *status_message = "已清空本格（未保存）".to_string();
        }
        KeyEffect::SelectAll => {
            cd.grid_state.sel_anchor = Some((0, 0));
            cd.grid_state.selection = Some(((0, 0), (nr - 1, nc - 1)));
            *status_message = format!("已选 {nr}×{nc} 个单元格");
        }
        KeyEffect::Undo => undo_once(cd, status_message),
        KeyEffect::Redo => redo_once(cd, status_message),
        KeyEffect::ExitFocus => {
            cd.grid_state.focused_cell = None;
            cd.grid_state.selection = None;
            cd.grid_state.sel_anchor = None;
        }
        // 编辑态效果不会出现在导航态；忽略即无事发生
        _ => {}
    }
}

/// 执行编辑态决策（[`handle_key`] 的 Editing 分支）。
///
/// 设计要点：编辑态按键**只在 handle_grid_keys 里统一处理一次**（每帧一次），
/// 不在 cell() 每格预渲染里处理——后者会因同帧多格渲染顺序导致 Enter 竞态
/// （第一次 Enter 能捕获，焦点移到下一格后同一帧内下一格又读到同一个 Enter
/// 形成连跳，或反之被提前消费）。cell() 只负责按状态渲染控件。
fn apply_edit_effect(
    ctx: &egui::Context,
    cd: &mut ClassTabData,
    effect: KeyEffect,
    cell: (i32, i32),
    pos: (usize, usize),
    sids: &[i32],
    aids: &[i32],
) {
    let (sid, aid) = cell;
    let (row, col) = pos;
    let (nr, nc) = (sids.len(), aids.len());
    let field = match &cd.grid_state.mode {
        CellMode::Editing(f) => *f,
        CellMode::Navigating => return,
    };
    match effect {
        // 提交缓冲 + 移动（Enter=下移 / Tab=右移 / Shift+Tab=左移），active_field 不变
        KeyEffect::SubmitMove { dr, dc } => {
            let (r2, c2) = ((row as isize + dr) as usize, (col as isize + dc) as usize);
            let (t_cell, t_pos) = if r2 < nr && c2 < nc {
                (Some((sids[r2], aids[c2])), Some((r2, c2)))
            } else {
                (None, None)
            };
            let moved = t_cell.is_some();
            submit_and_move(cd, (aid, sid), field, t_cell, t_pos);
            // 越界（末行/末列）：提交已发生但焦点不能移动——原地保持编辑态，
            // 缓冲回填为已提交值（避免空框把刚录入的内容显成空白）。
            if !moved {
                let committed = current_field_value(cd, (aid, sid), field);
                cd.edit_bufs.entry((sid, aid, field)).or_insert(committed);
            }
        }
        // Esc：取消编辑还原原值（丢弃缓冲），回导航态
        KeyEffect::CancelEdit => {
            cd.edit_bufs.remove(&(sid, aid, field));
            cd.grid_state.mode = CellMode::Navigating;
            cd.grid_state.pending_focus = None;
        }
        // Alt+←/→/数字：编辑态内直接切换活动字段（循环闭合）
        KeyEffect::SwitchEdit { field: nf } => {
            let cur = current_field_value(cd, (aid, sid), nf);
            cd.edit_bufs.entry((sid, aid, nf)).or_insert(cur);
            cd.grid_state.mode = CellMode::Editing(nf);
            cd.grid_state.active_field = nf;
            cd.grid_state.pending_focus = Some((sid, aid, nf));
        }
        // 下拉字段的 ↑↓：在选项间移动缓冲（不移动格子、不提交，待 Enter/Tab 确认）
        KeyEffect::CycleOption { delta } => {
            let list: &[&str] = match field {
                CellField::Status => &STATUS_CYCLE,
                _ => &CORR_CYCLE,
            };
            let buf_key = (sid, aid, field);
            let buf = cd
                .edit_bufs
                .get(&buf_key)
                .cloned()
                .unwrap_or_else(|| current_field_value(cd, (aid, sid), field));
            let v = if delta < 0 {
                cycle_value_rev(&buf, list)
            } else {
                cycle_value(&buf, list)
            };
            cd.edit_bufs.insert(buf_key, v);
        }
        // 以下为「交给编辑控件自己消费」的键，这里不做任何事：
        // Consumed（文本输入 / 光标 / Ctrl+A / Ctrl+Z 等）、Ignored（F2 等）
        _ => {}
    }
    // 消费编辑态「拥有」的键，避免底层 TextEdit / ComboBox 再对同一事件反应：
    // 文本框的光标键（←→/↑↓ in Score）与文本输入（Char/Text）不在此消费，
    // 交由控件自然处理。只有 SubmitMove/CancelEdit/CycleOption/SwitchEdit 对应的
    // 键需要消费。
    match effect {
        KeyEffect::SubmitMove { .. } => {
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
                i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab);
            });
        }
        KeyEffect::CancelEdit => {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        KeyEffect::CycleOption { delta } => {
            ctx.input_mut(|i| {
                if delta < 0 {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                } else {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                }
            });
        }
        _ => {}
    }
}

/// 状态栏提示：导航态/编辑态 · 当前格子与字段（两态模型的可视化）。
fn focus_hint(cd: &ClassTabData) -> String {
    let gs = &cd.grid_state;
    if let Some((sid, aid)) = gs.focused_cell {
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
        return match gs.mode {
            CellMode::Editing(f) => {
                format!("编辑态 · {name} / {date} · {}", f.label())
            }
            CellMode::Navigating => {
                format!("导航态 · {name} / {date} · 字段：{}", gs.active_field.label())
            }
        };
    }
    if let Some(((r0, c0), (r1, c1))) = gs.selection {
        return format!("已选 {}×{} 个单元格", r1 - r0 + 1, c1 - c0 + 1);
    }
    String::new()
}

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
            ui.toggle_value(&mut class_data.grid_state.expand_all, "📂 展开全部");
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
/// 手风琴展开时单格高度：四行字段 × ~24pt + 内边距（≥22pt/行，整格≈100pt）。
const EXPANDED_ROW_H: f32 = 104.0;
/// 手风琴展开后四行的字段顺序（上→下），必须与 `cell()` 渲染顺序、`field_step`
/// 的 ORDER、**以及** `grid_table` 点击分段命中（按 y 落点取第几行）三者完全一致。
const FIELD_ORDER: [CellField; 4] = [
    CellField::Status,
    CellField::Score,
    CellField::GradeLevel,
    CellField::Correction,
];

/// 格子背景专用 sense：可点击但**不参与 egui 键盘焦点**。
///
/// 若用 `Sense::click()`（focusable=true），点击格子时 egui 会把键盘焦点给背景块，
/// 此后 `handle_grid_keys` 的 `widget_focused` 守卫永远短路——Tab/Enter 等键盘流全灭。
/// 键盘焦点只属于状态/成绩/订正三个真控件（见 `cell`）。
const CELL_BG_SENSE: egui::Sense = egui::Sense {
    click: true,
    drag: false,
    focusable: false,
};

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
                        CELL_BG_SENSE,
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
                // 本行是否展开：聚焦格所在行，或全局 expand_all
                let row_expanded = class_data.grid_state.expand_all
                    || class_data
                        .grid_state
                        .focused_cell
                        .map(|(s, _)| s)
                        == Some(st.student_id);
                let cell_h = if row_expanded { EXPANDED_ROW_H } else { ROW_H };
                ui.horizontal(|ui| {
                    // 左侧姓名列：学生姓名 + 预警圆点（点击展开详情）
                    data_cell(ui, ("name", st.student_id), NAME_W, cell_h, bg, |ui| {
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
                    data_cell(ui, ("no", st.student_id), NO_W, cell_h, bg, |ui| {
                        ui.add_space(4.0);
                        ui.weak(&st.student_no);
                    });
                    // 作业列：未展开=紧凑摘要；展开=四行控件
                    for (col_idx, a) in assignments.iter().enumerate() {
                        let cell_focused =
                            class_data.grid_state.focused_cell == Some((st.student_id, a.id));
                        let rect = data_cell(ui, ("cell", a.id, st.student_id), COL_W, cell_h, bg, |ui| {
                            cell(ui, class_data, a, st, row_idx, col_idx);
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
                        // 点击：聚焦 / Shift+点击扩展选区；右键：批量菜单。
                        // 展开的格子按点击 y 落在四行的第几行 → 进入对应字段编辑
                        // （分段命中，遵循 egui 三处坑：外层非焦点 CELL_BG_SENSE 吃点击，
                        //  不另挂交互，避免和真控件抢焦点）。
                        let resp = ui.interact(
                            rect,
                            egui::Id::new(("cellbg", a.id, st.student_id)),
                            CELL_BG_SENSE,
                        );
                        if resp.clicked() {
                            let shift = ui.input(|i| i.modifiers.shift);
                            let gs = &mut class_data.grid_state;
                            if shift {
                                let anchor = gs.sel_anchor.unwrap_or((row_idx, col_idx));
                                gs.selection = Some((
                                    (anchor.0.min(row_idx), anchor.1.min(col_idx)),
                                    (anchor.0.max(row_idx), anchor.1.max(col_idx)),
                                ));
                                // 选区时把焦点钉在锚点格，Esc/单击才清
                            } else {
                                let expanded =
                                    gs.expand_all || gs.focused_cell == Some((st.student_id, a.id));
                                if expanded {
                                    // 手风琴分段命中：点击 y 落在第几行 → 第几个字段
                                    let pos = resp.hover_pos().unwrap_or(rect.center());
                                    let band = (((pos.y - rect.top()) / (rect.height() / 4.0))
                                        as usize)
                                        .clamp(0, 3);
                                    let field = FIELD_ORDER[band];
                                    gs.focused_cell = Some((st.student_id, a.id));
                                    gs.mode = CellMode::Editing(field);
                                    gs.active_field = field;
                                    gs.pending_focus = Some((st.student_id, a.id, field));
                                    gs.selection = None;
                                    gs.sel_anchor = Some((row_idx, col_idx));
                                } else {
                                    // 点击 = 选中格子（导航态），活动字段默认回到状态
                                    gs.selection = None;
                                    gs.sel_anchor = Some((row_idx, col_idx));
                                    gs.focused_cell = Some((st.student_id, a.id));
                                    gs.mode = CellMode::Navigating;
                                    gs.active_field = CellField::Status;
                                }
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
///
/// `height`：手风琴展开时聚焦行（或 expand_all）会传 `EXPANDED_ROW_H`，
/// 普通行传 `ROW_H`——整行高度由最宽的子格决定，所以同一行的姓名/学号/各作业
/// 格必须传同一个 `height`，否则会错位。
fn data_cell(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    width: f32,
    height: f32,
    bg: egui::Color32,
    add_content: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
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

/// 一个格子 = 一个学生 × 一次作业（两态模型 + 手风琴）。
///
/// **cell() 只负责渲染**，所有按键仍在 `handle_grid_keys` 统一处理（每帧一次），
/// 这里不处理任何按键。与旧版的区别：
///
/// - **未展开（默认）**：渲染一行紧凑摘要 `状态 · 分数 · 等第 · 订正`（廉价 Label，
///   100 人班级整屏只画文字，性能无忧）。
/// - **展开（聚焦格，或 `expand_all`）**：纵向渲染四行完整控件——状态 / 成绩 /
///   等第 / 订正，每行 56pt 右对齐灰标签 + 撑满控件 @13pt。其中**活动字段**渲染
///   真可编辑控件（`.id` + 同帧 `request_focus`），其余三行渲染静态值（点击进入
///   编辑由 `grid_table` 的分段命中负责）。
///
/// 焦点策略（遵循 egui 三处坑）：成绩/等第是 `TextEdit` 需要真焦点，用显式
/// `.id(edit_id)` + `request_focus`（绝不用 `.id_source` 走 `make_persistent_id`
/// 产生幻影 id）；两个下拉不需要 egui 焦点（↑↓/Enter/Tab 全在应用层处理）。
fn cell(
    ui: &mut egui::Ui,
    class_data: &mut ClassTabData,
    assignment: &Assignment,
    row: &StudentRow,
    _row_idx: usize,
    _col_idx: usize,
) {
    let key = (assignment.id, row.student_id);

    // 这几个值是 Copy 的，先算出来避免后面 frame.show 闭包长借 class_data。
    let is_focused = class_data.grid_state.focused_cell == Some((row.student_id, assignment.id));
    let expanded = class_data.grid_state.expand_all || is_focused;
    let editing_field: Option<CellField> = if is_focused {
        match class_data.grid_state.mode {
            CellMode::Editing(f) => Some(f),
            _ => None,
        }
    } else {
        None
    };

    // 基线（未保存区优先，其次数据库行）
    let gc = row.grades.get(&assignment.id);
    let status = gc
        .map(|g| g.status.clone())
        .unwrap_or_else(|| "未录".to_string());
    let score = gc.and_then(|g| g.score.clone());
    let grade = gc.and_then(|g| g.grade_level.clone());
    let corr = gc
        .map(|g| g.correction_status.clone())
        .unwrap_or_else(|| "无需订正".to_string());

    let score_disp = score.as_deref().unwrap_or("—");
    let grade_disp = grade.as_deref().unwrap_or("—");

    // 背景色：订正状态 + 逾期天数一起决定
    let bg = correction_color(&corr, overdue_days(&assignment.date));

    let mut frame = egui::Frame::none()
        .rounding(egui::Rounding::same(5.0))
        .inner_margin(egui::Margin::symmetric(4.0, 3.0));
    if let Some(color) = bg {
        frame = frame.fill(color);
    }

    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 3.0);
        if expanded {
            // 手风琴四行：活动字段是真控件，其余是静态值（点击进编辑由 grid_table 分段命中）
            render_field_row(ui, class_data, key, CellField::Status, &status, editing_field);
            render_field_row(ui, class_data, key, CellField::Score, score_disp, editing_field);
            render_field_row(ui, class_data, key, CellField::GradeLevel, grade_disp, editing_field);
            render_field_row(ui, class_data, key, CellField::Correction, &corr, editing_field);
        } else {
            // 紧凑摘要：状态 · 分数 · 等第 · 订正
            let summary = format!("{status} · {score_disp} · {grade_disp} · {corr}");
            ui.add_space(4.0);
            ui.label(egui::RichText::new(summary).small());
        }
    });
}

/// 手风琴展开后的单行（状态 / 成绩 / 等第 / 订正）。
///
/// - `active` 为真：渲染该字段的可编辑控件（`.id` + 同帧 `request_focus`），
///   其余不抢焦点。
/// - `active` 为假：渲染静态值文字（点击进编辑交给 `grid_table` 的点击分段命中，
///   这里不挂自己的交互，避免和外层 `CELL_BG_SENSE` 点击撞车）。
#[allow(clippy::too_many_arguments)]
fn render_field_row(
    ui: &mut egui::Ui,
    class_data: &mut ClassTabData,
    key: (i32, i32), // (assignment_id, student_id)
    field: CellField,
    value_disp: &str,
    editing_field: Option<CellField>,
) {
    let (aid, sid) = key;
    let active = editing_field == Some(field);
    ui.horizontal(|ui| {
        // 56pt 右对齐灰标签（11pt）：用固定宽度的子布局承载，不挤占控件宽度
        ui.allocate_ui_with_layout(
            egui::vec2(56.0, ui.available_height()),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(field.label()).weak().size(11.0));
            },
        );
        if active {
            match field {
                CellField::Score | CellField::GradeLevel => {
                    let edit_id = egui::Id::new(("cell_edit", sid, aid, field));
                    let mut buf = class_data
                        .edit_bufs
                        .get(&(sid, aid, field))
                        .cloned()
                        .unwrap_or_default();
                    let hint = if field == CellField::Score { "分数" } else { "等第" };
                    ui.add(
                        egui::TextEdit::singleline(&mut buf)
                            .id(edit_id)
                            .hint_text(hint)
                            .font(egui::FontId::proportional(13.0)),
                    );
                    if class_data.grid_state.pending_focus == Some((sid, aid, field)) {
                        ui.memory_mut(|m| m.request_focus(edit_id));
                        class_data.grid_state.pending_focus = None;
                    }
                    class_data.edit_bufs.insert((sid, aid, field), buf);
                }
                CellField::Status => {
                    let mut buf = class_data
                        .edit_bufs
                        .get(&(sid, aid, field))
                        .cloned()
                        .unwrap_or_default();
                    let mut picked: Option<String> = None;
                    egui::ComboBox::from_id_source(("cell_combo", sid, aid))
                        .width(ui.available_width().max(48.0))
                        .selected_text(&buf)
                        .show_ui(ui, |ui| {
                            for opt in ["已交", "未交", "补交", "免做", "未录"] {
                                if ui
                                    .selectable_value(&mut buf, opt.to_string(), opt)
                                    .changed()
                                {
                                    picked = Some(opt.to_string());
                                }
                            }
                        });
                    // 鼠标从弹窗里选了值：立即提交（键盘走 Enter/Tab 提交路径）
                    if let Some(v) = picked {
                        let v2 = v.clone();
                        commit_cell(class_data, key, "下拉选择状态", |sub| sub.status = v2);
                        buf = v;
                    }
                    class_data.edit_bufs.insert((sid, aid, field), buf);
                }
                CellField::Correction => {
                    let mut buf = class_data
                        .edit_bufs
                        .get(&(sid, aid, field))
                        .cloned()
                        .unwrap_or_default();
                    let mut picked: Option<String> = None;
                    egui::ComboBox::from_id_source(("cell_combo_c", sid, aid))
                        .width(ui.available_width().max(48.0))
                        .selected_text(&buf)
                        .show_ui(ui, |ui| {
                            for opt in ["无需订正", "待订正", "已订正", "二次订正"] {
                                if ui
                                    .selectable_value(&mut buf, opt.to_string(), opt)
                                    .changed()
                                {
                                    picked = Some(opt.to_string());
                                }
                            }
                        });
                    if let Some(v) = picked {
                        let v2 = v.clone();
                        commit_cell(class_data, key, "下拉选择订正", |sub| {
                            sub.correction_status = v2
                        });
                        buf = v;
                    }
                    class_data.edit_bufs.insert((sid, aid, field), buf);
                }
            }
        } else {
            // 静态值：13pt 文字，点击进编辑由 grid_table 分段命中统一处理
            ui.label(egui::RichText::new(value_disp).size(13.0));
        }
    });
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
        grade_level: None,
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
                grade_level: to_optional(sub.grade_level.clone()),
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
            class_data.edit_bufs.clear(); // 编辑缓冲一并清掉，下一帧按回写后的值重新初始化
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

/// 百分制分数 → 等第文字（优/良/及格/待及格），按配置阈值划分。
///
/// 返回 `None` 的情形：分数为空、或分数不是可解析的数字（例如老师直接把
/// 等级当成绩录进 `score` 字段）。此时不推导，等第保持空由老师手填。
fn derive_grade_from_score(score: Option<&str>, t: &crate::config::GradeThresholds) -> Option<String> {
    let s = score?;
    let v: f32 = s.trim().parse().ok()?;
    Some(if v >= t.excellent {
        "优".to_string()
    } else if v >= t.good {
        "良".to_string()
    } else if v >= t.pass {
        "及格".to_string()
    } else {
        "待及格".to_string()
    })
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
        .allocate_response(egui::vec2(12.0, 12.0), CELL_BG_SENSE)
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
            let th = cd.grade_thresholds; // 闭包里不能再借 cd，先拷出来
            batch_edit(cd, &keys, label, |s, _| {
                s.status = st.clone();
                s.score = sc.clone();
                s.correction_status = co.clone();
                // 等第按阈值推导（仅当目标为空；源等第不覆盖——保持老师手填优先）
                if s.grade_level.is_none() {
                    s.grade_level = derive_grade_from_score(s.score.as_deref(), &th);
                }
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
        let th = class_data.grade_thresholds; // 闭包里不能再借 cd，先拷出来
        let n = batch_edit(class_data, &keys, "粘贴成绩", |s, idx| {
            s.score = if values[idx].is_empty() { None } else { Some(values[idx].clone()) };
            // 与单格录入同一语义：填了分就是交了（见 auto_submitted_when_scored）。
            auto_submitted_when_scored(s);
            // 同样按阈值自动推导等第（仅当当前为空，不覆盖手填值）
            if s.grade_level.is_none() {
                s.grade_level = derive_grade_from_score(s.score.as_deref(), &th);
            }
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
                    data_cell(ui, ("n", st.student_id), NAME_W, ROW_H, white, |ui| {
                        ui.label(&st.name);
                    });
                    data_cell(ui, ("no", st.student_id), NO_W, ROW_H, white, |ui| {
                        ui.weak(&st.student_no);
                    });
                    for (ci, a) in assignments.iter().enumerate() {
                        let rect = data_cell(
                            ui,
                            ("c", a.id, st.student_id),
                            COL_W,
                            ROW_H,
                            white,
                            |ui| {
                                cell(ui, &mut cd, a, st, ri, ci);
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

    /// handle_key（导航态）：方向键移动、Tab 同效、越界不移动。
    #[test]
    fn test_handle_key_nav_moves_and_bounds() {
        use CellField::Status;
        let m = KeyMods::default();
        let mode = CellMode::Navigating;
        // 3×2 网格，光标在 (1, 0)
        assert_eq!(
            handle_key(&mode, Status, GridKey::Down, m, 1, 0, 3, 2),
            KeyEffect::Move { dr: 1, dc: 0 }
        );
        assert_eq!(
            handle_key(&mode, Status, GridKey::Right, m, 1, 0, 3, 2),
            KeyEffect::Move { dr: 0, dc: 1 }
        );
        assert_eq!(
            handle_key(&mode, Status, GridKey::Tab, m, 1, 0, 3, 2),
            KeyEffect::Move { dr: 0, dc: 1 },
            "Tab = 右移一格"
        );
        // 边界：首行 ↑ / 末行 ↓ / 首列 ← / 末列 → 都不动
        assert_eq!(handle_key(&mode, Status, GridKey::Up, m, 0, 0, 3, 2), KeyEffect::Ignored);
        assert_eq!(handle_key(&mode, Status, GridKey::Down, m, 2, 1, 3, 2), KeyEffect::Ignored);
        assert_eq!(handle_key(&mode, Status, GridKey::Left, m, 0, 0, 3, 2), KeyEffect::Ignored);
        assert_eq!(handle_key(&mode, Status, GridKey::Right, m, 0, 1, 3, 2), KeyEffect::Ignored);
        assert_eq!(handle_key(&mode, Status, GridKey::BackTab, m, 0, 0, 3, 2), KeyEffect::Ignored);
    }

    /// handle_key（导航态）：可打印字符进入成绩编辑并预填首字符。
    #[test]
    fn test_handle_key_nav_typing_enters_score() {
        let m = KeyMods::default();
        let effect = handle_key(
            &CellMode::Navigating,
            CellField::Status,
            GridKey::Text("8".into()),
            m,
            0,
            0,
            3,
            2,
        );
        assert_eq!(
            effect,
            KeyEffect::EnterEdit {
                field: CellField::Score,
                prefill: Some("8".to_string()),
            },
            "打字 = 进入成绩编辑并预填"
        );
        // 字母/减号不是成绩合法字符：导航态忽略，不预填
        // （修复 IME 拼音被当成字面量预填进成绩格的「拼音重复」问题）
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Text("A".into()),
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::Ignored,
            "字母不应进入成绩预填"
        );
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Text("-".into()),
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::Ignored,
            "减号不应进入成绩预填"
        );
        // 快速敲字合并帧："85" 一个 Text 事件 → 预填整段（丢字符 bug 的回归锁）
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Text("85".into()),
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::EnterEdit {
                field: CellField::Score,
                prefill: Some("85".to_string()),
            }
        );
    }

    /// 空格循环提交状态：cycle_value 4 档转一圈回到原点。
    #[test]
    fn test_cycle_status_full_circle() {
        let mut cur = String::from("未交");
        for expected in ["已交", "补交", "免做", "未交"] {
            cur = cycle_value(&cur, &STATUS_CYCLE);
            assert_eq!(cur, expected);
        }
    }

    /// handle_key（编辑态）：Enter/Tab 提交并移动，active_field 不变（effect 不含字段切换）。
    #[test]
    fn test_handle_key_edit_enter_tab_keep_field() {
        let m = KeyMods::default();
        let editing_score = CellMode::Editing(CellField::Score);
        assert_eq!(
            handle_key(&editing_score, CellField::Score, GridKey::Enter, m, 1, 0, 3, 2),
            KeyEffect::SubmitMove { dr: 1, dc: 0 },
            "Enter = 下移一格，字段不变"
        );
        assert_eq!(
            handle_key(&editing_score, CellField::Score, GridKey::Tab, m, 1, 0, 3, 2),
            KeyEffect::SubmitMove { dr: 0, dc: 1 },
            "Tab = 右移一格，字段不变"
        );
        assert_eq!(
            handle_key(&editing_score, CellField::Score, GridKey::BackTab, m, 1, 0, 3, 2),
            KeyEffect::SubmitMove { dr: 0, dc: -1 }
        );
        // 下拉字段同理
        let editing_status = CellMode::Editing(CellField::Status);
        assert_eq!(
            handle_key(&editing_status, CellField::Status, GridKey::Enter, m, 1, 0, 3, 2),
            KeyEffect::SubmitMove { dr: 1, dc: 0 }
        );
    }

    /// handle_key（编辑态下拉）：↑↓ 在选项间移动，不移动格子。
    #[test]
    fn test_handle_key_edit_dropdown_updown_consumed() {
        let m = KeyMods::default();
        let editing = CellMode::Editing(CellField::Status);
        assert_eq!(
            handle_key(&editing, CellField::Status, GridKey::Up, m, 1, 0, 3, 2),
            KeyEffect::CycleOption { delta: -1 }
        );
        assert_eq!(
            handle_key(&editing, CellField::Status, GridKey::Down, m, 1, 0, 3, 2),
            KeyEffect::CycleOption { delta: 1 }
        );
        // 方向键绝不产生 Move
        assert!(matches!(
            handle_key(&editing, CellField::Correction, GridKey::Down, m, 1, 0, 3, 2),
            KeyEffect::CycleOption { .. }
        ));
    }

    /// handle_key（编辑态输入框）：字符/光标/Ctrl+A/Ctrl+Z 全部 Consumed（文本编辑语义）。
    #[test]
    fn test_handle_key_edit_text_consumed() {
        let m = KeyMods::default();
        let editing = CellMode::Editing(CellField::Score);
        for key in [
            GridKey::Char('A'),
            GridKey::Text('-'.into()),
            GridKey::Text('1'.into()),
            GridKey::Digit(1),
            GridKey::Space,
            GridKey::Left,
            GridKey::Right,
            GridKey::Up,
            GridKey::Down,
            GridKey::Delete,
        ] {
            assert_eq!(
                handle_key(&editing, CellField::Score, key.clone(), m, 1, 0, 3, 2),
                KeyEffect::Consumed,
                "{key:?} 应由输入框消费"
            );
        }
        // Ctrl+A / Ctrl+Z 在编辑态 = 文本全选/撤销，不触发全表选中/格子撤销
        let ctrl = KeyMods { ctrl: true, ..KeyMods::default() };
        assert_eq!(
            handle_key(&editing, CellField::Score, GridKey::Char('a'), ctrl, 1, 0, 3, 2),
            KeyEffect::Consumed,
            "编辑态 Ctrl+A = 全选文本"
        );
        assert_eq!(
            handle_key(&editing, CellField::Score, GridKey::Char('z'), ctrl, 1, 0, 3, 2),
            KeyEffect::Consumed,
            "编辑态 Ctrl+Z = 文本撤销"
        );
    }

    /// handle_key（编辑态）：Esc 取消编辑回导航态。
    #[test]
    fn test_handle_key_edit_esc_cancels() {
        let m = KeyMods::default();
        assert_eq!(
            handle_key(
                &CellMode::Editing(CellField::Score),
                CellField::Score,
                GridKey::Escape,
                m,
                1,
                0,
                3,
                2
            ),
            KeyEffect::CancelEdit
        );
    }

    /// handle_key（导航态）：Ctrl+A 全表选中（不是 Consumed）；Ctrl+Z 撤销；Delete 清格。
    #[test]
    fn test_handle_key_nav_ctrl_a_undo_delete() {
        let ctrl = KeyMods { ctrl: true, ..KeyMods::default() };
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Char('a'),
                ctrl,
                0,
                0,
                3,
                2
            ),
            KeyEffect::SelectAll,
            "导航态 Ctrl+A = 全表选中"
        );
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Char('z'),
                ctrl,
                0,
                0,
                3,
                2
            ),
            KeyEffect::Undo
        );
        let m = KeyMods::default();
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Delete,
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::ClearCell
        );
    }

    /// handle_key（导航态）：Alt+数字/Alt+左右 = 切换字段并进入编辑。
    #[test]
    fn test_handle_key_nav_alt_switches_field() {
        let alt = KeyMods { alt: true, ..KeyMods::default() };
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Digit(2),
                alt,
                0,
                0,
                3,
                2
            ),
            KeyEffect::EnterEdit { field: CellField::Score, prefill: None }
        );
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Right,
                alt,
                0,
                0,
                3,
                2
            ),
            KeyEffect::EnterEdit { field: CellField::Score, prefill: None }
        );
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Digit(1),
                alt,
                0,
                0,
                3,
                2
            ),
            KeyEffect::EnterEdit { field: CellField::Status, prefill: None }
        );
    }

    /// 无头端到端流水线一（录成绩）：点格子 → 8 → 5 → Enter → 92 → Enter → 78 →
    /// Enter（始终在成绩编辑）→ Esc 回导航态。
    #[test]
    fn test_pipeline_score_entry_headless() {
        let mut cd = fixture(3, 2);
        let (sid0, sid1, sid2) = (cd.students[0].id, cd.students[1].id, cd.students[2].id);
        let aid0 = cd.assignments[0].id;
        let ctx = egui::Context::default();
        let edit_id = |sid: i32| {
            egui::Id::new(("cell_edit", sid, aid0, CellField::Score))
        };

        let none = egui::Modifiers::NONE;
        let frame = |cd: &mut ClassTabData, events: Vec<egui::Event>| {
            let ri = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                modifiers: none,
                ..egui::RawInput::default()
            };
            let _ = ctx.run(ri, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let assignments: Vec<Assignment> = cd.assignments.clone();
                    let rows = build_student_rows(cd);
                    let warnings: HashMap<i32, Vec<LocalWarning>> = HashMap::new();
                    let mut status = String::new();
                    handle_grid_keys(ctx, cd, &mut status);
                    grid_table(ui, cd, &rows, &assignments, &warnings, true);
                });
            });
        };
        let text = |s: &str| vec![egui::Event::Text(s.into())];
        let key_ev = |k: egui::Key| {
            vec![egui::Event::Key {
                key: k,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
                physical_key: None,
            }]
        };

        // 模拟点格子（导航态选中）
        cd.grid_state.focused_cell = Some((sid0, aid0));
        frame(&mut cd, vec![]);
        assert!(matches!(cd.grid_state.mode, CellMode::Navigating));

        // 打 "8"：进入成绩编辑并预填
        frame(&mut cd, text("8"));
        assert!(matches!(
            cd.grid_state.mode,
            CellMode::Editing(CellField::Score)
        ));
        assert_eq!(
            cd.edit_bufs.get(&(sid0, aid0, CellField::Score)).map(String::as_str),
            Some("8")
        );
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(edit_id(sid0)),
            "编辑控件要持 egui 键盘焦点"
        );

        // 打 "5"：输入框自己消费（缓冲变 85）
        frame(&mut cd, text("5"));
        assert_eq!(
            cd.edit_bufs.get(&(sid0, aid0, CellField::Score)).map(String::as_str),
            Some("85")
        );

        // Enter：提交 sid0 = 85（自动已交）→ 下移一格，仍在成绩编辑
        frame(&mut cd, key_ev(egui::Key::Enter));
        assert_eq!(
            cd.grid_state.focused_cell,
            Some((sid1, aid0)),
            "Enter 后焦点格子下移"
        );
        assert!(matches!(
            cd.grid_state.mode,
            CellMode::Editing(CellField::Score)
        ));
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(edit_id(sid1)),
            "下一行成绩框持键盘焦点（active_field 保持不变）"
        );
        let s0 = cd.dirty_matrix.get(&(aid0, sid0)).expect("sid0 已提交");
        assert_eq!(s0.score.as_deref(), Some("85"));
        assert_eq!(s0.status, "已交", "录入分数自动已交");

        // 92 Enter → sid2
        frame(&mut cd, text("92"));
        frame(&mut cd, key_ev(egui::Key::Enter));
        assert_eq!(cd.grid_state.focused_cell, Some((sid2, aid0)));
        let s1 = cd.dirty_matrix.get(&(aid0, sid1)).expect("sid1 已提交");
        assert_eq!(s1.score.as_deref(), Some("92"));

        // 78 Enter（末行：提交后原地保持编辑态）
        frame(&mut cd, text("78"));
        frame(&mut cd, key_ev(egui::Key::Enter));
        assert_eq!(cd.grid_state.focused_cell, Some((sid2, aid0)));
        let s2 = cd.dirty_matrix.get(&(aid0, sid2)).expect("sid2 已提交");
        assert_eq!(s2.score.as_deref(), Some("78"));

        // Esc：取消编辑回导航态
        frame(&mut cd, key_ev(egui::Key::Escape));
        assert!(matches!(cd.grid_state.mode, CellMode::Navigating));
        assert!(
            !cd.edit_bufs
                .contains_key(&(sid2, aid0, CellField::Score)),
            "缓冲已丢弃"
        );
    }

    /// 无头端到端流水线二（改状态）：点格子 → 空格 → ↓ → 空格 → ↓（始终在状态字段）。
    #[test]
    fn test_pipeline_status_headless() {
        let mut cd = fixture(3, 2);
        let (sid0, sid1, sid2) = (cd.students[0].id, cd.students[1].id, cd.students[2].id);
        let aid0 = cd.assignments[0].id;
        let ctx = egui::Context::default();

        let none = egui::Modifiers::NONE;
        let frame = |cd: &mut ClassTabData, events: Vec<egui::Event>| {
            let ri = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                modifiers: none,
                ..egui::RawInput::default()
            };
            let _ = ctx.run(ri, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let assignments: Vec<Assignment> = cd.assignments.clone();
                    let rows = build_student_rows(cd);
                    let warnings: HashMap<i32, Vec<LocalWarning>> = HashMap::new();
                    let mut status = String::new();
                    handle_grid_keys(ctx, cd, &mut status);
                    grid_table(ui, cd, &rows, &assignments, &warnings, true);
                });
            });
        };
        let key_ev = |k: egui::Key| {
            vec![egui::Event::Key {
                key: k,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
                physical_key: None,
            }]
        };

        cd.grid_state.focused_cell = Some((sid0, aid0));
        cd.grid_state.active_field = CellField::Status;
        frame(&mut cd, vec![]);

        // 空格：未录 → 未交（写 dirty），保持导航态
        frame(&mut cd, key_ev(egui::Key::Space));
        assert!(matches!(cd.grid_state.mode, CellMode::Navigating));
        assert_eq!(cd.grid_state.active_field, CellField::Status);
        assert_eq!(
            cd.dirty_matrix.get(&(aid0, sid0)).map(|s| s.status.clone()),
            Some("未交".into())
        );

        // ↓ 移到 sid1（不改变状态字段）
        frame(&mut cd, key_ev(egui::Key::ArrowDown));
        assert_eq!(cd.grid_state.focused_cell, Some((sid1, aid0)));
        assert_eq!(cd.grid_state.active_field, CellField::Status);

        // 空格 → ↓
        frame(&mut cd, key_ev(egui::Key::Space));
        frame(&mut cd, key_ev(egui::Key::ArrowDown));
        assert_eq!(cd.grid_state.focused_cell, Some((sid2, aid0)));
        assert_eq!(
            cd.dirty_matrix.get(&(aid0, sid1)).map(|s| s.status.clone()),
            Some("未交".into())
        );

        // 再空格一次：sid2 也标记；三行全部 未交
        frame(&mut cd, key_ev(egui::Key::Space));
        for sid in [sid0, sid1, sid2] {
            assert_eq!(
                cd.dirty_matrix.get(&(aid0, sid)).map(|s| s.status.clone()),
                Some("未交".into()),
                "sid{sid} 应被空格标记为未交"
            );
        }
    }

    /// Alt+←/→ 循环闭合（mod-4）：Status →(→) Score →(→) GradeLevel
    /// →(→) Correction →(→) Status，四步回到起点；Alt+← 反向同样闭合、不死锁。
    #[test]
    fn test_alt_right_cycle_closure() {
        let alt = KeyMods { alt: true, ..KeyMods::default() };
        let m = KeyMods::default();
        // 导航态第一次 Alt+→：进编辑（Score）
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Right,
                alt,
                0,
                0,
                3,
                2
            ),
            KeyEffect::EnterEdit { field: CellField::Score, prefill: None }
        );
        // 编辑态内继续 Alt+→：四字段依次推进（含新增的 GradeLevel），不卡死
        let mut f = CellField::Score;
        let mut seq = vec![f];
        for _ in 0..3 {
            let next = match handle_key(
                &CellMode::Editing(f),
                f,
                GridKey::Right,
                alt,
                0,
                0,
                3,
                2
            ) {
                KeyEffect::SwitchEdit { field } => field,
                other => panic!("期望 SwitchEdit，实得 {other:?}"),
            };
            seq.push(next);
            f = next;
        }
        // 序列应为 Score → GradeLevel → Correction → Status
        assert_eq!(
            seq,
            vec![
                CellField::Score,
                CellField::GradeLevel,
                CellField::Correction,
                CellField::Status
            ]
        );
        // 从 Status 再 Alt+→ 回到 Score（mod-4 闭合，验证了 rem_euclid(4) 无死端）
        assert_eq!(
            handle_key(
                &CellMode::Editing(CellField::Status),
                CellField::Status,
                GridKey::Right,
                alt,
                0,
                0,
                3,
                2
            ),
            KeyEffect::SwitchEdit { field: CellField::Score }
        );
        // Alt+←：从 Status 左循环一步 = Correction（不死锁）
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Left,
                alt,
                0,
                0,
                3,
                2
            ),
            KeyEffect::EnterEdit { field: CellField::Correction, prefill: None }
        );
        // 编辑态 Alt+← 反向推进：Correction → GradeLevel → Score
        let mut f = CellField::Correction;
        let mut seq = vec![f];
        for _ in 0..2 {
            let next = match handle_key(
                &CellMode::Editing(f),
                f,
                GridKey::Left,
                alt,
                0,
                0,
                3,
                2
            ) {
                KeyEffect::SwitchEdit { field } => field,
                other => panic!("期望 SwitchEdit，实得 {other:?}"),
            };
            seq.push(next);
            f = next;
        }
        assert_eq!(
            seq,
            vec![CellField::Correction, CellField::GradeLevel, CellField::Score]
        );
        // 无 Alt 的 ←/→ 在编辑态 = 光标移动（Consumed），不切字段
        assert_eq!(
            handle_key(
                &CellMode::Editing(CellField::Score),
                CellField::Score,
                GridKey::Left,
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::Consumed
        );
    }

    /// Alt+1/2/3/4 四个数字都能直达对应字段（含新增的等第）。
    #[test]
    fn test_alt_digits_reach_all_fields() {
        let alt = KeyMods { alt: true, ..KeyMods::default() };
        let cases = [
            (1, CellField::Status),
            (2, CellField::Score),
            (3, CellField::GradeLevel),
            (4, CellField::Correction),
        ];
        for (n, field) in cases {
            assert_eq!(
                handle_key(
                    &CellMode::Navigating,
                    CellField::Status,
                    GridKey::Digit(n),
                    alt,
                    0,
                    0,
                    3,
                    2
                ),
                KeyEffect::EnterEdit { field, prefill: None },
                "Alt+{n} 应直达 {field:?}"
            );
        }
    }

    /// 编辑态 Enter/Tab 提交移动对四个字段都保持 active_field 不变。
    #[test]
    fn test_enter_tab_keep_field_all_fields() {
        let m = KeyMods::default();
        for field in [
            CellField::Status,
            CellField::Score,
            CellField::GradeLevel,
            CellField::Correction,
        ] {
            let editing = CellMode::Editing(field);
            assert_eq!(
                handle_key(&editing, field, GridKey::Enter, m, 1, 0, 3, 2),
                KeyEffect::SubmitMove { dr: 1, dc: 0 },
                "{field:?} Enter 保持字段"
            );
            assert_eq!(
                handle_key(&editing, field, GridKey::Tab, m, 1, 0, 3, 2),
                KeyEffect::SubmitMove { dr: 0, dc: 1 },
                "{field:?} Tab 保持字段"
            );
        }
    }

    /// 字符守卫：编辑态下数字/字母绝不触发状态快捷键；只有导航态的 1-4/空格才是。
    #[test]
    fn test_char_guard_in_editing() {
        let m = KeyMods::default();
        // Editing(Score)：'1' 不等于"设状态=已交"
        assert_eq!(
            handle_key(
                &CellMode::Editing(CellField::Score),
                CellField::Score,
                GridKey::Char('1'),
                m,
                1,
                0,
                3,
                2
            ),
            KeyEffect::Consumed
        );
        for c in ['a', '-', '0'] {
            assert_eq!(
                handle_key(
                    &CellMode::Editing(CellField::Score),
                    CellField::Score,
                    GridKey::Char(c),
                    m,
                    1,
                    0,
                    3,
                    2
                ),
                KeyEffect::Consumed,
                "编辑态字符 {c} 应由输入框消费"
            );
        }
        // Editing(GradeLevel)：等第里敲数字/字母同样只作文本，绝不变状态快捷键
        for c in ['1', '优', 'a'] {
            assert_eq!(
                handle_key(
                    &CellMode::Editing(CellField::GradeLevel),
                    CellField::GradeLevel,
                    GridKey::Char(c),
                    m,
                    1,
                    0,
                    3,
                    2
                ),
                KeyEffect::Consumed,
                "编辑态等第字符 {c} 应由输入框消费"
            );
        }
        // Editing(GradeLevel) 下数字键 1-4 也不触发设状态
        for n in 1..=4 {
            assert_eq!(
                handle_key(
                    &CellMode::Editing(CellField::GradeLevel),
                    CellField::GradeLevel,
                    GridKey::Digit(n),
                    m,
                    1,
                    0,
                    3,
                    2
                ),
                KeyEffect::Consumed,
                "编辑态等第按 {n} 不应设状态"
            );
        }
        // Editing(Correction)：数字同样不触发状态快捷键
        assert_eq!(
            handle_key(
                &CellMode::Editing(CellField::Correction),
                CellField::Correction,
                GridKey::Digit(1),
                m,
                1,
                0,
                3,
                2
            ),
            KeyEffect::Consumed
        );
        // Space 在编辑态同样被消费（不循环状态）
        assert_eq!(
            handle_key(
                &CellMode::Editing(CellField::Score),
                CellField::Score,
                GridKey::Space,
                m,
                1,
                0,
                3,
                2
            ),
            KeyEffect::Consumed
        );
        // 导航态：1-4 与空格才是状态快捷键
        assert!(matches!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Digit(1),
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::SetStatus("已交")
        ));
        assert_eq!(
            handle_key(
                &CellMode::Navigating,
                CellField::Status,
                GridKey::Space,
                m,
                0,
                0,
                3,
                2
            ),
            KeyEffect::CycleStatus
        );
    }

    /// 无头端到端流水线三（改订正）：点格子 → Alt+3 → ↓↓（已订正）→ Enter
    /// → 下一行仍是订正字段；顺带验证 Alt+→/← 切字段时各字段缓冲互不覆盖。
    #[test]
    fn test_pipeline_correction_alt_switch() {
        let mut cd = fixture(3, 2);
        let (sid0, sid1) = (cd.students[0].id, cd.students[1].id);
        let aid0 = cd.assignments[0].id;
        let ctx = egui::Context::default();

        let frame = |cd: &mut ClassTabData, events: Vec<egui::Event>, mods: egui::Modifiers| {
            let ri = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                modifiers: mods,
                ..egui::RawInput::default()
            };
            let _ = ctx.run(ri, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let assignments: Vec<Assignment> = cd.assignments.clone();
                    let rows = build_student_rows(cd);
                    let warnings: HashMap<i32, Vec<LocalWarning>> = HashMap::new();
                    let mut status = String::new();
                    handle_grid_keys(ctx, cd, &mut status);
                    grid_table(ui, cd, &rows, &assignments, &warnings, true);
                });
            });
        };
        let key_ev = |k: egui::Key, mods: egui::Modifiers| {
            vec![egui::Event::Key {
                key: k,
                pressed: true,
                repeat: false,
                modifiers: mods,
                physical_key: None,
            }]
        };
        let alt = egui::Modifiers::ALT;
        let none = egui::Modifiers::NONE;

        cd.grid_state.focused_cell = Some((sid0, aid0));
        frame(&mut cd, vec![], none);

        // Alt+4：直达订正编辑（1=状态 2=成绩 3=等第 4=订正）
        frame(&mut cd, key_ev(egui::Key::Num4, alt), alt);
        assert!(matches!(
            cd.grid_state.mode,
            CellMode::Editing(CellField::Correction)
        ));
        assert_eq!(
            cd.edit_bufs
                .get(&(sid0, aid0, CellField::Correction))
                .map(String::as_str),
            Some("无需订正"),
            "进入编辑时缓冲按基线预填"
        );

        // ↓↓：缓冲走到"已订正"（未提交）
        frame(&mut cd, key_ev(egui::Key::ArrowDown, none), none);
        frame(&mut cd, key_ev(egui::Key::ArrowDown, none), none);
        assert_eq!(
            cd.edit_bufs
                .get(&(sid0, aid0, CellField::Correction))
                .map(String::as_str),
            Some("已订正")
        );
        assert!(
            !cd.dirty_matrix.contains_key(&(aid0, sid0)),
            "↑↓ 只动缓冲，不提交"
        );

        // Alt+→ 从订正右循环回状态（环绕，Correction→Status）；缓冲互不覆盖
        frame(&mut cd, key_ev(egui::Key::ArrowRight, alt), alt);
        assert!(matches!(
            cd.grid_state.mode,
            CellMode::Editing(CellField::Status)
        ));
        assert!(
            !cd.edit_bufs.contains_key(&(sid0, aid0, CellField::Score)),
            "切到状态字段时成绩缓冲不存在（惰性初始化）"
        );
        // Alt+← 从状态左循环回暖订正：未提交的订正编辑原样保留
        frame(&mut cd, key_ev(egui::Key::ArrowLeft, alt), alt);
        assert!(matches!(
            cd.grid_state.mode,
            CellMode::Editing(CellField::Correction)
        ));
        assert_eq!(
            cd.edit_bufs
                .get(&(sid0, aid0, CellField::Correction))
                .map(String::as_str),
            Some("已订正"),
            "切回来时订正缓冲原样保留"
        );

        // Enter：提交订正 + 下移一行，仍是订正字段
        frame(&mut cd, key_ev(egui::Key::Enter, none), none);
        assert_eq!(cd.grid_state.focused_cell, Some((sid1, aid0)));
        assert!(matches!(
            cd.grid_state.mode,
            CellMode::Editing(CellField::Correction)
        ));
        assert_eq!(
            cd.dirty_matrix.get(&(aid0, sid0)).map(|s| s.correction_status.clone()),
            Some("已订正".into())
        );
        assert_eq!(
            cd.edit_bufs
                .get(&(sid1, aid0, CellField::Correction))
                .map(String::as_str),
            Some("无需订正"),
            "下一行订正缓冲按基线预填"
        );
    }

    /// 同格四个字段的编辑缓冲互相独立：提交某一字段只消费该字段缓冲，
    /// 不影响其余三个字段的缓冲（键 = (学号, 作业号, 字段)，结构上隔离）。
    #[test]
    fn test_edit_bufs_four_field_isolation() {
        let mut cd = fixture(1, 1);
        let sid = cd.students[0].id;
        let aid = cd.assignments[0].id;
        let buf_key = (sid, aid); // 编辑缓冲按 (学号, 作业号, 字段) 存
        let cell_key = (aid, sid); // submit_and_move / current_field_value 按 (作业号, 学号)
        // 给四个字段写入不同值的缓冲
        cd.edit_bufs.insert((sid, aid, CellField::Status), "已交".into());
        cd.edit_bufs.insert((sid, aid, CellField::Score), "88".into());
        cd.edit_bufs.insert((sid, aid, CellField::GradeLevel), "良".into());
        cd.edit_bufs.insert((sid, aid, CellField::Correction), "已订正".into());
        // 四个键各不相同，证明按字段隔离
        assert_eq!(cd.edit_bufs.len(), 4);

        // 仅提交 Score 字段
        submit_and_move(&mut cd, cell_key, CellField::Score, None, None);

        // Score 缓冲被消费
        assert!(
            !cd
                .edit_bufs
                .contains_key(&(buf_key.0, buf_key.1, CellField::Score)),
            "提交的字段缓冲应被清空"
        );
        // 其余三字段缓冲原样保留（互不覆盖）
        assert_eq!(
            cd.edit_bufs
                .get(&(buf_key.0, buf_key.1, CellField::Status))
                .unwrap(),
            "已交"
        );
        assert_eq!(
            cd.edit_bufs
                .get(&(buf_key.0, buf_key.1, CellField::GradeLevel))
                .unwrap(),
            "良"
        );
        assert_eq!(
            cd.edit_bufs
                .get(&(buf_key.0, buf_key.1, CellField::Correction))
                .unwrap(),
            "已订正"
        );

        // 提交只改了 score，未触碰其他字段的已存值
        assert_eq!(current_field_value(&cd, cell_key, CellField::Score), "88");
    }

    /// 等第按分数自动推导，且绝不覆盖老师手填值。
    #[test]
    fn test_grade_auto_derive_and_no_overwrite() {
        use crate::config::GradeThresholds;
        let th = GradeThresholds::default(); // 90/80/60
        assert_eq!(derive_grade_from_score(Some("95"), &th), Some("优".into()));
        assert_eq!(derive_grade_from_score(Some("90"), &th), Some("优".into()));
        assert_eq!(derive_grade_from_score(Some("85"), &th), Some("良".into()));
        assert_eq!(derive_grade_from_score(Some("80"), &th), Some("良".into()));
        assert_eq!(derive_grade_from_score(Some("65"), &th), Some("及格".into()));
        assert_eq!(derive_grade_from_score(Some("60"), &th), Some("及格".into()));
        assert_eq!(derive_grade_from_score(Some("59"), &th), Some("待及格".into()));
        assert_eq!(derive_grade_from_score(None, &th), None);
        assert_eq!(
            derive_grade_from_score(Some("缺"), &th),
            None,
            "非法分数不推导"
        );

        // 录分数但等第为空 → 自动推导
        let mut cd = fixture(1, 1);
        let sid = cd.students[0].id;
        let aid = cd.assignments[0].id;
        cd.edit_bufs.insert((sid, aid, CellField::Score), "88".into());
        submit_and_move(&mut cd, (aid, sid), CellField::Score, None, None);
        assert_eq!(
            current_field_value(&cd, (aid, sid), CellField::GradeLevel),
            "良",
            "88 分应自动推导为良"
        );

        // 老师手填等第后，再录分数不得覆盖
        let mut cd = fixture(1, 1);
        let sid = cd.students[0].id;
        let aid = cd.assignments[0].id;
        cd.edit_bufs.insert((sid, aid, CellField::GradeLevel), "优".into());
        submit_and_move(&mut cd, (aid, sid), CellField::GradeLevel, None, None);
        assert_eq!(
            current_field_value(&cd, (aid, sid), CellField::GradeLevel),
            "优",
            "手填等第已写入"
        );
        // 再录 88 分（应推导为良），但不允许覆盖老师的"优"
        cd.edit_bufs.insert((sid, aid, CellField::Score), "88".into());
        submit_and_move(&mut cd, (aid, sid), CellField::Score, None, None);
        assert_eq!(
            current_field_value(&cd, (aid, sid), CellField::GradeLevel),
            "优",
            "老师手填等第不被分数推导覆盖"
        );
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
            edit_bufs: HashMap::new(),
            show_warning_detail: None,
            grid_state: GridViewState::default(),
            grade_thresholds: crate::config::GradeThresholds::default(),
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
