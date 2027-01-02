//! 数据模型：校本教学套件中跨组件共享的领域核心数据结构。
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// 学生唯一标识。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct StudentId(pub String);

/// 文档唯一标识（如白板文档）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DocId(pub String);

/// 用户唯一标识（教师/管理员等）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct UserId(pub String);

impl From<String> for UserId {
    fn from(s: String) -> Self {
        Self(s)
    }
}

/// 用户角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Role {
    #[default]
    Teacher,
    HeadTeacher,
    Admin,
}

impl Role {
    /// 小写字符串形式（用于 API 层对比）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Teacher => "Teacher",
            Role::HeadTeacher => "HeadTeacher",
            Role::Admin => "Admin",
        }
    }
}

impl core::fmt::Display for Role {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl core::str::FromStr for Role {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "Teacher" => Ok(Role::Teacher),
            "HeadTeacher" => Ok(Role::HeadTeacher),
            "Admin" => Ok(Role::Admin),
            other => Err(format!("unknown role: {other}")),
        }
    }
}

/// 学科枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    Chinese,
    Math,
    English,
    Other,
}

impl Subject {
    pub fn as_str(&self) -> &'static str {
        match self {
            Subject::Chinese => "Chinese",
            Subject::Math => "Math",
            Subject::English => "English",
            Subject::Other => "Other",
        }
    }
}

impl core::fmt::Display for Subject {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl core::str::FromStr for Subject {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "Chinese" | "chinese" => Ok(Subject::Chinese),
            "Math" | "math" => Ok(Subject::Math),
            "English" | "english" => Ok(Subject::English),
            _ => Ok(Subject::Other),
        }
    }
}

/// 笔记可见范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    #[default]
    Private,
    SubjectGroup,
    GradeGroup,
    HeadTeacher,
}

impl Visibility {
    pub fn as_str(&self) -> &'static str {
        match self {
            Visibility::Private => "Private",
            Visibility::SubjectGroup => "SubjectGroup",
            Visibility::GradeGroup => "GradeGroup",
            Visibility::HeadTeacher => "HeadTeacher",
        }
    }
}

impl core::fmt::Display for Visibility {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl core::str::FromStr for Visibility {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "Private" => Ok(Visibility::Private),
            "SubjectGroup" => Ok(Visibility::SubjectGroup),
            "GradeGroup" => Ok(Visibility::GradeGroup),
            "HeadTeacher" => Ok(Visibility::HeadTeacher),
            other => Err(format!("unknown visibility: {other}")),
        }
    }
}

/// 成绩趋势。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    Improving,
    Stable,
    Declining,
}

/// 预警严重程度（DB 中以 "Low"/"Medium"/"High" 存储）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Severity {
    Low,
    #[default]
    Medium,
    High,
}

impl core::fmt::Display for Severity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let s = match self {
            Severity::Low => "Low",
            Severity::Medium => "Medium",
            Severity::High => "High",
        };
        f.write_str(s)
    }
}

impl core::str::FromStr for Severity {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "Low" | "low" => Ok(Severity::Low),
            "Medium" | "medium" => Ok(Severity::Medium),
            "High" | "high" => Ok(Severity::High),
            other => Err(format!("unknown severity: {other}")),
        }
    }
}

/// 预警状态（DB 中以 "Open"/"Acknowledged"/"Resolved" 存储）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AlertStatus {
    #[default]
    Open,
    Acknowledged,
    Resolved,
}

impl core::fmt::Display for AlertStatus {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let s = match self {
            AlertStatus::Open => "Open",
            AlertStatus::Acknowledged => "Acknowledged",
            AlertStatus::Resolved => "Resolved",
        };
        f.write_str(s)
    }
}

impl core::str::FromStr for AlertStatus {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "Open" | "open" => Ok(AlertStatus::Open),
            "Acknowledged" | "acknowledged" => Ok(AlertStatus::Acknowledged),
            "Resolved" | "resolved" => Ok(AlertStatus::Resolved),
            other => Err(format!("unknown alert status: {other}")),
        }
    }
}

/// 教师对某生的备注（notes 表）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeacherNote {
    pub id: String,
    pub student_id: String,
    pub author: UserId,
    pub subject: Subject,
    pub timestamp: String,
    pub content: String,
    pub visibility: Visibility,
}

/// 单次考试成绩记录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreRecord {
    pub date: String,
    pub score: f32,
    pub max_score: f32,
    /// 对应哪次作业（作业的唯一标识）。带 serde 默认值，旧档案缺字段也能读。
    #[serde(default)]
    pub assignment_id: String,
    /// 考核类型（"homework"/"quiz"/"regular"/"mock"/"final"/"competition"）。
    /// 旧档案以 "exam_type" 键存储，`alias` 保证兼容读出。缺省视为常规考试。
    #[serde(default, alias = "exam_type")]
    pub work_type: String,
}

/// 某学科的历史成绩及自动计算的趋势。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreHistory {
    pub records: Vec<ScoreRecord>,
    pub trend: Trend,
}

impl ScoreHistory {
    /// 创建空的成绩历史。
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            trend: Trend::Stable,
        }
    }

    /// 追加一条记录，自动重算趋势。
    pub fn push(&mut self, record: ScoreRecord) {
        self.records.push(record);
        self.trend = Self::compute_trend(&self.records);
    }

    /// 根据记录序列计算趋势：对比首末百分比，差距 >5% 视为上升/下降。
    pub fn compute_trend(records: &[ScoreRecord]) -> Trend {
        let first = match records.first() {
            Some(r) => r,
            None => return Trend::Stable,
        };
        let last = match records.last() {
            Some(r) => r,
            None => return Trend::Stable,
        };
        let first_pct = first.score / first.max_score.max(1.0);
        let last_pct = last.score / last.max_score.max(1.0);
        let diff = last_pct - first_pct;
        if diff > 0.05 {
            Trend::Improving
        } else if diff < -0.05 {
            Trend::Declining
        } else {
            Trend::Stable
        }
    }
}

impl Default for ScoreHistory {
    fn default() -> Self {
        Self::new()
    }
}

/// 学生的完整档案（students.profile_json 持久化 scores/tags/class_id）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StudentProfile {
    pub student_id: StudentId,
    #[serde(default)]
    pub class_id: Option<String>,
    #[serde(default)]
    pub scores: HashMap<Subject, ScoreHistory>,
    #[serde(default)]
    pub notes: Vec<TeacherNote>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// 年级 1-12（预警模型按年级段选择冷启动窗口与权重）。
    #[serde(default)]
    pub grade: Option<u8>,
    /// 入学时间（配合冷启动/学期判定）。
    #[serde(default)]
    pub enrolled_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// 领域事件：各子套件通过事件总线发布，驱动数据聚合。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DomainEvent {
    /// 作业批改完成。
    AssignmentGraded {
        student_id: StudentId,
        assignment_id: String,
        score: f32,
        subject: Subject,
        max_score: f32,
        /// 批改时间（缺省时录入方用当前时间）。
        #[serde(default)]
        graded_at: Option<chrono::DateTime<chrono::Utc>>,
        /// 考核类型（"homework"/"quiz"/"mock"/"final"/"competition"），缺省视为常规考试。
        #[serde(default, alias = "exam_type")]
        work_type: Option<String>,
    },
    /// 作业缺交。
    AssignmentMissing {
        student_id: StudentId,
        assignment_id: String,
        subject: Subject,
        /// 作业/考核类型（"mock"/"quiz"/"final"/"competition"），缺省视为常规作业。
        /// 与成绩事件同源，供预警按考核难度做判定；旧档案缺字段也能反序列化。
        #[serde(default, alias = "exam_type")]
        work_type: Option<String>,
    },
    /// 白板已保存（`content` 为 WhiteboardSnapshot 的 JSON 正文）。
    WhiteboardSaved {
        doc_id: DocId,
        author: UserId,
        content: String,
    },
    /// 可视化工具已截图。
    VisualizerCaptured {
        student_id: StudentId,
        image_url: String,
        note: String,
    },
}

/// 白板快照持久化记录（whiteboards 表，资源库留存）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WhiteboardRecord {
    pub id: String,
    pub doc_id: String,
    pub author: UserId,
    pub content_json: String,
    pub created_at: String,
}

/// 同步事件持久化记录（signed_events 表）。
///
/// P2P 层看守控的 append-only 事件：`event_id` 全局唯一用于幂等去重，
/// `payload`/`signature` 存原始序列化文本，离线补齐时按此重建 `SignedEvent` 原样重传。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedEventRecord {
    pub event_id: String, // Uuid 文本
    pub author: String, // 作者 PeerId
    pub timestamp: String, // RFC3339
    /// 跨节点溯源 id（见 `hub_core::trace`）。持久化以备离线补齐重传时透传同一条链。
    #[serde(default)]
    pub trace_id: String,
    pub public_key: String, // 作者 Ed25519 公钥（protobuf，hex），供重建验签
    pub payload: String, // EventPayload 的 serde_json 序列化
    pub signature: String, // Ed25519 签名（hex）
}

/// 预警记录（规则引擎产物，对应 warnings 表）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warning {
    pub id: String,
    pub student_id: String,
    pub rule_id: Option<String>,
    pub signals: Vec<String>,
    pub severity: Severity,
    pub status: AlertStatus,
    pub created_at: String,
    pub acknowledged_by: Option<UserId>,
}

/// 用户账号（users 表，简单版）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub password_hash: String,
    pub role: Role,
    #[serde(default)]
    pub subjects: Vec<String>,
    #[serde(default)]
    pub class_ids: Vec<String>,
}

/// 只追加审计记录（`audit_log` 表，与 contracts::AuditEvent 同构）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditRecord {
    pub id: String,
    pub occurred_at: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub result: String,
    pub detail: Option<String>,
}

/// 角色时间窗 / 学期边界授权（`role_assignments` 表）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleAssignment {
    pub id: String,
    pub subject_key: String,
    pub role: Role,
    pub semester: String,
    pub valid_from: String,
    pub valid_until: Option<String>,
    pub created_at: String,
}