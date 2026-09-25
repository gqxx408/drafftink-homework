//! 存储层：定义异步 Store trait，并提供基于 SQLite 的生产级实现。
//!
//! 说明：本版本移除了开发用的 MemoryStore，全部数据落库到 SQLite。

use std::str::FromStr;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;
use sqlx::{Row, SqlitePool};

use crate::error::{HubError, Result};
use crate::models::{
    AlertStatus, Role, Severity, SignedEventRecord, StudentId, StudentProfile, Subject, TeacherNote,
    User, UserId, Visibility, Warning, WhiteboardRecord,
};
use crate::rules::WarningRule;

/// 存储抽象：所有持久化操作都经由该 trait 完成。
#[async_trait]
pub trait Store: Send + Sync {
    async fn get_profile(&self, student_id: &str) -> Result<Option<StudentProfile>>;
    async fn save_profile(&self, profile: &StudentProfile) -> Result<()>;
    async fn add_note(&self, note: &TeacherNote) -> Result<()>;
    async fn get_notes(
        &self,
        student_id: &str,
        viewer: &UserId,
        viewer_role: &Role,
    ) -> Result<Vec<TeacherNote>>;
    async fn get_warnings(&self, status_filter: Option<&str>) -> Result<Vec<Warning>>;
    async fn acknowledge_warning(&self, warning_id: &str, by: &UserId) -> Result<()>;
    async fn save_warning(&self, warning: &Warning) -> Result<()>;

    // ---- 动态预警规则 ----
    async fn get_rules(&self) -> Result<Vec<WarningRule>>;
    async fn add_rule(&self, rule: &WarningRule) -> Result<()>;
    async fn update_rule(&self, rule: &WarningRule) -> Result<()>;
    async fn delete_rule(&self, rule_id: &str) -> Result<()>;

    // ---- 用户（登录 / 初始化管理员） ----
    async fn get_user_by_username(&self, username: &str) -> Result<Option<User>>;
    /// 按用户 id 判断是否仍存在（用于鉴权中间件的吊销检查：token 有效但用户已删除/停用则拒绝）。
    async fn user_exists(&self, user_id: &str) -> Result<bool>;
    async fn create_user(&self, user: &User) -> Result<()>;
    /// 按用户名 upsert（存在则更新密码等，不存在则插入），用于初始化/轮换管理员口令。
    async fn upsert_user(&self, user: &User) -> Result<()>;

    // ---- 白板快照（资源库留存） ----
    async fn save_whiteboard(&self, wb: &WhiteboardRecord) -> Result<()>;
    /// 取最近 `limit` 条白板记录（按创建时间倒序）。
    async fn get_whiteboards(&self, limit: usize) -> Result<Vec<WhiteboardRecord>>;

    // ---- 预警模型（年级感知） ----
    /// 取某班级全部学生档案（用于计算班级均分/标准差）。
    async fn get_students_in_class(&self, class_id: &str) -> Result<Vec<StudentProfile>>;
    /// 统计某生从 `since`（ISO 时间，含）以来「缺交」笔记的条数（notes.content 以 [缺交] 开头）。
    async fn count_missing_since(&self, student_id: &str, since: &str) -> Result<usize>;

    // ---- 同步事件（P2P 层 append-only 事件） ----
    /// 幂等插入一条同步事件；返回 `true` 表示首次写入，`false` 表示 `event_id` 已存在（重复）。
    async fn upsert_signed_event(&self, rec: &SignedEventRecord) -> Result<bool>;
    /// 按 `event_id` 查询同步事件。
    async fn get_signed_event(&self, event_id: &str) -> Result<Option<SignedEventRecord>>;
    /// 列出本节点全部同步事件的 `event_id`（用于交换事件集合摘要 / 补齐判定）。
    async fn all_signed_event_ids(&self) -> Result<Vec<String>>;
    /// 取最近 `limit` 条同步事件（按时间戳倒序），用于周期性重传补齐。
    async fn get_recent_signed_events(&self, limit: usize) -> Result<Vec<SignedEventRecord>>;
}

/// 返回今天的日期字符串（YYYY-MM-DD）。
pub fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

/// 基于 SQLite 的生产级实现。
#[derive(Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    /// 使用已建好的连接池构造存储（配合 main 里的 migrate 使用）。
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// 通过连接串创建实例（如 "sqlite:school-hub.db"），并运行迁移。
    pub async fn connect(url: &str) -> Result<Self> {
        let pool = SqlitePool::connect(url).await?;
        crate::migrator()
            .run(&pool)
            .await
            .map_err(|e| HubError::Msg(format!("migration failed: {e}")))?;
        Ok(Self { pool })
    }

    /// 暴露连接池引用（可选）。
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

/// 便捷类型别名：共享的动态存储引用。
pub type SharedStore = Arc<dyn Store>;

#[async_trait]
impl Store for SqliteStore {
    async fn get_profile(&self, student_id: &str) -> Result<Option<StudentProfile>> {
        let row = sqlx::query("SELECT profile_json FROM students WHERE id = ?")
            .bind(student_id)
            .fetch_optional(&self.pool)
            .await?;
        let Some(row) = row else { return Ok(None) };
        let data: String = row.get("profile_json");
        let mut profile: StudentProfile = serde_json::from_str(&data)?;
        profile.student_id = StudentId(student_id.to_string());
        Ok(Some(profile))
    }

    async fn save_profile(&self, profile: &StudentProfile) -> Result<()> {
        let id = profile.student_id.0.clone();
        let data = serde_json::to_string(profile)?;
        sqlx::query(
            "INSERT INTO students (id, profile_json) VALUES (?, ?)
             ON CONFLICT(id) DO UPDATE SET profile_json = excluded.profile_json",
        )
        .bind(&id)
        .bind(data)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn add_note(&self, note: &TeacherNote) -> Result<()> {
        // 确保学生档案存在。
        if self.get_profile(&note.student_id).await?.is_none() {
            let profile = StudentProfile {
                student_id: StudentId(note.student_id.clone()),
                ..Default::default()
            };
            self.save_profile(&profile).await?;
        }
        sqlx::query(
            "INSERT INTO notes (id, student_id, author, subject, content, visibility, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO NOTHING",
        )
        .bind(&note.id)
        .bind(&note.student_id)
        .bind(&note.author.0)
        .bind(note.subject.to_string())
        .bind(&note.content)
        .bind(note.visibility.to_string())
        .bind(&note.timestamp)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn get_notes(
        &self,
        student_id: &str,
        viewer: &UserId,
        viewer_role: &Role,
    ) -> Result<Vec<TeacherNote>> {
        let rows = sqlx::query(
            "SELECT id, author, subject, content, visibility, created_at
             FROM notes WHERE student_id = ?",
        )
        .bind(student_id)
        .fetch_all(&self.pool)
        .await?;

        let mut notes = Vec::new();
        for row in rows {
            let subject = Subject::from_str(&row.get::<String, _>("subject")).unwrap_or(Subject::Other);
            let visibility =
                Visibility::from_str(&row.get::<String, _>("visibility")).unwrap_or_default();
            let note = TeacherNote {
                id: row.get("id"),
                student_id: student_id.to_string(),
                author: UserId(row.get("author")),
                subject,
                timestamp: row.get("created_at"),
                content: row.get("content"),
                visibility,
            };
            if note_visible(&note, viewer, viewer_role) {
                notes.push(note);
            }
        }
        Ok(notes)
    }

    async fn get_warnings(&self, status_filter: Option<&str>) -> Result<Vec<Warning>> {
        let rows = match status_filter {
            Some(status) => {
                sqlx::query(
                    "SELECT id, student_id, rule_id, signals_json, severity, status, created_at, acknowledged_by
                     FROM warnings WHERE status = ?",
                )
                .bind(status)
                .fetch_all(&self.pool)
                .await?
            }
            None => {
                sqlx::query(
                    "SELECT id, student_id, rule_id, signals_json, severity, status, created_at, acknowledged_by
                     FROM warnings",
                )
                .fetch_all(&self.pool)
                .await?
            }
        };

        let mut warnings = Vec::new();
        for row in rows {
            warnings.push(warning_from_row(&row));
        }
        Ok(warnings)
    }

    async fn acknowledge_warning(&self, warning_id: &str, by: &UserId) -> Result<()> {
        let res = sqlx::query(
            "UPDATE warnings SET acknowledged_by = ?, status = 'Acknowledged' WHERE id = ?",
        )
        .bind(&by.0)
        .bind(warning_id)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() == 0 {
            return Err(HubError::NotFound(warning_id.to_string()));
        }
        Ok(())
    }

    async fn save_warning(&self, warning: &Warning) -> Result<()> {
        let signals = json!(warning.signals).to_string();
        sqlx::query(
            "INSERT INTO warnings (id, student_id, rule_id, signals_json, severity, status, created_at, acknowledged_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
               student_id = excluded.student_id,
               rule_id = excluded.rule_id,
               signals_json = excluded.signals_json,
               severity = excluded.severity,
               status = excluded.status,
               created_at = excluded.created_at,
               acknowledged_by = excluded.acknowledged_by",
        )
        .bind(&warning.id)
        .bind(&warning.student_id)
        .bind(&warning.rule_id)
        .bind(signals)
        .bind(warning.severity.to_string())
        .bind(warning.status.to_string())
        .bind(&warning.created_at)
        .bind(warning.acknowledged_by.as_ref().map(|u| u.0.clone()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn get_rules(&self) -> Result<Vec<WarningRule>> {
        let rows = sqlx::query(
            "SELECT id, name, conditions_json, time_window_hours, severity, enabled
             FROM warning_rules",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut rules = Vec::new();
        for row in rows {
            let conditions: Vec<crate::rules::RuleCondition> =
                serde_json::from_str(&row.get::<String, _>("conditions_json"))?;
            let enabled = row.get::<i64, _>("enabled") != 0;
            rules.push(WarningRule {
                id: row.get("id"),
                name: row.get("name"),
                conditions,
                time_window_hours: row.get("time_window_hours"),
                severity: Severity::from_str(&row.get::<String, _>("severity"))
                    .unwrap_or_default(),
                enabled,
            });
        }
        Ok(rules)
    }

    async fn add_rule(&self, rule: &WarningRule) -> Result<()> {
        let conditions = serde_json::to_string(&rule.conditions)?;
        sqlx::query(
            "INSERT INTO warning_rules (id, name, conditions_json, time_window_hours, severity, enabled)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&rule.id)
        .bind(&rule.name)
        .bind(conditions)
        .bind(rule.time_window_hours)
        .bind(rule.severity.to_string())
        .bind(rule.enabled as i64)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn update_rule(&self, rule: &WarningRule) -> Result<()> {
        let conditions = serde_json::to_string(&rule.conditions)?;
        let res = sqlx::query(
            "UPDATE warning_rules
             SET name = ?, conditions_json = ?, time_window_hours = ?, severity = ?, enabled = ?
             WHERE id = ?",
        )
        .bind(&rule.name)
        .bind(conditions)
        .bind(rule.time_window_hours)
        .bind(rule.severity.to_string())
        .bind(rule.enabled as i64)
        .bind(&rule.id)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() == 0 {
            return Err(HubError::NotFound(rule.id.clone()));
        }
        Ok(())
    }

    async fn delete_rule(&self, rule_id: &str) -> Result<()> {
        let res = sqlx::query("DELETE FROM warning_rules WHERE id = ?")
            .bind(rule_id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(HubError::NotFound(rule_id.to_string()));
        }
        Ok(())
    }

    async fn get_user_by_username(&self, username: &str) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, name, password_hash, role, subjects, class_ids FROM users WHERE name = ?",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else { return Ok(None) };
        let subjects = row
            .get::<Option<String>, _>("subjects")
            .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
            .unwrap_or_default();
        let class_ids = row
            .get::<Option<String>, _>("class_ids")
            .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
            .unwrap_or_default();
        let user = User {
            id: row.get("id"),
            name: row.get("name"),
            password_hash: row.get("password_hash"),
            role: Role::from_str(&row.get::<String, _>("role")).unwrap_or_default(),
            subjects,
            class_ids,
        };
        Ok(Some(user))
    }

    async fn user_exists(&self, user_id: &str) -> Result<bool> {
        let row = sqlx::query("SELECT 1 FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.is_some())
    }

    async fn create_user(&self, user: &User) -> Result<()> {
        let subjects = json!(user.subjects).to_string();
        let class_ids = json!(user.class_ids).to_string();
        sqlx::query(
            "INSERT INTO users (id, name, password_hash, role, subjects, class_ids)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&user.id)
        .bind(&user.name)
        .bind(&user.password_hash)
        .bind(user.role.to_string())
        .bind(subjects)
        .bind(class_ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn upsert_user(&self, user: &User) -> Result<()> {
        let subjects = json!(user.subjects).to_string();
        let class_ids = json!(user.class_ids).to_string();
        sqlx::query(
            "INSERT INTO users (id, name, password_hash, role, subjects, class_ids)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(name) DO UPDATE SET
                password_hash = excluded.password_hash,
                role          = excluded.role,
                subjects      = excluded.subjects,
                class_ids     = excluded.class_ids",
        )
        .bind(&user.id)
        .bind(&user.name)
        .bind(&user.password_hash)
        .bind(user.role.to_string())
        .bind(subjects)
        .bind(class_ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn save_whiteboard(&self, wb: &WhiteboardRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO whiteboards (id, doc_id, author, content_json, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
               doc_id = excluded.doc_id,
               author = excluded.author,
               content_json = excluded.content_json,
               created_at = excluded.created_at",
        )
        .bind(&wb.id)
        .bind(&wb.doc_id)
        .bind(&wb.author.0)
        .bind(&wb.content_json)
        .bind(&wb.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn get_whiteboards(&self, limit: usize) -> Result<Vec<WhiteboardRecord>> {
        let rows = sqlx::query(
            "SELECT id, doc_id, author, content_json, created_at
             FROM whiteboards ORDER BY created_at DESC LIMIT ?",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        let mut wbs = Vec::new();
        for row in rows {
            wbs.push(WhiteboardRecord {
                id: row.get("id"),
                doc_id: row.get("doc_id"),
                author: UserId(row.get("author")),
                content_json: row.get("content_json"),
                created_at: row.get("created_at"),
            });
        }
        Ok(wbs)
    }

    async fn get_students_in_class(&self, class_id: &str) -> Result<Vec<StudentProfile>> {
        let rows = sqlx::query(
            "SELECT profile_json FROM students
             WHERE json_extract(profile_json, '$.class_id') = ?",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await?;
        let mut profiles = Vec::new();
        for row in rows {
            let data: String = row.get("profile_json");
            let profile: StudentProfile = serde_json::from_str(&data)?;
            profiles.push(profile);
        }
        Ok(profiles)
    }

    async fn count_missing_since(&self, student_id: &str, since: &str) -> Result<usize> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS n FROM notes
             WHERE student_id = ? AND content LIKE '[缺交]%' AND created_at >= ?",
        )
        .bind(student_id)
        .bind(since)
        .fetch_one(&self.pool)
        .await?;
        let n: i64 = row.get("n");
        Ok(n.max(0) as usize)
    }

    async fn upsert_signed_event(&self, rec: &SignedEventRecord) -> Result<bool> {
        // 幂等：event_id 已存在时不覆盖，直接判定为重复（返回 false）。
        let res = sqlx::query(
            "INSERT INTO signed_events (event_id, author, timestamp, trace_id, public_key, payload, signature, received_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(event_id) DO NOTHING",
        )
        .bind(&rec.event_id)
        .bind(&rec.author)
        .bind(&rec.timestamp)
        .bind(&rec.trace_id)
        .bind(&rec.public_key)
        .bind(&rec.payload)
        .bind(&rec.signature)
        .bind(crate::store::today())
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    async fn get_signed_event(&self, event_id: &str) -> Result<Option<SignedEventRecord>> {
        let row = sqlx::query(
            "SELECT event_id, author, timestamp, trace_id, public_key, payload, signature FROM signed_events WHERE event_id = ?",
        )
        .bind(event_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else { return Ok(None) };
        Ok(Some(SignedEventRecord {
            event_id: row.get("event_id"),
            author: row.get("author"),
            timestamp: row.get("timestamp"),
            trace_id: row.get("trace_id"),
            public_key: row.get("public_key"),
            payload: row.get("payload"),
            signature: row.get("signature"),
        }))
    }

    async fn all_signed_event_ids(&self) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT event_id FROM signed_events").fetch_all(&self.pool).await?;
        Ok(rows.iter().map(|r| r.get("event_id")).collect())
    }

    async fn get_recent_signed_events(&self, limit: usize) -> Result<Vec<SignedEventRecord>> {
        let rows = sqlx::query(
            "SELECT event_id, author, timestamp, trace_id, public_key, payload, signature FROM signed_events ORDER BY timestamp DESC LIMIT ?",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        let mut recs = Vec::with_capacity(rows.len());
        for row in rows {
            recs.push(SignedEventRecord {
                event_id: row.get("event_id"),
                author: row.get("author"),
                timestamp: row.get("timestamp"),
                trace_id: row.get("trace_id"),
                public_key: row.get("public_key"),
                payload: row.get("payload"),
                signature: row.get("signature"),
            });
        }
        Ok(recs)
    }
}

/// 从查询行构造 Warning。
fn warning_from_row(row: &sqlx::sqlite::SqliteRow) -> Warning {
    Warning {
        id: row.get("id"),
        student_id: row.get("student_id"),
        rule_id: row.get("rule_id"),
        signals: serde_json::from_str::<Vec<String>>(&row.get::<String, _>("signals_json"))
            .unwrap_or_default(),
        severity: Severity::from_str(&row.get::<String, _>("severity")).unwrap_or_default(),
        status: AlertStatus::from_str(&row.get::<String, _>("status")).unwrap_or_default(),
        created_at: row.get("created_at"),
        acknowledged_by: row
            .get::<Option<String>, _>("acknowledged_by")
            .map(UserId),
    }
}

/// 按可见范围与查看者角色过滤一条笔记。
/// - Admin 可见全部；HeadTeacher 可见非 Private；Teacher 不可见 HeadTeacher 级、不可见他人 Private。
fn note_visible(note: &TeacherNote, viewer: &UserId, role: &Role) -> bool {
    match role {
        Role::Admin => true,
        Role::HeadTeacher => !matches!(note.visibility, Visibility::Private)
            || note.author == *viewer,
        Role::Teacher => match note.visibility {
            Visibility::Private => note.author == *viewer,
            Visibility::SubjectGroup | Visibility::GradeGroup => true,
            Visibility::HeadTeacher => false,
        },
    }
}