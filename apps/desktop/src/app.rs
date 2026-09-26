use crate::commands::{DbCommand, DbEvent, HubCommand, HubEvent};
use crate::config::{Config, HubMode};
use crate::db::{Class, LocalWarning, StudentSemesterStat, Submission, User};
use crate::report::semester_pdf::{resolve_cjk_font_path, DimensionData, SemesterReport};
use crate::ui::auth::{AuthMode, render_auth};
use crate::ui::first_run::FirstRunWizard;
use crate::ui::tabs::{ClassTabData, SemesterStats, Tab, TabContent};
use eframe::egui;
use std::collections::HashMap;
use tokio::sync::mpsc;

/// 通道 B 最近一次导入的快照（状态栏"📦 文件同步模式"文案用）。
#[derive(Debug, Clone)]
pub struct FileSyncState {
    /// 完成时刻（HH:MM）。
    pub at: String,
    /// 新应用的离线包条数。
    pub received: usize,
    /// 自上次汇报以来导出的离线包条数。
    pub sent: u64,
}

/// 主应用：整个界面的“大脑”。
/// 它不直接碰数据库，而是通过 `db_tx` 下命令、`db_rx` 收结果；
/// 中枢同步则通过 `hub_tx` / `hub_rx`。
pub struct MyApp {
    /// 发给后台打工人（worker）的命令通道
    pub db_tx: mpsc::Sender<DbCommand>,
    /// 后台回传结果的事件通道
    pub db_rx: mpsc::Receiver<DbEvent>,

    /// 发给中枢后台的命令 / 从它回传的事件
    pub hub_tx: mpsc::Sender<HubCommand>,
    pub hub_rx: mpsc::Receiver<HubEvent>,
    /// 运行模式（Standalone / P2P）
    pub hub_mode: HubMode,
    /// 同步通道是否可用（状态栏红绿灯）。
    /// ⚠️ 「不可用」不是故障：只是拿不到同事的数据，本机数据与预警照常。
    pub hub_connected: bool,
    /// 已连上的同事数 / 同事名字（P2P 状态栏用）
    pub hub_peer_count: usize,
    pub hub_peer_names: Vec<String>,
    /// 待确认（TOFU）同事："昵称#PeerId"，状态栏提示老师信任/忽略
    pub hub_pending: Vec<String>,
    /// 弹窗开关：待确认同事 / 我的连接信息 / 手动添加同事 / 同步文件夹设置
    pub show_peer_confirm: bool,
    pub show_my_info: bool,
    pub show_add_peer: bool,
    pub show_sync_folder: bool,
    /// 手动添加同事的输入框（形如 192.168.1.105:4001）
    pub add_peer_input: String,
    /// "设置同步文件夹"输入框
    pub sync_folder_input: String,
    /// 通道 B 最近一次导入结果（`📦 文件同步模式（上次同步：…，收 N / 发 M）`）。
    /// `None` = 本次会话还没同步过（或未配置共享目录）。
    pub file_sync: Option<FileSyncState>,
    /// 每个本地学生的预警缓存，key = 本地 `students.id`。
    /// 由中枢后台 `RefreshWarnings` 拉取并落库后，经 `WarningsUpdated` 事件带回来。
    pub student_warnings: HashMap<i32, Vec<LocalWarning>>,

    /// 班级列表 / 当前已加载数据的班级 / “新建班级”输入框文字
    pub classes: Vec<Class>,
    pub selected_class_id: Option<i32>,
    pub new_class_name: String,

    /// 导出时选中的学生（默认取第一个）
    pub selected_student_id: Option<i32>,

    /// 多老师账户：当前登录的老师；None = 还没登录（界面只显示登录窗）
    pub current_user: Option<User>,
    /// 登录/注册窗的状态字段
    pub auth_mode: AuthMode,
    pub auth_username: String,
    pub auth_password: String,
    pub auth_display_name: String,
    pub auth_error: Option<String>,

    /// 多标签页：全部标签 + 当前激活的是第几个。
    /// 每个班级标签自己带一份 `class_data`，所以标签之间互不覆盖。
    pub tabs: Vec<Tab>,
    pub active_tab: usize,

    /// 底部状态栏显示的操作结果
    pub status_message: String,

    /// 三模式 Hub 配置：`None` = 首次启动，还没选过模式（见 `first_run_wizard`）
    pub config: Option<Config>,
    /// 首次启动向导：`Some` 时界面会盖一个选模式的小窗，确定后落盘
    pub first_run_wizard: Option<FirstRunWizard>,
    /// 同步/预警后台任务句柄：它一死，预警/圆点就永远不更新且毫无声息，
    /// 必须在界面上把"后台已停止"喊出来，否则老师只会看到"圆点全灰"。
    pub hub_worker: Option<tokio::task::JoinHandle<()>>,
}

impl MyApp {
    /// 由 `main` 传入已经建好的通道。
    /// 数据库连接池与后台 worker 已在 `main` 的异步上下文里准备好，
    /// 这里不再需要 block_on，也就不会触发“运行时内嵌运行时”的 panic。
    #[allow(clippy::too_many_arguments)] // 通道与模式都是启动期一次性注入，打包成结构体反而绕
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        db_tx: mpsc::Sender<DbCommand>,
        db_rx: mpsc::Receiver<DbEvent>,
        hub_tx: mpsc::Sender<HubCommand>,
        hub_rx: mpsc::Receiver<HubEvent>,
        hub_mode: HubMode,
        config: Option<Config>,
        hub_worker: tokio::task::JoinHandle<()>,
    ) -> Self {
        // P2P 起步时先按"通道可用"显示，真实状态由 5 秒心跳纠正。
        let hub_connected = hub_mode.is_p2p();
        // egui 默认字体不含中文，必须额外挂一个 CJK 字体，否则界面全是“□”
        install_cjk_font(cc);
        // 明亮主题：白底 + 深色文字，干净清晰
        cc.egui_ctx.set_visuals(egui::Visuals::light());

        Self {
            db_tx,
            db_rx,
            hub_tx,
            hub_rx,
            hub_mode,
            hub_connected,
            hub_peer_count: 0,
            hub_peer_names: Vec::new(),
            hub_pending: Vec::new(),
            show_peer_confirm: false,
            show_my_info: false,
            show_add_peer: false,
            show_sync_folder: false,
            add_peer_input: String::new(),
            sync_folder_input: config
                .as_ref()
                .and_then(|c| c.sync_folder.clone())
                .unwrap_or_default(),
            file_sync: None,
            student_warnings: HashMap::new(),
            classes: Vec::new(),
            selected_class_id: None,
            new_class_name: String::new(),
            selected_student_id: None,
            // 还没登录：先停在登录窗上
            current_user: None,
            auth_mode: AuthMode::Login,
            auth_username: String::new(),
            auth_password: String::new(),
            auth_display_name: String::new(),
            auth_error: None,
            // 启动就先开一个“主页”标签
            tabs: vec![Tab {
                title: "主页".to_string(),
                content: TabContent::Home,
                dirty: false,
                class_data: None,
            }],
            active_tab: 0,
            status_message: "启动中，请稍候...".to_string(),
            // 首次启动（没有 ./data/config.json）就弹向导
            config,
            first_run_wizard: if Config::is_first_run() {
                Some(FirstRunWizard::new())
            } else {
                None
            },
            hub_worker: Some(hub_worker),
        }
    }

    /// 状态栏显示的模式一句话（三种态，图标区分）：
    /// - `🔗 P2P 已连 N 位同事`：通道 A（TCP 扫描 + gossipsub）在线；
    /// - `📦 文件同步模式（上次同步：…，收 N / 发 M）`：AP 隔离/断网时
    ///   自动降级到通道 B（离线事件包经共享文件夹交换）；
    /// - `📱 单机模式`：两个通道都不可用——本地功能照常，圆点照常有颜色。
    fn mode_label(&self) -> String {
        // 通道 A 在线优先显示；没连上同事但配了共享目录 → 显示文件同步态。
        if self.hub_mode.is_p2p()
            && self.hub_peer_count == 0
            && self
                .config
                .as_ref()
                .and_then(|c| c.sync_folder.as_deref())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
        {
            return match &self.file_sync {
                Some(fs) => format!(
                    "📦 文件同步模式（上次同步：{}，收 {} 条 / 发 {} 条）",
                    fs.at, fs.received, fs.sent
                ),
                None => "📦 文件同步模式（等待第一轮同步…）".to_string(),
            };
        }
        self.hub_mode.label(self.hub_peer_count, self.hub_pending.len())
    }

    /// 给后台排入一条命令。
    ///
    /// 必须用非阻塞的 `try_send`，而不是阻塞式的 `blocking_send`：
    /// 主线程现在就处在 tokio 运行时里（`#[tokio::main]` 驱动 eframe），
    /// 一旦需要等待队列空闲就会触发
    /// “Cannot block the current thread from within a runtime”的 panic。
    pub(crate) fn send_command(&mut self, cmd: DbCommand) {
        if let Err(e) = self.db_tx.try_send(cmd) {
            self.status_message = format!("命令排队失败（后台可能繁忙）：{e}");
        }
    }

    /// 取出当前登录老师的 id；没登录时返回 0（正常情况下登录窗会把界面挡住，
    /// 所以这里只作为兜底，避免每个下命令的地方都要 unwrap）。
    pub(crate) fn current_teacher_id(&self) -> i32 {
        self.current_user.as_ref().map(|u| u.id).unwrap_or(0)
    }

    /// 登出：清空当前用户和所有界面数据，回到登录窗。
    /// 数据库里的数据不会删除——下次用这个账号登录还能看到。
    pub(crate) fn logout(&mut self) {
        self.current_user = None;
        self.auth_mode = AuthMode::Login;
        self.auth_username.clear();
        self.auth_password.clear();
        self.auth_display_name.clear();
        self.auth_error = None;
        self.classes.clear();
        self.selected_class_id = None;
        self.new_class_name.clear();
        self.selected_student_id = None;
        self.student_warnings.clear();
        self.tabs = vec![Tab {
            title: "主页".to_string(),
            content: TabContent::Home,
            dirty: false,
            class_data: None,
        }];
        self.active_tab = 0;
        self.status_message = "已退出登录".to_string();
    }

    /// 新建一个班级标签页（如果已经开着对应班级，就直接切过去）。
    pub(crate) fn ensure_class_tab(&mut self, class_id: i32, class_name: String) {
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|t| t.content == TabContent::Class { class_id })
        {
            // 已有这个班级的标签 → 只切过去，不重新加载（数据已经存在这个标签自己的 class_data 里）
            self.active_tab = pos;
            // 顺手刷新一下该班预警（老师切回来时能看到最新的圆点颜色）
            self.refresh_warnings(class_id);
            return;
        }
        // 没有 → 新开一个班级标签（数据先留空，等后台回传后填进 class_data）
        self.tabs.push(Tab {
            title: class_name,
            content: TabContent::Class { class_id },
            dirty: false,
            class_data: None,
        });
        self.active_tab = self.tabs.len() - 1;
        self.load_class_data(class_id);
    }

    /// 让中枢后台去拉取某个班级的预警并落本地表（异步，不阻塞界面）。
    pub(crate) fn refresh_warnings(&mut self, class_id: i32) {
        if let Err(e) = self
            .hub_tx
            .try_send(HubCommand::RefreshWarnings { class_id })
        {
            self.status_message = format!("预警刷新命令排队失败（后台可能繁忙）：{e}");
        }
    }

    /// 计算当前班级标签的预警汇总：(本班人数, 有未处理预警人数, 高危人数)。
    /// 只在正开着班级标签时返回 Some，主页/还没加载完返回 None。
    fn active_warning_summary(&self) -> Option<(usize, usize, usize)> {
        let students = self
            .tabs
            .get(self.active_tab)?
            .class_data
            .as_ref()?
            .students
            .clone();
        let (mut open, mut high) = (0usize, 0usize);
        for st in &students {
            let list = self.student_warnings.get(&st.id).cloned().unwrap_or_default();
            open += usize::from(list.iter().any(|w| w.status == "Open"));
            high += usize::from(
                list.iter()
                    .any(|w| w.status == "Open" && w.severity.eq_ignore_ascii_case("High")),
            );
        }
        Some((students.len(), open, high))
    }

    /// 打开“主页”标签（已开过就切过去）。
    pub(crate) fn open_home(&mut self) {
        if let Some(pos) = self.tabs.iter().position(|t| t.content == TabContent::Home) {
            self.active_tab = pos;
        } else {
            self.tabs.push(Tab {
                title: "主页".to_string(),
                content: TabContent::Home,
                dirty: false,
                class_data: None,
            });
            self.active_tab = self.tabs.len() - 1;
        }
    }

    /// 切换当前激活的标签。
    pub(crate) fn activate_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active_tab = idx;
        }
    }

    /// 关闭某个标签；如果有未保存修改，先提示，不直接关。
    pub(crate) fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        // “有没有没保存的修改”：看班级标签自己的 dirty_matrix 里是否还有格子
        let has_dirty = self.tabs[idx]
            .class_data
            .as_ref()
            .map(|d| !d.dirty_matrix.is_empty())
            .unwrap_or(false);
        if has_dirty {
            self.status_message = "这个班级还有未保存的修改，请先点「保存所有修改」".to_string();
            return;
        }
        let closed_active = idx == self.active_tab;
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            // 全关光了就补一个主页，省得出现空窗口
            self.tabs.push(Tab {
                title: "主页".to_string(),
                content: TabContent::Home,
                dirty: false,
                class_data: None,
            });
            self.active_tab = 0;
        } else if closed_active {
            self.active_tab = self.active_tab.min(self.tabs.len() - 1);
        } else if idx < self.active_tab {
            self.active_tab -= 1;
        }
    }

    /// 让后台一次性载入某个班级的学生、作业和整班提交矩阵，
    /// 后台会原样把这些数据打包回传，届时存进该标签自己的 `class_data`。
    pub(crate) fn load_class_data(&mut self, class_id: i32) {
        self.selected_class_id = Some(class_id);
        let class = self
            .classes
            .iter()
            .find(|c| c.id == class_id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        self.send_command(DbCommand::GetAllSubmissionsByClass { class_id });
        // 学期统计仍作为全局供导出使用（进入班级标签时一起拉取）
        self.send_command(DbCommand::GetSemesterStats { class_id });
        self.status_message = format!("正在加载班级「{class}」...");
    }

    fn class_export_bar(&mut self, ctx: &egui::Context) {
        // 用当前班级标签自己的统计来列学生（克隆一份，避免跟 self 借用打架）
        let stats_list = self.class_stats_snapshot().unwrap_or_default();
        egui::TopBottomPanel::top("class_export").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("导出：");
                let mut picked: Option<i32> = self.selected_student_id;
                egui::ComboBox::from_id_source("export_student")
                    .selected_text(
                        stats_list
                            .iter()
                            .find(|s| Some(s.student_id) == self.selected_student_id)
                            .map(|s| s.student_name.clone())
                            .unwrap_or_else(|| "选择一个学生".to_string()),
                    )
                    .show_ui(ui, |ui| {
                        for st in &stats_list {
                            ui.selectable_value(
                                &mut picked,
                                Some(st.student_id),
                                format!("{}（{}）", st.student_name, st.student_number),
                            );
                        }
                    });
                self.selected_student_id = picked;
                if ui.button("导出学期总评 PDF").clicked() {
                    self.export_semester_pdf();
                }
            });
            ui.add_space(4.0);
        });
    }

    /// 取当前激活班级标签自己的学期统计列表（不可变借用，克隆成 Vec 返回）。
    fn class_stats_snapshot(&self) -> Option<Vec<StudentSemesterStat>> {
        self.tabs
            .get(self.active_tab)
            .and_then(|t| t.class_data.as_ref())
            .and_then(|d| d.semester_stats.as_ref())
            .map(|s| s.per_student.clone())
    }

    /// 导出选中学生的学期总评 PDF（数据取自当前班级标签自己的统计）。
    pub(crate) fn export_semester_pdf(&mut self) {
        let Some(student_id) = self.selected_student_id else {
            self.status_message = "请先选择一名学生".to_string();
            return;
        };
        let Some(stats_list) = self.class_stats_snapshot() else {
            self.status_message = "学期统计还未加载完成，请稍后再试".to_string();
            return;
        };
        if stats_list.is_empty() {
            self.status_message = "这个班级还没有学生，无法导出".to_string();
            return;
        }
        // 找到这份学生的统计数据，并算出 6 个维度（都基于当前标签自己的 stats_list）
        let stats = stats_list.iter().find(|s| s.student_id == student_id);
        let dims = compute_dimensions(&stats_list, student_id);
        let (Some(stats), Some(dims)) = (stats, dims) else {
            self.status_message = "找不到该学生的统计数据".to_string();
            return;
        };

        // 让老师挑选保存位置与文件名
        let default_name = format!("{}_学期总评.pdf", stats.student_name);
        let Some(path) = rfd::FileDialog::new()
            .set_title("导出学期末总评 PDF")
            .set_file_name(&default_name)
            .add_filter("PDF 文件", &["pdf"])
            .save_file()
        else {
            return;
        };

        // 中文字体：优先项目根目录，缺失则退回系统自带中文 TTF
        let font = default_font_path();
        if font.is_empty() {
            self.status_message = "未找到中文字体，请把 SourceHanSans-Regular.ttf 放到项目根目录".to_string();
            return;
        }
        let report = build_report(stats, dims, &self.classes, self.selected_class_id);
        match report.generate(&font, path.to_str().unwrap_or_default()) {
            Ok(()) => self.status_message = format!("已导出：{}", path.display()),
            Err(e) => self.status_message = format!("导出失败：{e}"),
        }
    }

    }

/// 根据 SELECT 出的学生统计数据，按本期 6 个维度公式算出一组仪表数据。
///
/// 大白话：这里只依赖传入的“这个班级的统计”，不读 App 的全局状态，
/// 所以每个班级标签导出时都用它自己的数据。
fn compute_dimensions(stats: &[StudentSemesterStat], student_id: i32) -> Option<[DimensionData; 6]> {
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

    let mut dims = Vec::with_capacity(6);
    for (name, metric) in names.iter().zip(metrics.iter()) {
        // 全班级这一维的值（按统计数组顺序）
        let class_values: Vec<f32> = stats.iter().map(metric).collect();
        let my = class_values[my_index];
        // 班级平均
        let avg = class_values.iter().sum::<f32>() / class_values.len() as f32;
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

/// 把一张学生统计组装成一份可导出的 `SemesterReport`。
fn build_report(
    stats: &StudentSemesterStat,
    dims: [DimensionData; 6],
    classes: &[Class],
    selected_class_id: Option<i32>,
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

    let class_name = classes
        .iter()
        .find(|c| Some(c.id) == selected_class_id)
        .map(|c| c.name.clone())
        .unwrap_or_default();

    SemesterReport {
        student_name: stats.student_name.clone(),
        student_id: stats.student_number.clone(),
        class_name,
        semester: "2026 春季学期".to_string(),
        date: crate::report::semester_pdf::today_iso(),
        overall_comment: overall,
        dimensions: dims,
        warnings,
        trend_data: Vec::new(),
    }
}

/// 根据聚合数据拼出“总评”段落的一句话与平均等级。
fn make_comment(s: &StudentSemesterStat) -> String {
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

/// 中文字体默认路径：项目根目录的 SourceHanSans-Regular.ttf，
/// 若还没有则退回系统自带中文 TTF（见 resolve_cjk_font_path）。
fn default_font_path() -> String {
    resolve_cjk_font_path().unwrap_or_default()
}

/// 把一个 CJK 字体挂进 egui，让界面中文能被正确渲染（否则全变成“□”）。
fn install_cjk_font(cc: &eframe::CreationContext) {
    let Some(font_path) = resolve_cjk_font_path() else {
        return;
    };
    let Ok(bytes) = std::fs::read(&font_path) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("cjk".into(), egui::FontData::from_owned(bytes));
    // 中文排在字体链最后，拉丁字符仍走默认字体，中文字符回退到 cjk
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push("cjk".into());
    }
    cc.egui_ctx.set_fonts(fonts);
}

impl MyApp {
    /// 待确认同事窗口（TOFU）：老师逐个"信任 / 忽略"。
    ///
    /// 只有被信任的同事才会被本机拨号、进入 gossipsub 同步；
    /// "忽略"只是从待确认名单移除，下次扫描见到还会再问一次。
    fn peer_confirm_window(&mut self, ctx: &egui::Context) {
        let hub_tx = self.hub_tx.clone();
        let mut close = false;
        egui::Window::new("⚠️ 发现新同事，是否信任？")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -60.0))
            .show(ctx, |ui| {
                ui.label("以下同事通过局域网扫描发现了本机。确认信任后才会开始同步数据：");
                ui.add_space(6.0);
                if self.hub_pending.is_empty() {
                    ui.label("（没有待确认的同事）");
                    close = true;
                }
                for entry in self.hub_pending.clone() {
                    // 列表项格式："昵称#PeerId"
                    let (name, node_id) = match entry.split_once('#') {
                        Some((n, id)) => (n.to_string(), id.to_string()),
                        None => (entry.clone(), entry.clone()),
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&name).strong());
                        ui.label(
                            egui::RichText::new(
                                node_id.chars().take(16).collect::<String>(),
                            )
                            .small()
                            .weak(),
                        );
                        if ui.button("✅ 信任").clicked() {
                            let _ = hub_tx.try_send(HubCommand::TrustPeer {
                                node_id: node_id.clone(),
                            });
                            self.hub_pending.retain(|e| e != &entry);
                        }
                        if ui.button("忽略").clicked() {
                            let _ = hub_tx.try_send(HubCommand::DismissPeer {
                                node_id: node_id.clone(),
                            });
                            self.hub_pending.retain(|e| e != &entry);
                        }
                    });
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "只信任你认识的同事电脑；不认识的请点「忽略」。数据同步前本机照常工作。",
                    )
                    .small()
                    .weak(),
                );
                if ui.button("关闭").clicked() {
                    close = true;
                }
            });
        if close {
            self.show_peer_confirm = false;
        }
    }

    /// "我的连接信息"窗口：告诉同事怎么找到本机（文本 + 二维码）。
    ///
    /// 二维码内容就是 `IP:端口`（握手端口），同事在"手动添加同事"里输入
    /// 或扫码即可完成一次配置；之后 IP 变了靠网段扫描自动重连。
    fn my_info_window(&mut self, ctx: &egui::Context) {
        egui::Window::new("👥 我的连接信息")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("同事在本机添加你时需要这个地址（握手端口）：");
                ui.add_space(6.0);
                let addrs = crate::p2p::discovery::local_ipv4s();
                if addrs.is_empty() {
                    ui.colored_label(
                        egui::Color32::from_rgb(220, 38, 38),
                        "没有找到可用的局域网网卡（本机离线？）",
                    );
                    return;
                }
                for (ip, _) in &addrs {
                    let text = format!("{ip}:{}", crate::p2p::discovery::P2P_PORT);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&text).monospace().size(16.0));
                        if ui.button("复制").clicked() {
                            ui.ctx().copy_text(text.clone());
                            self.status_message = format!("已复制：{text}");
                        }
                    });
                    ui.add_space(4.0);
                    // 二维码：同事扫码即得地址（29×29 的方块图，够用且离线生成）。
                    if let Some(texture) = qr_texture(ctx, &text) {
                        ui.add(egui::Image::new(&texture).max_size(egui::vec2(160.0, 160.0)));
                    }
                }
                ui.separator();
                ui.label(
                    egui::RichText::new(
                        "同事在状态栏 → 「➕ 添加同事」里输入上面的地址；\n一次配置永久记住（IP 变了会自动重新发现）。",
                    )
                    .small()
                    .weak(),
                );
            });
    }

    /// 手动添加同事：输入对方的 `IP:端口`，握手成功即互相信任并开始同步。
    ///
    /// 适合跨网段/扫描不到的场景（例如两台电脑在不同 VLAN，但 TCP 互通）。
    fn add_peer_window(&mut self, ctx: &egui::Context) {
        egui::Window::new("➕ 添加同事")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("输入同事电脑的地址（对方状态栏 → 我的连接信息 里能查到）：");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("地址：");
                    let resp = ui.text_edit_singleline(&mut self.add_peer_input);
                    if resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && !self.add_peer_input.trim().is_empty()
                    {
                        let addr = self.add_peer_input.trim().to_string();
                        let _ = self
                            .hub_tx
                            .try_send(HubCommand::AddPeerManual { addr });
                        self.status_message = "正在连接同事…（成功后会出现在同事列表）".to_string();
                        self.add_peer_input.clear();
                        self.show_add_peer = false;
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("格式：IP:端口，如 192.168.1.105:4001。\n手动添加视为明确信任，成功后立即开始同步。")
                        .small()
                        .weak(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("确定").clicked() && !self.add_peer_input.trim().is_empty() {
                        let addr = self.add_peer_input.trim().to_string();
                        let _ = self.hub_tx.try_send(HubCommand::AddPeerManual { addr });
                        self.status_message = "正在连接同事…（成功后会出现在同事列表）".to_string();
                        self.add_peer_input.clear();
                        self.show_add_peer = false;
                    }
                    if ui.button("取消").clicked() {
                        self.show_add_peer = false;
                    }
                });
            });
    }

    /// "设置同步文件夹"窗口（通道 B 的唯一配置项）。
    ///
    /// 填一个"所有同事电脑都能读写的目录"（学校共享盘 / 网盘同步目录 / U 盘）：
    /// 本机的离线事件包会写进 `<目录>/inbox/`，同事的包从这里导入并归档到
    /// `imported/`。清空并确定 = 关闭文件同步。配置落盘 `config.json`，
    /// 运行时立即生效，无需重启。
    fn sync_folder_window(&mut self, ctx: &egui::Context) {
        egui::Window::new("📁 设置同步文件夹")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("填一个所有同事电脑都能读写的目录（AP 隔离 / 断网时用它交换数据）：");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("目录：");
                    let resp = ui.text_edit_singleline(&mut self.sync_folder_input);
                    if resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        self.apply_sync_folder();
                        self.show_sync_folder = false;
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "示例：\\\\fileserver\\teacher-share\\drafftink（共享盘）或网盘同步目录。\n\
                         留空 = 关闭文件同步。事件包有 Ed25519 签名，只认已信任同事。"
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("确定").clicked() {
                        self.apply_sync_folder();
                        self.show_sync_folder = false;
                    }
                    if ui.button("取消").clicked() {
                        self.show_sync_folder = false;
                    }
                });
            });
    }

    /// 应用"同步文件夹"设置：写配置 → 通知后台运行时生效 → 立刻试跑一轮导入。
    fn apply_sync_folder(&mut self) {
        let path = self.sync_folder_input.trim().to_string();
        // 1) 配置落盘（下次启动自动带上）。
        let mut cfg = self.config.clone().unwrap_or_else(Config::default_config);
        cfg.sync_folder = if path.is_empty() { None } else { Some(path.clone()) };
        match cfg.save() {
            Ok(()) => self.config = Some(cfg),
            Err(e) => eprintln!("[Config] 写配置失败：{e}（本次运行仍会生效）"),
        }
        // 2) 通知 worker 更新运行时状态，并立即试跑一轮导入（给老师即时反馈）。
        let _ = self
            .hub_tx
            .try_send(HubCommand::SetSyncFolder { path: path.clone() });
        let _ = self.hub_tx.try_send(HubCommand::FileSyncNow);
        self.status_message = if path.is_empty() {
            "已关闭文件同步".to_string()
        } else {
            format!("同步文件夹已设置为：{path}")
        };
    }
}

/// 把文本渲染成二维码贴图（离线生成，29×29 级别的小图）。
fn qr_texture(ctx: &egui::Context, text: &str) -> Option<egui::TextureHandle> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let pixels: Vec<egui::Color32> = colors
        .into_iter()
        .map(|c| match c {
            qrcode::Color::Dark => egui::Color32::BLACK,
            qrcode::Color::Light => egui::Color32::WHITE,
        })
        .collect();
    // egui 0.28 的 ColorImage 只有 size/pixels 两个字段（填充色构造器是单色的）。
    let image = egui::ColorImage {
        size: [width, width],
        pixels,
    };
    Some(ctx.load_texture("peer_qr", image, egui::TextureOptions::NEAREST))
}

impl eframe::App for MyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ---- 0. 首次启动向导：还没选模式就弹窗，确定后写 ./data/config.json ----
        if let Some(wiz) = self.first_run_wizard.as_mut() {
            if let Some(cfg) = wiz.show(ctx) {
                match cfg.save() {
                    Ok(()) => {
                        // 模式在**启动阶段**就定了（P2P 节点、班级订阅都在那时建立），
                        // 所以改模式必须重启才生效。这里故意不改 self.hub_mode：
                        // 状态栏显示的应当是"此刻真正在跑的"模式，而不是刚写进文件里的。
                        self.status_message = match cfg.hub_mode {
                            HubMode::Standalone => "配置已保存：单机模式（重启后生效）".to_string(),
                            HubMode::P2P => "配置已保存：局域网同步（重启后生效）".to_string(),
                        };
                        self.config = Some(cfg);
                        self.first_run_wizard = None;
                    }
                    Err(e) => eprintln!("[Config] 写配置失败：{e}"),
                }
            }
        }

        // ---- 1. 非阻塞地收后台回传的结果，更新到界面上 ----
        while let Ok(event) = self.db_rx.try_recv() {
            match event {
                // 登录/注册结果：成功 → 记住账号并加载他的班级；失败 → 显示错误
                DbEvent::LoginSuccess { user } | DbEvent::RegisterSuccess { user } => {
                    // 先取出 id，再把整个账号移进 current_user（顺序反了会报“值已移动”）
                    let tid = user.id;
                    let name = user.display_name.clone();
                    self.current_user = Some(user);
                    self.auth_error = None;
                    self.status_message = format!("欢迎回来，{name}");
                    // 每次登录都重新拉这个老师自己的班级列表
                    self.send_command(DbCommand::GetClasses { teacher_id: tid });
                }
                DbEvent::LoginFailed { reason } | DbEvent::RegisterFailed { reason } => {
                    self.auth_error = Some(reason);
                }
                DbEvent::ClassesLoaded(classes) => {
                    self.classes = classes;
                    self.status_message = format!("已加载 {} 个班级", self.classes.len());
                }
                // 班级数据一口气回传：装进当前激活的那个班级标签自己的 class_data
                DbEvent::AllSubmissionsLoaded {
                    students,
                    assignments,
                    submissions,
                } => {
                    let matrix: HashMap<(i32, i32), Submission> = submissions
                        .into_iter()
                        .map(|mut s| {
                            if s.status.is_empty() {
                                s.status = "未录".to_string();
                            }
                            ((s.assignment_id, s.student_id), s)
                        })
                        .collect();
                    // 只装进“当前激活的”班级标签（发起加载的那个标签）
                    let mut loaded_class_id: Option<i32> = None;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        if let TabContent::Class { class_id } = tab.content {
                            loaded_class_id = Some(class_id);
                            tab.class_data = Some(ClassTabData {
                                class_id,
                                students: students.clone(),
                                assignments: assignments.clone(),
                                matrix: matrix.clone(),
                                dirty_matrix: HashMap::new(),
                                semester_stats: None,
                                show_correction_panel: false,
                                show_add_assignment_dialog: false,
                                new_assignment_date: String::new(),
                                new_assignment_content: String::new(),
                                new_assignment_exam_type: crate::db::ExamType::Regular,
                                grid_scroll_x: 0.0,
                                score_edits: HashMap::new(),
                                show_warning_detail: None,
                                grid_state: Default::default(),
                            });
                        }
                    }
                    self.status_message = format!(
                        "已加载班级：{} 名学生、{} 次作业",
                        students.len(),
                        assignments.len()
                    );
                    // 班级数据到位后立刻算一轮预警：重启后/首次进班圆点直接上色，
                    // 不用等老师手动点「🔄 刷新预警」（此前重启后圆点全灰就是漏了这一步）。
                    if let Some(class_id) = loaded_class_id {
                        self.refresh_warnings(class_id);
                    }
                }
                DbEvent::SemesterStatsLoaded(stats) => {
                    // 把这份统计存进“当前激活班级标签”自己的 semester_stats，
                    // 这样每个班导出 PDF 用的都是自己的一份，互相不串
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        if let TabContent::Class { .. } = tab.content {
                            if let Some(td) = tab.class_data.as_mut() {
                                td.semester_stats = Some(SemesterStats { per_student: stats });
                            }
                        }
                    }
                    // 默认导出第一个学生
                    if self.selected_student_id.is_none() {
                        if let Some(list) = self.class_stats_snapshot() {
                            self.selected_student_id = list.first().map(|s| s.student_id);
                        }
                    }
                    let n = self
                        .tabs
                        .get(self.active_tab)
                        .and_then(|t| t.class_data.as_ref())
                        .and_then(|d| d.semester_stats.as_ref())
                        .map(|s| s.per_student.len())
                        .unwrap_or(0);
                    self.status_message = format!("已汇总 {n} 名学生的学期统计");
                }
                DbEvent::StudentsImported {
                    class_id,
                    count,
                    skipped,
                } => {
                    // 找到这个班级的标签，标记需要重新加载（class_data 置 None 会自动刷新）
                    if let Some(tab) = self.tabs.iter_mut().find(|t| {
                        matches!(
                            &t.content,
                            TabContent::Class { class_id: cid } if *cid == class_id
                        )
                    }) {
                        tab.class_data = None;
                    }
                    // 让后台重新打包该班数据回来；新增了学生，学期统计也要重算
                    self.send_command(DbCommand::GetAllSubmissionsByClass { class_id });
                    self.send_command(DbCommand::GetSemesterStats { class_id });
                    self.status_message = if skipped > 0 {
                        format!(
                            "导入完成：新导入 {count} 名，自动跳过 {skipped} 条重复学号，正在刷新..."
                        )
                    } else {
                        format!("成功导入 {count} 名学生，正在刷新...")
                    };
                }
                DbEvent::ImportFailed { message } => {
                    self.status_message = format!("导入失败：{message}");
                }
                DbEvent::AssignmentAdded { assignment } => {
                    // 把新作业追加到当前激活班级的标签里，并为每个学生补一格默认“未交”
                    {
                        let tab = self.tabs.get_mut(self.active_tab);
                        if let Some(tab) = tab {
                            if let TabContent::Class { .. } = tab.content {
                                if let Some(td) = tab.class_data.as_mut() {
                                    td.assignments.push(assignment.clone());
                                    for st in &td.students {
                                        let key = (assignment.id, st.id);
                                        td.matrix.entry(key).or_insert_with(|| Submission {
                                        assignment_id: assignment.id,
                                        student_id: st.id,
                                        status: "未交".to_string(),
                                        score: None,
                                        correction_status: "无需订正".to_string(),
                                        wrong_questions: None,
                                    });
                                    }
                                }
                            }
                            tab.dirty = true;
                        }
                    }
                    self.status_message =
                        format!("已添加作业：{} {}", assignment.date, assignment.title);
                }
                DbEvent::OperationComplete { success, message } => {
                    self.status_message = if success {
                        message
                    } else {
                        format!("失败：{message}")
                    };
                }
                // 单次作业的事件在重构后不再使用，忽略即可
                _ => {}
            }
        }

        // 还没登录：只画登录/注册窗，藏起整个主界面（等 Login/Register 事件把 current_user 填上）
        //
        // 【"记住我"扩展点】将来要做自动登录时，在这一行之前读取本地会话文件
        // （例如 ~/.drafftink/session.json），若存在且有效就把 current_user 填好，
        // 从而跳过这个分支直接进主界面；登出时（self.logout()）负责删掉该文件。
        // 注意：只存 user_id，严禁明文存密码；文件需加读写权限保护。
        if self.current_user.is_none() {
            render_auth(ctx, self);
            return;
        }

        // ---- 1.5 处理中枢回传的事件（预警 + 连接状态） ----
        while let Ok(ev) = self.hub_rx.try_recv() {
            match ev {
                HubEvent::ConnectionChanged(ok) => {
                    self.hub_connected = ok;
                    self.status_message = if ok {
                        if self.hub_mode.is_p2p() {
                            "局域网同步已就绪".to_string()
                        } else {
                            "单机模式：数据与预警全在本机".to_string()
                        }
                    } else {
                        // 降级不是故障：把"连不上同事"和"发不出去"合并成同一句话。
                        "同步通道不可用：预警改按本机数据计算（同事上线后自动补齐）".to_string()
                    };
                }
                HubEvent::PeersUpdated { count, names, pending } => {
                    self.hub_peer_count = count;
                    self.hub_peer_names = names;
                    self.hub_pending = pending;
                }
                HubEvent::FileSyncUpdated { at, received, sent } => {
                    self.file_sync = Some(FileSyncState { at, received, sent });
                }
                HubEvent::AcknowledgeFailed { message } => {
                    self.status_message = message;
                }
                HubEvent::WarningsUpdated { warnings } => {
                    // 刷新完成：把工具栏的「正在刷新预警...」覆盖成结果，
                    // 否则这条提示会永远挂在状态栏上（没有人清它）。
                    self.status_message = if warnings.is_empty() {
                        "预警已刷新：本班暂无预警（缺交≥2 或成绩下滑才会触发）".to_string()
                    } else {
                        let open = warnings.iter().filter(|w| w.status == "Open").count();
                        format!(
                            "预警已刷新：共 {} 条，其中 {} 条未处理（状态栏右侧看 🔴 名单）",
                            warnings.len(),
                            open
                        )
                    };
                    // 按本地学生 id 分组缓存，方便界面上按学生行找预警
                    let mut grouped: HashMap<i32, Vec<LocalWarning>> = HashMap::new();
                    for w in warnings {
                        grouped.entry(w.student_id).or_default().push(w);
                    }
                    self.student_warnings = grouped;
                }
            }
        }

        // ---- 1.6 同步后台存活监测：它一死，预警/圆点就永远停在旧值且毫无声息 ----
        if let Some(h) = &self.hub_worker {
            if h.is_finished() {
                self.hub_worker = None;
                self.status_message =
                    "⚠️ 同步/预警后台已停止（圆点不会再更新）——请重启软件；若复现请保留控制台日志反馈"
                        .to_string();
            }
        }

        // ---- 1.7 异步事件心跳：后台（db worker / hub worker）随时会推事件，
        // 而 egui 只在有输入时重绘——不留心跳的话，预警/状态栏要等鼠标动一下才更新。
        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        // ---- 2. 底部状态栏：当前老师 + 最近结果 + 中枢红绿灯 + 登出 ----
        let teacher_name = self
            .current_user
            .as_ref()
            .map(|u| u.display_name.clone())
            .unwrap_or_default();
        let warning_sum = self.active_warning_summary();
        let mut do_logout = false;
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("👩‍🏫").size(16.0));
                ui.label(format!("老师：{teacher_name}"));
                ui.separator();
                ui.label(egui::RichText::new(self.mode_label()).weak());
                ui.separator();
                ui.label("状态：");
                ui.label(&self.status_message);
                ui.separator();
                let (dot, text) = if self.hub_connected {
                    (
                        egui::Color32::from_rgb(90, 200, 90),
                        if self.hub_mode.is_p2p() {
                            "同步 ✅ 同事在线"
                        } else {
                            "本地 ✅ 可用"
                        },
                    )
                } else {
                    (
                        egui::Color32::from_rgb(230, 180, 60),
                        "同步 ⚠️ 未发现同事",
                    )
                };
                let hover = if self.hub_mode.is_p2p() && !self.hub_peer_names.is_empty() {
                    format!("在线同事：{}", self.hub_peer_names.join("、"))
                } else if self.hub_connected {
                    "预警按本机数据计算；同事上线后自动合并同事的数据".to_string()
                } else {
                    "未发现同事（不在同一网段/同事没开机）：不影响使用，数据与预警全在本机".to_string()
                };
                let dot_resp = ui
                    .allocate_response(egui::vec2(10.0, 10.0), egui::Sense::hover())
                    .on_hover_text(hover);
                ui.painter().circle_filled(dot_resp.rect.center(), 5.0, dot);
                ui.label(text);
                // 本班预警汇总（只在开着班级表格时显示）
                if let Some((total, open, high)) = warning_sum {
                    ui.separator();
                    ui.label(format!(
                        "本班 {total} 人 | ⚠️ {open} 人有未处理预警 | 🔴 {high} 高危"
                    ));
                }

                // ---- P2P 同事管理（只在实际组网时显示）----
                if self.hub_mode.is_p2p() {
                    ui.separator();
                    if ui.button("🔄 刷新").clicked() {
                        // 手动触发一轮 TCP 网段扫描 + 一轮离线包导入；
                        // 失败也不打扰老师（心跳会报状态）。
                        let _ = self.hub_tx.try_send(HubCommand::RescanPeers);
                        let _ = self.hub_tx.try_send(HubCommand::FileSyncNow);
                        self.status_message = "正在扫描局域网内的同事 / 同步离线包…".to_string();
                    }
                    if ui.button("👥 我的连接信息").clicked() {
                        self.show_my_info = !self.show_my_info;
                    }
                    if ui.button("➕ 添加同事").clicked() {
                        self.show_add_peer = !self.show_add_peer;
                    }
                    if ui.button("📁 设置同步文件夹").clicked() {
                        // 预填当前配置值，老师看得见改的是什么。
                        self.sync_folder_input = self
                            .config
                            .as_ref()
                            .and_then(|c| c.sync_folder.clone())
                            .unwrap_or_default();
                        self.show_sync_folder = !self.show_sync_folder;
                    }
                    if !self.hub_pending.is_empty() {
                        let n = self.hub_pending.len();
                        let btn = ui.add(egui::Button::new(
                            egui::RichText::new(format!("⚠️ {n} 位待确认"))
                                .color(egui::Color32::from_rgb(180, 83, 9)),
                        ));
                        if btn.clicked() {
                            self.show_peer_confirm = true;
                        }
                    }
                }

                ui.separator();
                if ui.button("登出").clicked() {
                    do_logout = true;
                }
            });
        });
        if do_logout {
            self.logout();
        }

        // ---- 2.5 待确认同事（TOFU）：老师在这里点"信任"才开始同步 ----
        if self.show_peer_confirm {
            self.peer_confirm_window(ctx);
        }
        if self.show_my_info {
            self.my_info_window(ctx);
        }
        if self.show_add_peer {
            self.add_peer_window(ctx);
        }
        if self.show_sync_folder {
            self.sync_folder_window(ctx);
        }

        // ---- 3. 顶部标签栏 ----
        egui::TopBottomPanel::top("tab_bar").show(ctx, |ui| {
            crate::ui::tabs::show_tab_bar(ui, self);
        });

        // ---- 4. 内容区：按当前是“主页”还是“班级维度表”来分派 ----
        let content = self.tabs.get(self.active_tab).map(|t| t.content.clone());
        match content {
            Some(TabContent::Home) => crate::ui::tabs::show_home(ctx, self),
            Some(TabContent::Class { .. }) => {
                // 班级标签：先画导出工具栏（只依赖全局统计），再画多维表格（只依赖该标签自己的数据）
                self.class_export_bar(ctx);
                // 用“直接字段借用”取班级数据：tabs / status_message / hub 通道 是不同字段，可同时借用
                let db_tx = self.db_tx.clone();
                let hub_tx = self.hub_tx.clone();
                if let Some(class_data) = self
                    .tabs
                    .get_mut(self.active_tab)
                    .and_then(|t| t.class_data.as_mut())
                {
                    crate::ui::grid_view::show_class_view(
                        ctx,
                        class_data,
                        &db_tx,
                        &hub_tx,
                        &self.student_warnings,
                        self.hub_connected,
                        &mut self.status_message,
                    );
                }
            }
            None => crate::ui::tabs::show_home(ctx, self),
        }
    }
}