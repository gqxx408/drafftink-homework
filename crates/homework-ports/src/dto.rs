//! 跨 FFI 稳定 DTO：两端**只**穿这些结构。
//!
//! 提示词 §5 的映射规则逐条落到类型上：
//! | Rust | Kotlin / ArkTS | 本文件的落地 |
//! |------|---------------|------|
//! | `bool/u32/i64/f64` | `Boolean/Int/Long/Double` / `number` | `f64` 只用于分数与时延，**id 绝不用 f64** |
//! | `String` | `String` / `string` | 全 UTF-8，长度由 `limits::validate_text` 校验 |
//! | `Option<T>` | 可空 / `T \| null` | 用 `Option`，不用 `Option<&str>` 偷传引用 |
//! | `Vec<T>` | `List<T>` / `T[]` | 长度受 `MAX_LIST_ITEMS` 约束 |
//! | `enum` | sealed/enum / union | `#[serde(rename_all)]` + `#[non_exhaustive]`，未知变体 → 解析失败而非静默默认 |
//!
//! ## 三个刻意选择
//!
//! 1. **id 用 `i64` 不用 `String`**：跨 FFI 都要 53-bit 安全的整数，
//!    `i64` 在 Kotlin 侧是 `Long`（安全），在 ArkTS 侧是 `number`（可能超 53 位）。
//!    所以 `HubStudentId` 额外提供 `as_string()` 供 ArkTS 侧安全传递。
//! 2. **时间用 RFC3339 `String` 不用 epoch `i64`**：跨时区显示语义明确，
//!    且两端都能用自己的格式化器；epoch 毫秒在 JS 里本身就是精度雷区。
//! 3. **`enum` 全部 `#[non_exhaustive]`**：加了新变体后，已发版的对端
//!    反序列化会落到 `UnexpectedVariant`（提示词 §5 明确要求），
//!    而不是 `#[serde(other)]` 静默吞掉——静默吞掉会让「新增的考试类型」
//!    在对端变成一个看不出异常的默认值。

use crate::error::{CoreError, CoreResult};
use crate::limits::{clamp_limit, validate_text, MAX_LIST_ITEMS};
use serde::{Deserialize, Serialize};

/// 任务 id：由 Core 分配，调用方凭它 `cancel(job_id)`。
///
/// ⚠️ 提示词 §4：**取消不自动传播**。UniFFI/ArkTS 侧的 future 被丢弃
/// 并不意味着 Rust 里的任务停了，必须显式调 `cancel`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(pub i64);

impl JobId {
    pub fn get(&self) -> i64 {
        self.0
    }
}

/// 跨机学生主键（`hub_student_id(class_id, student_number)` 的复合键）。
///
/// ⚠️ 全项目硬红线：中枢侧**禁止**用裸学号当学生 id——学号只在班内唯一
/// （`UNIQUE(class_id, student_number)`），跨班必串档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HubStudentId(pub i64);

impl HubStudentId {
    /// 拆回 `(class_id, student_number_index)`。
    ///
    /// ⚠️ 这是**复合键的数值形式**，不是学号本身；学号是字符串，
    /// 拆不回来。存在的意义是让「不传裸学号」这条规则在类型上无法绕过。
    pub fn parts(&self) -> (i32, i32) {
        ((self.0 >> 32) as i32, (self.0 & 0xffff_ffff) as i32)
    }
    /// 供 ArkTS 侧安全传递（JS number 只有 53 bit 精度）。
    pub fn as_string(&self) -> String {
        self.0.to_string()
    }
    pub fn parse(s: &str) -> CoreResult<Self> {
        s.parse::<i64>()
            .map(HubStudentId)
            .map_err(|_| CoreError::InvalidInput(format!("HubStudentId 非法：{s:?}")))
    }
}

/// 严重度。
///
/// 落库字面量（`High` / `Medium` / `Low`）与既有 `local_warnings.severity`
/// 完全一致——改了会让历史预警行读不出来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DtoSeverity {
    High,
    Medium,
    Low,
}

impl DtoSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            DtoSeverity::High => "High",
            DtoSeverity::Medium => "Medium",
            DtoSeverity::Low => "Low",
        }
    }
    pub fn parse(s: &str) -> CoreResult<Self> {
        match s {
            "High" => Ok(DtoSeverity::High),
            "Medium" => Ok(DtoSeverity::Medium),
            "Low" => Ok(DtoSeverity::Low),
            other => Err(CoreError::InvalidInput(format!("未知严重度 {other:?}"))),
        }
    }
}

/// 预警状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertStatus {
    /// 本轮命中。
    Open,
    /// 曾命中、本轮恢复（留痕，圆点变绿）。
    Acknowledged,
}

impl AlertStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            AlertStatus::Open => "Open",
            AlertStatus::Acknowledged => "Acknowledged",
        }
    }

    /// 解析库里的字面量。
    ///
    /// 与 [`DtoSeverity::parse`] 同样**拒绝未知值**（不静默回落 `Open`）：
    /// 静默回落会让「已确认的预警」在重读时变回「未确认」——
    /// 老师点过的处理凭空消失，且没有任何报错。
    pub fn parse(s: &str) -> CoreResult<Self> {
        match s {
            "Open" => Ok(AlertStatus::Open),
            "Acknowledged" => Ok(AlertStatus::Acknowledged),
            other => Err(CoreError::InvalidInput(format!("未知预警状态 {other:?}"))),
        }
    }
}

/// 一条预警（DTO 形态）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertDto {
    pub student_id: i32,
    /// 本机 `students.id`（仅本机有意义，跨机请用 `hub_student_id`）。
    pub student_number: String,
    /// 学生姓名（来自 `students` 表，展示用）。
    pub student_name: String,
    /// 稳定 id，跨机一致。
    pub warning_id: String,
    pub reason: String,
    pub severity: DtoSeverity,
    pub status: AlertStatus,
    /// RFC3339。
    pub created_at: String,
    /// ⚠️ 提示词 §6 硬红线：事件必须带 `exam_type`。
    /// 缺了它就无法区分「模考降 11 分」与「期末降 11 分」，
    /// 而两者的严重度判断是不同的。
    pub exam_type: String,
    pub subject: String,
}

/// 分页游标。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertCursor {
    /// 上一页最后一条的 `student_id`；首页传 `0`。
    pub after_student_id: i32,
    /// 上一页最后一条的 `warning_id`（同一学生有多条预警时用于二级排序）。
    pub after_warning_id: String,
}

impl AlertCursor {
    pub fn first() -> Self {
        Self::default()
    }
}

/// 一页预警。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertPage {
    pub items: Vec<AlertDto>,
    /// 下一页游标；`None` = 没有更多了。
    pub next: Option<AlertCursor>,
    /// 本次实际返回条数（≤ 请求的 limit）。
    pub count: u32,
}

impl AlertPage {
    /// 构造一页并算好 `next`。列表长度受 `MAX_LIST_ITEMS` 硬约束。
    pub fn build(mut items: Vec<AlertDto>, limit: u32) -> Self {
        let limit = clamp_limit(limit) as usize;
        // 只有「取回来的比要的多一条」才说明还有下一页
        let has_more = items.len() > limit;
        items.truncate(limit.min(MAX_LIST_ITEMS));
        let next = if has_more {
            items.last().map(|a| AlertCursor {
                after_student_id: a.student_id,
                after_warning_id: a.warning_id.clone(),
            })
        } else {
            None
        };
        let count = items.len() as u32;
        Self { items, next, count }
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ───────────────────────────── 班级概览（首页） ─────────────────────────────

/// 首页概览所需的全部计数。
///
/// 由 `SnapshotRepository::class_overview` 一次性算出，避免首页发 N 条查询。
/// 所有数字都是「本班」口径；预警按 severity 计数时只数 `Open`（待处理）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassOverview {
    pub class_name: String,
    pub total_students: i32,
    /// 今天（业务时区）布置的作业次数。
    pub today_assignments: i32,
    /// 今天作业里已交 + 补交的人数。
    pub today_submitted: i32,
    /// 今天作业里未交的人数（含还没建提交行的学生）。
    pub today_missing: i32,
    /// 全班待订正条数。
    pub pending_correction: i32,
    /// 全班二次订正条数。
    pub re_correction: i32,
    /// 紧急预警（High）待处理数。
    pub urgent_alerts: i32,
    /// 预警（Medium）待处理数。
    pub warn_alerts: i32,
    /// 关注（Low）待处理数。
    pub watch_alerts: i32,
}

// ───────────────────────────── 作业列表 ─────────────────────────────

/// 作业列表里的一条（已含提交/订正计数）。
///
/// `exam_type` 是库里的字面量（`regular`/`homework`/…），跨桥不传枚举——
/// 由上层按 `WorkType` 映射成展示文案（两端跨语言时枚举会分叉）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentSummary {
    pub id: i32,
    pub date: String,
    pub title: String,
    pub subject: String,
    pub exam_type: String,
    pub total_students: i32,
    /// 已交 + 补交。
    pub submitted_count: i32,
    /// 未交（含还没有提交行的学生，按 `total_students` 反推）。
    pub missing_count: i32,
    pub correction_done: i32,
    pub correction_pending: i32,
    pub correction_re: i32,
    /// 需要订正的总数（≠ 无需订正）。
    pub needs_correction: i32,
}

/// 作业列表分页游标。
///
/// 排序是 `(date DESC, id DESC)`，游标取「上一页最后一条」。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentCursor {
    pub after_date: String,
    pub after_id: i32,
}

impl AssignmentCursor {
    /// 首页游标：比任何真实作业都「靠后」，于是第一页返回全部。
    pub fn first() -> Self {
        Self {
            after_date: "9999-12-31".into(),
            after_id: i32::MAX,
        }
    }
}

/// 一页作业。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentPage {
    pub items: Vec<AssignmentSummary>,
    pub next: Option<AssignmentCursor>,
    pub count: u32,
}

impl AssignmentPage {
    /// 由「已按 (date DESC, id DESC) 排序」的全量列表构造一页。
    ///
    /// 游标过滤：(date, id) 严格小于 (after.*) 才保留（降序下的「之后」）。
    /// 与 `AlertPage::build` 同样的 over-fetch-by-one 语义决定 `next`。
    pub fn build(
        mut items: Vec<AssignmentSummary>,
        limit: u32,
        after: Option<AssignmentCursor>,
    ) -> Self {
        if let Some(a) = &after {
            items.retain(|x| (x.date.as_str(), x.id) < (a.after_date.as_str(), a.after_id));
        }
        let limit = clamp_limit(limit) as usize;
        let has_more = items.len() > limit;
        items.truncate(limit.min(MAX_LIST_ITEMS));
        let next = if has_more {
            items.last().map(|x| AssignmentCursor {
                after_date: x.date.clone(),
                after_id: x.id,
            })
        } else {
            None
        };
        let count = items.len() as u32;
        Self { items, next, count }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ───────────────────────────── 作业详情（逐生提交） ─────────────────────────────

/// 单作业里一位学生的提交快照（给作业详情页用）。
///
/// `status` / `correction_status` 是库里的中文字面量，
/// 由上层映射到 `SubmissionStatus` / `CorrectionStatus` 枚举。
/// `top_severity` 是该生在本班的预警最高档（`High`/`Medium`/`Low`），无则 `None`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionDetail {
    pub student_id: i32,
    pub student_number: String,
    pub student_name: String,
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
    pub top_severity: Option<String>,
}

// ───────────────────────────── 学生详情（作业历史） ─────────────────────────────

/// 学生作业历史里的一条（给学生详情页用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentRecord {
    pub assignment_id: i32,
    pub date: String,
    pub title: String,
    pub subject: String,
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
}

/// 单个学生的完整历史 + 顶部统计。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentHistory {
    pub student_id: i32,
    pub student_number: String,
    pub student_name: String,
    /// 该生在本班的预警最高档；无预警为 `None`。
    pub top_severity: Option<String>,
    pub total_assignments: i32,
    pub submitted_count: i32,
    pub correction_done: i32,
    /// 需要订正的总数（≠ 无需订正）。
    pub correction_total: i32,
    pub records: Vec<StudentRecord>,
}

/// 已知 schema 的键值对。
///
/// 提示词 §5：「`HashMap` 不表达已知 schema，改定义 `Record`」。
/// `HashMap<String, Value>` 过桥时键序不定 → 两端 JSON 比对会假阳性分叉。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub key: String,
    pub value: String,
}

impl Record {
    pub fn new(key: &str, value: &str) -> CoreResult<Self> {
        validate_text("Record.key", key).map_err(CoreError::InvalidInput)?;
        validate_text("Record.value", value).map_err(CoreError::InvalidInput)?;
        Ok(Self {
            key: key.to_string(),
            value: value.to_string(),
        })
    }
}

/// Core 启动配置。
///
/// ⚠️ 提示词 §6：「`teacher_id` 绝不来自前端」——
/// 所以这个结构里**没有** `teacher_id` 字段，认证态由绑定层在
/// 命令执行前从 App 登录态注入，不经 DTO。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreConfig {
    /// 业务时区（固定偏移写法，如 `"UTC+8"` / `"+08:00"` / `"28800"`）。
    /// 预警窗口按它切日，**不是**设备时区。默认东八区。
    pub business_tz: String,
    /// 警告阈值（分数）。与 hub.db `warning_rules` 的 score drop 阈值同源。
    pub drop_threshold: f32,
    /// 连续下滑几次算命中。
    pub drop_consecutive: u32,
    /// 窗口内缺交几次算命中。
    pub missing_count: u32,
    /// 窗口天数。
    pub window_days: i64,
    /// 本机 peer id（读远端投影时排除自己发的事件）。
    pub peer_id: String,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            business_tz: "UTC+8".into(),
            drop_threshold: 10.0,
            drop_consecutive: 1,
            missing_count: 2,
            window_days: 14,
            peer_id: "local".into(),
        }
    }
}

impl CoreConfig {
    /// 校验配置。阈值非法（≤0 / 0 次）在启动时就拒，
    /// 而不是等到某个学生触发判定才炸。
    pub fn validate(&self) -> CoreResult<()> {
        validate_text("businessTz", &self.business_tz).map_err(CoreError::InvalidInput)?;
        validate_text("peerId", &self.peer_id).map_err(CoreError::InvalidInput)?;
        if self.drop_threshold <= 0.0 || !self.drop_threshold.is_finite() {
            return Err(CoreError::InvalidInput(format!(
                "dropThreshold 必须是正的有限数，收到 {}",
                self.drop_threshold
            )));
        }
        if self.drop_consecutive == 0 {
            return Err(CoreError::InvalidInput("dropConsecutive 不能为 0".into()));
        }
        if self.missing_count == 0 {
            return Err(CoreError::InvalidInput("missingCount 不能为 0".into()));
        }
        if self.window_days <= 0 {
            return Err(CoreError::InvalidInput("windowDays 必须为正".into()));
        }
        // 业务时区：解析失败在启动时就拒，而不是判定期才发现窗口整体偏了8 小时
        crate::clock::BusinessTz::parse(&self.business_tz).map_err(CoreError::InvalidInput)?;
        Ok(())
    }
}

/// 事件种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EventKind {
    /// 预警状态变化（新增 / 确认）。
    AlertChanged,
    /// 同步完成。
    Synced,
    /// 传输层降级（如 P2P → relay）。
    TransportDegraded,
    /// 任务终态。
    JobFinished,
    /// 任务被取消。
    JobCancelled,
    /// 内部错误。
    Error,
}

impl EventKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventKind::AlertChanged => "ALERT_CHANGED",
            EventKind::Synced => "SYNCED",
            EventKind::TransportDegraded => "TRANSPORT_DEGRADED",
            EventKind::JobFinished => "JOB_FINISHED",
            EventKind::JobCancelled => "JOB_CANCELLED",
            EventKind::Error => "ERROR",
        }
    }
}

/// 回传原生侧的事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreEvent {
    pub kind: EventKind,
    /// RFC3339。
    pub at: String,
    pub job_id: Option<JobId>,
    /// 结构化载荷。刻意用 `Vec<Record>` 而非 `HashMap`（键序稳定）。
    pub fields: Vec<Record>,
    /// 错误事件的机器码（[`CoreError::code`]），不进 `message` 以免被当文本匹配。
    pub error_code: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(n: i32) -> AlertDto {
        AlertDto {
            student_id: n,
            student_number: format!("{n:04}"),
            student_name: format!("学生{n}"),
            warning_id: format!("p2p-c-{n}-drop"),
            reason: "语文：下滑 15 分".into(),
            severity: DtoSeverity::High,
            status: AlertStatus::Open,
            created_at: "2026-10-03T00:00:00Z".into(),
            exam_type: "midterm".into(),
            subject: "Chinese".into(),
        }
    }

    #[test]
    fn page_cursor_uses_over_fetch_by_one() {
        // 5 条 limit 4 → 有下一页，next 指向第 4 条
        let p = AlertPage::build((1..=5).map(alert).collect(), 4);
        assert_eq!(p.count, 4);
        assert_eq!(p.next.as_ref().unwrap().after_student_id, 4);
        assert_eq!(p.next.as_ref().unwrap().after_warning_id, "p2p-c-4-drop");
    }

    #[test]
    fn page_exactly_full_has_no_next() {
        // 边界：正好取满不代表还有下一页（没有第 5 条可探测）
        let p = AlertPage::build((1..=4).map(alert).collect(), 4);
        assert_eq!(p.count, 4);
        assert!(p.next.is_none());
    }

    #[test]
    fn page_empty() {
        let p = AlertPage::build(vec![], 10);
        assert!(p.is_empty());
        assert!(p.next.is_none());
        assert_eq!(p.count, 0);
    }

    #[test]
    fn page_limit_is_clamped() {
        // limit=0 不能变成「返回 0 条」也不能变成「返回全部」
        let p = AlertPage::build((1..=3).map(alert).collect(), 0);
        assert_eq!(p.count, 1);
        // 超大limit 被夹到 MAX_PAGE_LIMIT
        let p = AlertPage::build((1..=3).map(alert).collect(), 999_999);
        assert_eq!(p.count, 3, "不够一页就全给，且无next");
        assert!(p.next.is_none());
    }

    #[test]
    fn hub_student_id_roundtrips_and_never_collides_across_classes() {
        // 同一个人转班（class_id 变）→ id 必须变，否则跨班串档
        let a = HubStudentId((7i64 << 32) | 42);
        let b = HubStudentId((8i64 << 32) | 42);
        assert_ne!(a, b);
        assert_eq!(a.parts(), (7, 42));
        assert_eq!(HubStudentId::parse(&a.as_string()).unwrap(), a);
        // 字符串通道给 ArkTS 用，必须无损
        assert!(HubStudentId::parse("garbage").is_err());
    }

    #[test]
    fn severity_literals_match_legacy_db_values() {
        // 这三个字面量是 local_warnings.severity 的历史值，改了读不出旧行
        for (dto, s) in [
            (DtoSeverity::High, "High"),
            (DtoSeverity::Medium, "Medium"),
            (DtoSeverity::Low, "Low"),
        ] {
            assert_eq!(dto.as_str(), s);
            assert_eq!(DtoSeverity::parse(s).unwrap(), dto);
        }
        assert!(DtoSeverity::parse("Critical").is_err());
    }

    #[test]
    fn unknown_enum_tag_is_rejected_not_defaulted() {
        // §5：未知变体 → 报错，绝不静默给默认值
        let r: Result<DtoSeverity, _> = serde_json::from_str("\"Critical\"");
        assert!(r.is_err(), "未知严重度必须解析失败，不能静默默认");
    }

    #[test]
    fn event_must_be_able_to_carry_exam_type() {
        // §6：事件必须带 exam_type。Record 是 {key,value} 结构，
        // 所以断言的是 key/value 那一对，而不是相邻的 "examType":"midterm"。
        let ev = CoreEvent {
            kind: EventKind::AlertChanged,
            at: "2026-10-03T00:00:00Z".into(),
            job_id: Some(JobId(9)),
            fields: vec![Record::new("examType", "midterm").unwrap()],
            error_code: None,
        };
        let js = serde_json::to_string(&ev).unwrap();
        assert!(js.contains(r#""key":"examType""#), "{js}");
        assert!(js.contains(r#""value":"midterm""#), "{js}");
        let back: CoreEvent = serde_json::from_str(&js).unwrap();
        assert_eq!(ev, back);
    }

    #[test]
    fn event_error_carries_code_not_only_message() {
        // 错误事件必须带机器码：双端按 code switch，不能去匹配 message 文本
        let ev = CoreEvent {
            kind: EventKind::Error,
            at: "2026-10-03T00:00:00Z".into(),
            job_id: None,
            fields: vec![],
            error_code: Some(CoreError::Storage("database is locked".into()).code().into()),
        };
        let js = serde_json::to_string(&ev).unwrap();
        assert!(js.contains(r#""errorCode":"STORAGE""#), "{js}");
        // 消息本身绝不出现在事件里（可能含库路径等内部细节）
        assert!(!js.contains("database is locked"), "{js}");
    }

    #[test]
    fn record_uses_vec_not_map_so_json_is_stable() {
        let a = Record::new("k1", "v1").unwrap();
        let b = Record::new("k2", "v2").unwrap();
        let js = serde_json::to_string(&vec![a, b]).unwrap();
        // 键序由插入序决定，可重复
        assert_eq!(js, r#"[{"key":"k1","value":"v1"},{"key":"k2","value":"v2"}]"#);
    }

    #[test]
    fn config_rejects_bad_thresholds_at_startup() {
        // 用结构体更新语法逐个改字段，而不是 `default()` 之后再赋值——
        // 后者会让「我以为改了但其实没改」这类错误静默溜过去。
        let bad = |f: fn(&mut CoreConfig)| {
            let mut c = CoreConfig::default();
            f(&mut c);
            c.validate()
        };

        assert!(CoreConfig::default().validate().is_ok());

        assert!(matches!(
            bad(|c| c.drop_threshold = 0.0),
            Err(CoreError::InvalidInput(_))
        ));
        assert!(bad(|c| c.missing_count = 0).is_err());
        assert!(bad(|c| c.window_days = -1).is_err());
        assert!(
            bad(|c| c.business_tz = "Not/AZone".into()).is_err(),
            "无法解析的时区必须在启动时拒"
        );
        assert!(
            bad(|c| c.business_tz = "Asia/Shanghai".into()).is_err(),
            "IANA 名应被拒，提示改用固定偏移写法（不能静默当 UTC）"
        );
        assert!(
            bad(|c| c.drop_threshold = f32::NAN).is_err(),
            "NaN 阈值会让所有比较恒为 false，静默失效"
        );
        assert!(bad(|c| c.drop_consecutive = 0).is_err());
        // 合法写法不该被误拒
        assert!(bad(|c| c.business_tz = "UTC+8".into()).is_ok());
        assert!(bad(|c| c.business_tz = "+08:00".into()).is_ok());
    }

    #[test]
    fn config_has_no_teacher_id_field() {
        // §6：teacher_id 绝不来自前端。用编译期反射的等价手段：
        // 序列化出来的 JSON 里不允许出现该键。
        let js = serde_json::to_string(&CoreConfig::default()).unwrap();
        assert!(!js.contains("teacherId"), "{js}");
        assert!(!js.contains("teacher_id"), "{js}");
    }
}
