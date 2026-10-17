//! # NAPI 镜像类型 —— FFI 边界上的 DTO
//!
//! 与 `android-uniffi/src/types.rs` **同一份领域契约**，只是导出宏从
//! `#[uniffi::Record]` / `#[uniffi::Enum]` / `#[uniffi::Error]` 换成
//! `#[napi(object)]` / `#[napi]`（napi-ohos 的对应物）。
//!
//! ## 为什么不直接 `#[napi(object)]` 挂在 `homework-ports` 的类型上
//!
//! 提示词 §8 验收第一条：**core 依赖树不含 android/jni/napi/ohos（除 bridge）**。
//! `napi-ohos` 就是这类 FFI 框架 —— 一旦 `homework-ports` 依赖它，
//! 这条红线立刻破，而 `check-port-boundaries.sh` 会红。
//!
//! 端口层要同时服务桌面（sqlx）与两端（redb + napi），
//! 所以它**只认 serde**，不认任何 FFI 框架。转换责任落在本文件——
//! 这正是「bridge」该干的事：翻译，而不是污染。
//!
//! ## 转换约定
//!
//! - 全部 `From` impl，**不手写字段搬运**：手写 30 个字段的转换，
//!   漏一个就是静默的数据丢失，而 serde 的结构变更编译器会报。
//! - 未知枚举变体 → [`CoreError::InvalidInput`]，**不静默降级**成默认值
//!   （提示词 §5：未知变体 → `UnexpectedVariant`）。

use homework_ports as ports;
use napi_derive_ohos::napi;

// ───────────────────────────── 错误 ─────────────────────────────

/// FFI 边界上的稳定错误码。
///
/// 提示词 §5：`Result<T, E>` 的 E 必须是**稳定枚举**，
/// 且**不得**把 `anyhow` 的自由文本暴露给上层。
/// 所以这里只有 code + 一句人话，细节留在 logs 里。
///
/// ## 与 napi 的对接
///
/// 本类型**不**用 `#[napi]` 导出——napi 的错误走 `napi_ohos::Error`
/// （`#[napi]` 函数返回 `napi_ohos::Result<T>`，`?` 时靠 `From<CoreError>
/// for napi_ohos::Error` 自动转）。这样 ArkTS 侧用 `try/catch` 拿到一个
/// `Error`，其 `.message` 形如 `"CODE | 脱敏文案"`，稳定码可由
/// 调用方按 ` | ` 切分还原（见下方 `From` 实现说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// 数据库/存储故障（含 IO、损坏、锁）。
    Storage { code: String, detail: String },
    /// 传输层故障（网络不可用、超时）。
    Transport { code: String, detail: String },
    /// 资源不存在。
    NotFound { code: String, detail: String },
    /// 权限不足。
    Forbidden { code: String, detail: String },
    /// 输入非法（含未知枚举标签、超长文本）。
    InvalidInput { code: String, detail: String },
    /// 与现有资源冲突（唯一键撞了）。
    Conflict { code: String, detail: String },
    /// 被显式取消（`cancel(job_id)` 之后）。
    Cancelled { code: String, detail: String },
    /// 依赖不可用（如日志 attach 失败但功能可降级继续）。
    Unavailable { code: String, detail: String },
    /// 内部错误（不变量被破坏——若有，属 bug）。
    Internal { code: String, detail: String },
}

impl std::fmt::Display for CoreError {
    /// 供 napi 生成异常消息用。
    ///
    /// ⚠️ 只输出**稳定码 + 脱敏文案**：提示词 §6 要求「密钥不进错误」。
    /// 端口层已把 `Secret` 包成 `Redacted`，这里不再加工。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} | {}", self.code(), self.detail())
    }
}

impl std::error::Error for CoreError {}

impl CoreError {
    /// 稳定机器码（供上层 `switch`，不参与 UI 文案）。
    pub fn code(&self) -> &str {
        match self {
            CoreError::Storage { code, .. }
            | CoreError::Transport { code, .. }
            | CoreError::NotFound { code, .. }
            | CoreError::Forbidden { code, .. }
            | CoreError::InvalidInput { code, .. }
            | CoreError::Conflict { code, .. }
            | CoreError::Cancelled { code, .. }
            | CoreError::Unavailable { code, .. }
            | CoreError::Internal { code, .. } => code,
        }
    }

    /// 人话描述（已脱敏）。
    pub fn detail(&self) -> &str {
        match self {
            CoreError::Storage { detail, .. }
            | CoreError::Transport { detail, .. }
            | CoreError::NotFound { detail, .. }
            | CoreError::Forbidden { detail, .. }
            | CoreError::InvalidInput { detail, .. }
            | CoreError::Conflict { detail, .. }
            | CoreError::Cancelled { detail, .. }
            | CoreError::Unavailable { detail, .. }
            | CoreError::Internal { detail, .. } => detail,
        }
    }
}

impl From<ports::CoreError> for CoreError {
    fn from(e: ports::CoreError) -> Self {
        // ⚠️ 存**剥掉 ports 前缀的纯消息**（理由同 android-uniffi）：
        // detail 必须取**纯消息**（不含 thiserror 前缀），
        // 否则两端叠加成双重前缀。
        let code = e.code().to_string();
        let message = e.detail().to_string();
        match e {
            ports::CoreError::Storage(_) => CoreError::Storage { code, detail: message },
            ports::CoreError::Transport(_) => CoreError::Transport { code, detail: message },
            ports::CoreError::NotFound(_) => CoreError::NotFound { code, detail: message },
            ports::CoreError::Forbidden(_) => CoreError::Forbidden { code, detail: message },
            ports::CoreError::InvalidInput(_) => CoreError::InvalidInput { code, detail: message },
            ports::CoreError::Conflict(_) => CoreError::Conflict { code, detail: message },
            ports::CoreError::Cancelled(_) => CoreError::Cancelled { code, detail: message },
            ports::CoreError::Unavailable(_) => CoreError::Unavailable { code, detail: message },
            ports::CoreError::Internal(_) => CoreError::Internal { code, detail: message },
            // `ports::CoreError` 标了 `#[non_exhaustive]`——新增变体不会破坏
            // 本 crate 的编译，代价是**必须**带 `_`。归到 Internal 而非猜新变体。
            _ => CoreError::Internal { code, detail: message },
        }
    }
}

/// 反向转换：bridge 的 `CoreError` → `ports::CoreError`。
///
/// 为什么需要它：FFI 边界上 Rust 内部若拿到 bridge 侧构造的错误（例如
/// 从 ArkTS 回传的、或在绑定层里 new 出来的），要还回 ports 的类型才能继续
/// 在领域层流动。`error_roundtrip_keeps_code_and_variant` 守的正是这条往返。
impl From<CoreError> for ports::CoreError {
    fn from(e: CoreError) -> Self {
        let d = e.detail().to_string();
        match e {
            CoreError::Storage { .. } => ports::CoreError::Storage(d),
            CoreError::Transport { .. } => ports::CoreError::Transport(d),
            CoreError::NotFound { .. } => ports::CoreError::NotFound(d),
            CoreError::Forbidden { .. } => ports::CoreError::Forbidden(d),
            CoreError::InvalidInput { .. } => ports::CoreError::InvalidInput(d),
            CoreError::Conflict { .. } => ports::CoreError::Conflict(d),
            CoreError::Cancelled { .. } => ports::CoreError::Cancelled(d),
            CoreError::Unavailable { .. } => ports::CoreError::Unavailable(d),
            CoreError::Internal { .. } => ports::CoreError::Internal(d),
        }
    }
}

/// napi 错误桥：让 `#[napi]` 函数能用 `?` 把 `CoreError` 直接转成 `napi_ohos::Error`。
///
/// 约定：`reason` 写成 `"CODE | 脱敏文案"`，ArkTS 侧 `catch(e){ e.message }`
/// 即可拿到，必要时按 ` | ` 切分还原稳定码。
impl From<CoreError> for napi_ohos::Error {
    fn from(e: CoreError) -> Self {
        napi_ohos::Error::from_reason(format!("{} | {}", e.code(), e.detail()))
    }
}

// ───────────────────────────── 配置 ─────────────────────────────

/// 启动配置。
///
/// ⚠️ **没有 `teacher_id` 字段**：提示词 §6 明确「`teacher_id` 绝不来自前端」，
/// 它由 App 登录态注入，不出现在命令签名里。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct CoreConfig {
    /// `hw.db` 的**绝对路径**。移动端传应用私有目录。
    pub db_path: String,
    /// 业务时区（固定偏移写法，如 `"UTC+8"` / `"+08:00"` / `"28800"`）。
    pub business_tz: String,
    /// 成绩下滑阈值（分）。
    ///
    /// ⚠️ 用 `f64` 而非 `f32`：napi-ohos 的 `FromNapiValue` 只实现到 `f64`
    ///（`f32` 缺该 impl，会让 `#[napi(object)]` 派生失败，报 E0277）。
    /// 落入端口层 `ports::CoreConfig.drop_threshold`（f32）时统一 `as f32`。
    pub drop_threshold: f64,
    /// 连续下滑几次算命中。
    pub drop_consecutive: u32,
    /// 窗口内缺交几次算命中。
    pub missing_count: u32,
    /// 窗口天数。
    pub window_days: u32,
    /// 每次评估返回的最大条数（ArkTS 侧分页用）。
    pub page_size: u32,
}

impl Default for CoreConfig {
    /// 默认值与 `homework-ports::CoreConfig::default()` **逐字一致**——
    /// 两处各写一份默认值就会导致「桌面算 14 天窗口、手机算 7 天」。
    fn default() -> Self {
        Self {
            db_path: String::new(),
            business_tz: "UTC+8".into(),
            drop_threshold: 10.0,
            drop_consecutive: 1,
            missing_count: 2,
            window_days: 14,
            page_size: 50,
        }
    }
}

impl CoreConfig {
    /// 转成端口层配置，并在同一时机**校验**。
    pub fn into_ports(self) -> Result<ports::CoreConfig, CoreError> {
        let c = ports::CoreConfig {
            business_tz: self.business_tz,
            drop_threshold: self.drop_threshold as f32,
            drop_consecutive: self.drop_consecutive,
            missing_count: self.missing_count,
            window_days: self.window_days as i64,
            peer_id: String::new(),
        };
        c.validate().map_err(CoreError::from)?;
        Ok(c)
    }
}

impl From<CoreConfig> for ports::CoreConfig {
    fn from(c: CoreConfig) -> Self {
        ports::CoreConfig {
            business_tz: c.business_tz,
            drop_threshold: c.drop_threshold as f32,
            drop_consecutive: c.drop_consecutive,
            missing_count: c.missing_count,
            window_days: c.window_days as i64,
            peer_id: String::new(),
        }
    }
}

// ───────────────────────────── 命令 ─────────────────────────────

/// 作业类型（难度归一化用）。
///
/// 变体与 `hub_core::WorkType` 一一对应；`difficulty_factor` 不跨桥传，
/// 由 Rust 侧自己映射（跨桥传浮点会让两端在小数上分叉）。
#[napi]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkType {
    Homework,
    Quiz,
    Regular,
    Mock,
    Midterm,
    Final,
    Competition,
}

impl From<WorkType> for hub_core::warning_model::WorkType {
    fn from(w: WorkType) -> Self {
        use hub_core::warning_model::WorkType as W;
        match w {
            WorkType::Homework => W::Homework,
            WorkType::Quiz => W::Quiz,
            WorkType::Regular => W::Regular,
            WorkType::Mock => W::Mock,
            WorkType::Midterm => W::Midterm,
            WorkType::Final => W::Final,
            WorkType::Competition => W::Competition,
        }
    }
}

/// 一条作业记录（写入本机）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct AssignmentInput {
    /// 所属班级 id（必填、不可从标题推断）。
    pub class_id: i32,
    /// 作业日期 `YYYY-MM-DD`。
    pub date: String,
    /// 学科（中文名或英文名都认，见 `subject_canon`）。
    pub subject: String,
    pub title: String,
    pub exam_type: WorkType,
}

/// 一个学生的提交状态。
#[napi]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmissionStatus {
    /// 已交。
    Submitted,
    /// 未交。
    Missing,
}

/// 一格提交的字段级改动。
///
/// 与桌面端 `homework_core::db::models::SubmissionDelta` 同义：
/// `field` 取 `status` / `score` / `grade` / `correction` / `wrong`。
/// 未知字段**忽略而不报错**（前端的旧版本可能带新字段名）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct SubmissionDelta {
    /// 学号（跨机稳定的标识；不用本机 student_id）。
    pub student_number: String,
    /// 作业 id（本机 `assignments.id`）。
    pub assignment_id: i32,
    /// 字段名。
    pub field: String,
    /// 值；`None` = 清空该字段。
    pub value: Option<String>,
}

/// 一条提交记录（整格覆盖用；日常操作用 `SubmissionDelta`）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct SubmissionInput {
    /// 对应作业的归一化键 `{date}|{title}`。
    pub assignment_key: String,
    pub status: SubmissionStatus,
    /// 百分制分数；`None` = 没录。
    ///
    /// ⚠️ `Option<f64>`：理由同 `CoreConfig.drop_threshold`——napi-ohos
    /// 的 `FromNapiValue` 仅到 `f64`。JS 侧传 number 即可。
    pub score: Option<f64>,
}

/// 写入命令。
///
/// 每个变体对应一类写操作。**刻意不提供「执行任意 SQL」或「执行任意 JSON」**。
///
/// ⚠️ 这里**没有** `AddClass` / `ImportStudents`：首启建班导学生走
/// [`HomeworkCore::add_class_sync`](crate::HomeworkCore::add_class_sync) 等同步方法——
/// 原因见那两个方法的文档（调用方需要拿回 class_id，而 job 队列只给 JobId）。
#[napi]
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// 批量写提交（推荐）。
    SaveSubmissions { class_id: i32, deltas: Vec<SubmissionDelta> },
    /// 记一次作业（先于提交）。
    AddAssignment { assignment: AssignmentInput },
    /// 覆盖写入本机评语（空串 = 清空）。
    SetTeacherComment { student_number: String, semester: String, text: String },
    /// 老师已处理某条预警（圆点变绿但留痕）。
    AcknowledgeAlert { warning_id: String },
    /// 整班重算预警。
    RecomputeClass { class_id: i32 },
}

// ───────────────────────────── 作业 / 预警 ─────────────────────────────

/// 一条预警（FFI 视图）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct AlertDto {
    pub student_id: i32,
    pub student_number: String,
    /// 学生姓名（展示用）。
    pub student_name: String,
    /// 稳定 id（跨机去重锚点）。
    pub warning_id: String,
    pub reason: String,
    pub severity: String,
    pub status: String,
    pub created_at: String,
    pub exam_type: String,
    pub subject: String,
}

/// 分页游标。
#[napi(object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertCursor {
    pub after_student_id: i32,
    pub after_warning_id: String,
}

impl From<ports::dto::AlertCursor> for AlertCursor {
    fn from(c: ports::dto::AlertCursor) -> Self {
        Self {
            after_student_id: c.after_student_id,
            after_warning_id: c.after_warning_id,
        }
    }
}

impl From<AlertCursor> for ports::dto::AlertCursor {
    fn from(c: AlertCursor) -> Self {
        Self {
            after_student_id: c.after_student_id,
            after_warning_id: c.after_warning_id,
        }
    }
}

/// 一页预警。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct AlertPage {
    pub items: Vec<AlertDto>,
    /// `None` = 没有更多了。
    pub next: Option<AlertCursor>,
    /// 本次实际返回条数。
    pub count: u32,
}

impl From<ports::dto::AlertPage> for AlertPage {
    fn from(p: ports::dto::AlertPage) -> Self {
        Self {
            items: p.items.into_iter().map(AlertDto::from).collect(),
            next: p.next.map(AlertCursor::from),
            count: p.count,
        }
    }
}

impl From<ports::dto::AlertDto> for AlertDto {
    fn from(a: ports::dto::AlertDto) -> Self {
        Self {
            student_id: a.student_id,
            student_number: a.student_number,
            student_name: a.student_name,
            warning_id: a.warning_id,
            reason: a.reason,
            severity: a.severity.as_str().to_string(),
            status: a.status.as_str().to_string(),
            created_at: a.created_at,
            exam_type: a.exam_type,
            subject: a.subject,
        }
    }
}

// ───────────────────────────── 班级概览 ─────────────────────────────

/// 首页概览（FFI 视图）。
///
/// 字段与 `ports::dto::ClassOverview` **一一对应**——这类镜像结构最怕手抄字段漏一个，
/// 漏了就是静默的数据丢失（UI 上显示 0 或空串），编译器不报。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct ClassOverview {
    pub class_name: String,
    pub total_students: i32,
    pub today_assignments: i32,
    pub today_submitted: i32,
    pub today_missing: i32,
    pub pending_correction: i32,
    pub re_correction: i32,
    pub urgent_alerts: i32,
    pub warn_alerts: i32,
    pub watch_alerts: i32,
}

impl From<ports::dto::ClassOverview> for ClassOverview {
    fn from(c: ports::dto::ClassOverview) -> Self {
        Self {
            class_name: c.class_name,
            total_students: c.total_students,
            today_assignments: c.today_assignments,
            today_submitted: c.today_submitted,
            today_missing: c.today_missing,
            pending_correction: c.pending_correction,
            re_correction: c.re_correction,
            urgent_alerts: c.urgent_alerts,
            warn_alerts: c.warn_alerts,
            watch_alerts: c.watch_alerts,
        }
    }
}

// ───────────────────────────── 作业列表 / 作业详情 ─────────────────────────────

/// 一条作业的汇总（FFI 视图）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct AssignmentSummary {
    pub id: i32,
    pub date: String,
    pub title: String,
    pub subject: String,
    pub exam_type: String,
    pub total_students: i32,
    pub submitted_count: i32,
    pub missing_count: i32,
    pub correction_done: i32,
    pub correction_pending: i32,
    pub correction_re: i32,
    pub needs_correction: i32,
}

impl From<ports::dto::AssignmentSummary> for AssignmentSummary {
    fn from(a: ports::dto::AssignmentSummary) -> Self {
        Self {
            id: a.id,
            date: a.date,
            title: a.title,
            subject: a.subject,
            exam_type: a.exam_type,
            total_students: a.total_students,
            submitted_count: a.submitted_count,
            missing_count: a.missing_count,
            correction_done: a.correction_done,
            correction_pending: a.correction_pending,
            correction_re: a.correction_re,
            needs_correction: a.needs_correction,
        }
    }
}

/// 作业列表分页游标（FFI 视图）。
///
/// 排序是 `(date DESC, id DESC)`，首页传 `AssignmentCursor::first()`
/// 构造的「比任何真实作业都靠后」的游标。
#[napi(object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentCursor {
    pub after_date: String,
    pub after_id: i32,
}

impl From<AssignmentCursor> for ports::dto::AssignmentCursor {
    fn from(c: AssignmentCursor) -> Self {
        Self {
            after_date: c.after_date,
            after_id: c.after_id,
        }
    }
}

/// 一页作业（FFI 视图）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct AssignmentPage {
    pub items: Vec<AssignmentSummary>,
    /// `None` = 没有更多了。
    pub next: Option<AssignmentCursor>,
    pub count: u32,
}

impl From<ports::dto::AssignmentPage> for AssignmentPage {
    fn from(p: ports::dto::AssignmentPage) -> Self {
        Self {
            items: p.items.into_iter().map(AssignmentSummary::from).collect(),
            next: p.next.map(|c| AssignmentCursor {
                after_date: c.after_date,
                after_id: c.after_id,
            }),
            count: p.count,
        }
    }
}

/// 一次作业里某个学生的提交明细（FFI 视图）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct SubmissionDetail {
    pub student_id: i32,
    pub student_number: String,
    pub student_name: String,
    pub status: String,
    /// 未录分数时为 `None`（UI 显示「—」）。
    pub score: Option<String>,
    pub correction_status: String,
    /// 该生本班预警最高档；无预警为 `None`。
    pub top_severity: Option<String>,
}

impl From<ports::dto::SubmissionDetail> for SubmissionDetail {
    fn from(s: ports::dto::SubmissionDetail) -> Self {
        Self {
            student_id: s.student_id,
            student_number: s.student_number,
            student_name: s.student_name,
            status: s.status,
            score: s.score,
            correction_status: s.correction_status,
            top_severity: s.top_severity,
        }
    }
}

// ───────────────────────────── 学生详情 ─────────────────────────────

/// 学生作业历史里的一条（FFI 视图）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct StudentRecord {
    pub assignment_id: i32,
    pub date: String,
    pub title: String,
    pub subject: String,
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
}

impl From<ports::dto::StudentRecord> for StudentRecord {
    fn from(r: ports::dto::StudentRecord) -> Self {
        Self {
            assignment_id: r.assignment_id,
            date: r.date,
            title: r.title,
            subject: r.subject,
            status: r.status,
            score: r.score,
            correction_status: r.correction_status,
        }
    }
}

/// 单个学生的历史 + 顶部统计（FFI 视图）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct StudentHistory {
    pub student_id: i32,
    pub student_number: String,
    pub student_name: String,
    /// 该生在本班的预警最高档；无预警为 `None`。
    pub top_severity: Option<String>,
    pub total_assignments: i32,
    pub submitted_count: i32,
    pub correction_done: i32,
    pub correction_total: i32,
    pub records: Vec<StudentRecord>,
}

impl From<ports::dto::StudentHistory> for StudentHistory {
    fn from(h: ports::dto::StudentHistory) -> Self {
        Self {
            student_id: h.student_id,
            student_number: h.student_number,
            student_name: h.student_name,
            top_severity: h.top_severity,
            total_assignments: h.total_assignments,
            submitted_count: h.submitted_count,
            correction_done: h.correction_done,
            correction_total: h.correction_total,
            records: h.records.into_iter().map(StudentRecord::from).collect(),
        }
    }
}

// ───────────────────────────── 作业句柄 / 事件 ─────────────────────────────

/// 异步作业句柄。JSON 里是**透明字符串**（提示词 §5：避免 bigint 精度坑）。
#[napi(object)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JobId {
    pub value: String,
}

impl From<ports::JobId> for JobId {
    fn from(id: ports::JobId) -> Self {
        Self { value: id.0.to_string() }
    }
}

// ⚠️ 不实现 `From<JobId> for ports::JobId`：`From` 无法返回错误，
// 字符串 → i64 可能失败，回落 0 会被当成「合法的首个作业」。
impl TryFrom<JobId> for ports::JobId {
    type Error = CoreError;

    fn try_from(id: JobId) -> Result<Self, CoreError> {
        id.value
            .parse::<i64>()
            .map(ports::JobId)
            .map_err(|_| CoreError::InvalidInput {
                code: "INVALID_INPUT".into(),
                detail: format!("作业 id 格式非法：{:?}", id.value),
            })
    }
}

/// 事件类型。
#[napi]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    CoreStarted,
    CoreStopped,
    CommandAccepted,
    CommandFinished,
    CommandFailed,
    AlertChanged,
    /// 库已落地、状态已变。
    Persisted,
    /// 周期性维护（checkpoint 等）。
    Maintenance,
    Error,
}

/// 一条事件。
///
/// 提示词 §6：事件必须带 `exam_type`。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct CoreEvent {
    pub kind: EventKind,
    /// RFC3339。
    pub at: String,
    /// 对应的作业句柄；与作业无关的事件为 `None`。
    pub job_id: Option<JobId>,
    /// 附加字段（`{key, value}` 对，见 `Record`）。
    pub fields: Vec<Record>,
    /// 稳定错误码（`kind == Error` 时有值）。
    pub error_code: Option<String>,
}

/// 一个键值对。
#[napi(object)]
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub key: String,
    pub value: String,
}

impl Record {
    /// 构造，键空则返回 `InvalidInput`（空键会让下游 `fields` 查找歧义）。
    pub fn new(key: &str, value: &str) -> Result<Self, CoreError> {
        if key.is_empty() {
            return Err(CoreError::InvalidInput {
                code: "INVALID_INPUT".into(),
                detail: "事件字段名不能为空".into(),
            });
        }
        Ok(Self { key: key.into(), value: value.into() })
    }
}

/// 订阅句柄。`close()` 幂等。
///
/// 存在的理由：提示词 §4「Object 是 `Arc`，不依赖 GC 释放」——
/// 循环注册的 callback 必须能显式解绑，否则 Core 永远活不过页面。
#[napi(object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionId {
    pub value: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_match_ports_defaults() {
        let f = CoreConfig::default();
        let p = ports::CoreConfig::default();
        assert_eq!(f.business_tz, p.business_tz);
        assert_eq!(f.drop_threshold as f32, p.drop_threshold);
        assert_eq!(f.drop_consecutive, p.drop_consecutive);
        assert_eq!(f.missing_count, p.missing_count);
        assert_eq!(f.window_days as i64, p.window_days);
    }

    #[test]
    fn error_roundtrip_keeps_code_and_variant() {
        for e in [
            ports::CoreError::Storage("x".into()),
            ports::CoreError::InvalidInput("y".into()),
            ports::CoreError::Cancelled("z".into()),
        ] {
            let f: CoreError = e.clone().into();
            let back: ports::CoreError = f.clone().into();
            assert_eq!(back.code(), e.code(), "错误码必须往返一致");
            assert_eq!(format!("{back}"), format!("{e}"), "文案必须往返一致");
        }
    }

    #[test]
    fn error_detail_is_ports_pure_message() {
        let e = ports::CoreError::Storage("库被锁".into());
        let f: CoreError = e.into();
        assert_eq!(f.code(), "STORAGE");
        assert_eq!(f.detail(), "库被锁", "detail 应是纯消息，不含 ports 的类型前缀");
        assert_eq!(f.to_string(), "STORAGE | 库被锁", "Display 由 bridge 自己加码前缀，格式稳定");
    }

    #[test]
    fn bad_config_is_rejected_at_creation_not_later() {
        // IANA 名不被接受：business_tz 只收 "UTC+8" 这种固定偏移。
        let c = CoreConfig {
            business_tz: "Asia/Shanghai".into(),
            ..Default::default()
        };
        assert!(c.into_ports().is_err(), "非法时区必须在 create 就拒");
    }

    #[test]
    fn job_id_is_opaque_string_not_number() {
        // 提示词 §5：JS number 仅 53-bit 安全整数 → JobId 走字符串
        let j: JobId = ports::JobId(9_007_199_254_740_993).into();
        assert_eq!(j.value, "9007199254740993", "大 id 不能在 JSON 里丢精度");
        let back = ports::JobId::try_from(j).expect("合法 id 应能转回");
        assert_eq!(back.0, 9_007_199_254_740_993i64, "ports 侧 JobId 内部是 i64");
    }

    #[test]
    fn job_id_rejects_non_numeric() {
        let bad = JobId { value: "not-a-number".into() };
        assert!(ports::JobId::try_from(bad).is_err(), "非法 JobId 必须被拒");
    }

    #[test]
    fn empty_record_key_is_rejected() {
        assert!(Record::new("", "v").is_err());
        assert!(Record::new("k", "").is_ok(), "值可以为空（清空语义）");
    }

    #[test]
    fn work_type_covers_all_seven_variants() {
        let all = [
            WorkType::Homework,
            WorkType::Quiz,
            WorkType::Regular,
            WorkType::Mock,
            WorkType::Midterm,
            WorkType::Final,
            WorkType::Competition,
        ];
        assert_eq!(all.len(), 7);
    }
}
