//! 命令通道：UI（前端）和数据库后台 worker（后台）之间的“对讲机”。
//!
//! 大白话：界面不能卡住，所以把数据库活儿打包成一张张“小纸条”（`DbCommand`）
//! 递给后台去做；后台做完再把答案（`DbEvent`）传回来。
//! 前台只管接单和看结果，不用干等。

use crate::db::models::{
    Assignment, Class, ExamType, LocalWarning, Student, StudentSemesterStat, Submission, User,
};

/// 阶段 0 抽出的 UI 无关门面（可测试，egui / Tauri 共用）。
pub mod facade;

/// UI 发给数据库后台的命令
/// 说明：部分命令（ImportStudents / CreateAssignment / 单班查询）是为后续界面预留的，
/// 目前入口还没做成按钮，所以加 `allow(dead_code)` 免得每次编译都提示。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum DbCommand {
    /// 新建一个班级（归属当前登录的老师）
    AddClass {
        teacher_id: i32,
        name: String,
    },
    /// 获取当前登录老师的全部班级列表
    GetClasses {
        teacher_id: i32,
    },
    /// 删除一个班级（级联删其学生/作业/提交；门面 `delete_class` 用）
    DeleteClass {
        class_id: i32,
    },
    /// 用用户名+密码登录，返回账号信息
    LoginUser {
        username: String,
        password: String,
    },
    /// 注册一位新老师账号（用户名唯一，密码加密后入库）
    RegisterUser {
        username: String,
        password: String,
        display_name: String,
    },
    /// 往某个班级批量导入学生（学号, 姓名）
    ImportStudents {
        class_id: i32,
        students: Vec<(String, String)>,
    },
    /// 从 xlsx 文件批量导入学生到此班级（worker 自己读取文件）
    ImportStudentsFromXlsx {
        class_id: i32,
        file_path: String,
    },
    /// 新增一次作业（由“添加作业”弹窗触发）
    AddAssignment {
        class_id: i32,
        date: String,
        content: String,
        /// 该次作业/考试的类型（决定同步到中枢时按哪种难度归一化）
        exam_type: ExamType,
    },
    /// 新增一次作业（预留，尚未接界面）
    CreateAssignment {
        class_id: i32,
        date: String,
        subject: String,
        title: String,
        exam_type: ExamType,
    },
    /// 保存一条交作业明细（成绩/状态/错题）
    SaveSubmission {
        assignment_id: i32,
        student_id: i32,
        status: String,
        score: Option<String>,
        correction_status: String,
        wrong_questions: Option<String>,
        grade_level: Option<String>,
    },
    /// 获取某个班级的全部学生
    GetStudentsByClass {
        class_id: i32,
    },
    /// 获取某个班级的全部作业
    GetAssignmentsByClass {
        class_id: i32,
    },
    /// 获取某次作业的全部提交明细
    GetSubmissionsByAssignment {
        assignment_id: i32,
    },
    /// 一次性取出某个班级所有作业的所有提交明细（供多维表格横向展示）
    GetAllSubmissionsByClass {
        class_id: i32,
    },
    /// 汇总某班级整个学期的每名学生统计（供学期末总评使用）
    GetSemesterStats {
        class_id: i32,
    },
}

/// 数据库后台回传给 UI 的结果
/// 单班/单次作业载荷的部分字段暂由界面用 `_` 忽略（详见顶部预留说明）。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum DbEvent {
    /// 登录成功：回传这位老师的账号信息
    LoginSuccess { user: User },
    /// 登录失败：原因（用户名或密码错误等）
    LoginFailed { reason: String },
    /// 注册成功：回传新建的账号信息
    RegisterSuccess { user: User },
    /// 注册失败：原因（用户名已存在、密码太短等）
    RegisterFailed { reason: String },
    /// 班级列表已经取到
    ClassesLoaded(Vec<Class>),
    /// 学生列表已经取到
    StudentsLoaded(Vec<Student>),
    /// 作业列表已经取到
    AssignmentsLoaded(Vec<Assignment>),
    /// 提交明细已经取到
    SubmissionsLoaded(Vec<Submission>),
    /// 整个班级一次载入完成：学生 + 作业 + 全部分提交（多维表格用，一次回传）
    AllSubmissionsLoaded {
        students: Vec<Student>,
        assignments: Vec<Assignment>,
        submissions: Vec<Submission>,
    },
    /// 学期聚合统计已经取到
    SemesterStatsLoaded(Vec<StudentSemesterStat>),
    /// 从 xlsx 导入学生成功：哪些班级 + 实际插入多少行 + 因重复学号跳过多少行
    StudentsImported {
        class_id: i32,
        count: usize,
        skipped: usize,
    },
    /// 导入失败：错误说明（文件打不开、格式不合等）
    ImportFailed { message: String },
    /// 新增作业成功：回传新插入的作业（含自增 id，界面据此追加一列）
    AssignmentAdded { assignment: Assignment },
    /// 某项操作完成：成功与否 + 提示信息
    OperationComplete {
        success: bool,
        message: String,
    },
}

// ---------- 学生画像中枢（school-hub）命令与事件 ----------

/// 一批里单条“成绩/缺交”内容，供中枢一次并发同步。
#[derive(Debug, Clone)]
pub struct HubSyncItem {
    /// 用哪个学生的学号当作中枢的 student_id
    pub student_number: String,
    /// 这次作业的真实 id（转成字符串传给中枢，预警能点名是哪次作业）
    pub assignment_id: String,
    /// 这次作业/考试的类型（较低难度如模考，成绩要按难度打折再和班平均比较）
    pub exam_type: crate::db::models::ExamType,
    /// `Some(分)` → 发布成绩事件；`None` → 记录缺交事件
    pub score: Option<f32>,
}

/// UI 发给中枢后台的命令。
#[derive(Debug, Clone)]
pub enum HubCommand {
    /// 一次保存时把一批“成绩/缺交”同步给中枢（worker 用 `join_all` 并发发布）
    SyncBatch { items: Vec<HubSyncItem> },
    /// 【信任】一位待确认同事（TOFU）：写入 peers.json，立刻拨号开始同步。
    TrustPeer { node_id: String },
    /// 【忽略】一位待确认同事：从待确认名单移除（下次见到会再问一次）。
    DismissPeer { node_id: String },
    /// 手动触发一轮网段扫描（状态栏“🔄 刷新同事”）。
    RescanPeers,
    /// 【手动添加同事】：对 `addr`（形如 `192.168.1.105:4001`）做握手，
    /// 成功即写入信任名单并拨号（老师亲手填的地址 = 明确表达信任）。
    AddPeerManual { addr: String },
    /// 【设置共享交换目录】（通道 B：离线事件包）。空串 = 关闭文件同步。
    /// worker 更新运行时状态并立刻试跑一轮导入；配置持久化由 UI 侧完成。
    SetSyncFolder { path: String },
    /// 手动跑一轮离线包导入（状态栏"🔄 立即同步"）。
    FileSyncNow,
    /// 拉取并缓存某个班级的中枢预警（Open 为主），顺带把连接状态回传 UI。
    /// `class_id` 决定只关心这个班的学生，界面按学生本地 id 上色。
    RefreshWarnings {
        class_id: i32,
    },
    /// 确认（ack）中枢的一条预警：POST /api/warnings/{id}/ack，
    /// 成功后把本地缓存的状态改成 Acknowledged，再重新拉这份班级的预警让圆点变绿。
    AcknowledgeWarning {
        class_id: i32,
        warning_id: String,
    },
}

/// 中枢后台回传给 UI 的事件。
#[derive(Debug, Clone)]
pub enum HubEvent {
    /// 某个班级的预警刷新好了（已按本地学生 id 存进 local_warnings）。
    /// 界面据此把圆点上色（Open 高红 / Open 中黄 / 全确认绿 / 无灰）。
    WarningsUpdated {
        warnings: Vec<LocalWarning>,
    },
    /// 同步通道状态变化（true = 同事在线、可广播；false = 同步通道不可用，
    /// 预警此时**仍按本机数据照常计算**，只是拿不到同事的数据）。
    ConnectionChanged(bool),
    /// 当前已连上的同事（P2P 状态栏显示"已连 N 位同事"与名字）。
    /// `names` 优先是同事的昵称（来自上线宣告），拿不到就是"同事 <PeerId前8位>"。
    /// `pending` 是待确认（TOFU）同事的"昵称#PeerId"列表，状态栏据此提示老师确认。
    PeersUpdated {
        count: usize,
        names: Vec<String>,
        pending: Vec<String>,
    },
    /// 确认预警失败：message 供界面弹提示（"确认失败，请重试"）
    AcknowledgeFailed { message: String },
    /// 离线事件包（通道 B）导入完成。`at` 是完成时刻（HH:MM），`received`
    /// 是新应用的条数，`sent` 是自上次汇报以来导出的离线包数。
    /// 界面据此显示 `📦 文件同步模式（上次同步：…，收 N / 发 M）`。
    FileSyncUpdated {
        at: String,
        received: usize,
        sent: u64,
    },
}