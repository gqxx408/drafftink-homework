//! SQLite 生产级存储实现（`SqliteStore`）。
//!
//! **整个文件由 `sqlx` feature 门控**（见 lib.rs 与 Cargo.toml 的 feature 说明）：
//! 移动端用 rusqlite，它的 `libsqlite3-sys` 与本文件的 sqlx 都要链接符号
//! `sqlite3`，同一二进制不能共存——所以 sqlx 必须是可选的。
//! 领域契约 [`crate::store::Store`] 在无 sqlx 的依赖树下也能用。

use async_trait::async_trait;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use std::str::FromStr;

use crate::error::{HubError, Result};
use crate::models::{
    AlertStatus, AuditRecord, Role, RoleAssignment, Severity, SignedEventRecord, StudentId,
    StudentProfile, Subject, TeacherNote, User, UserId, Visibility, Warning, WhiteboardRecord,
};
use crate::rules::WarningRule;
use crate::store::Store;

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
// `SharedStore` 别名已移回 store.rs（它只是 `Arc<dyn Store>`，不需要 sqlx）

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
            let subject =
                Subject::from_str(&row.get::<String, _>("subject")).unwrap_or(Subject::Other);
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
                severity: Severity::from_str(&row.get::<String, _>("severity")).unwrap_or_default(),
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
        let rows = sqlx::query("SELECT event_id FROM signed_events")
            .fetch_all(&self.pool)
            .await?;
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

    async fn claim_event(&self, event_id: &str, topic: &str, payload_hash: &str) -> Result<bool> {
        let changed = sqlx::query(
            "INSERT OR IGNORE INTO processed_events (event_id, topic, payload_hash, processed_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(event_id)
        .bind(topic)
        .bind(payload_hash)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(changed.rows_affected() > 0)
    }

    async fn release_event(&self, event_id: &str) -> Result<()> {
        sqlx::query("DELETE FROM processed_events WHERE event_id = ?")
            .bind(event_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn record_audit(&self, record: &AuditRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO audit_log (id, occurred_at, actor, action, target, result, detail)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&record.id)
        .bind(&record.occurred_at)
        .bind(&record.actor)
        .bind(&record.action)
        .bind(&record.target)
        .bind(&record.result)
        .bind(&record.detail)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn list_audit(
        &self,
        actor: Option<&str>,
        action: Option<&str>,
        target: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditRecord>> {
        let mut sql = String::from(
            "SELECT id, occurred_at, actor, action, target, result, detail
               FROM audit_log WHERE 1=1",
        );
        if actor.is_some() {
            sql.push_str(" AND actor = ?");
        }
        if action.is_some() {
            sql.push_str(" AND action = ?");
        }
        if target.is_some() {
            sql.push_str(" AND target = ?");
        }
        sql.push_str(" ORDER BY occurred_at DESC, rowid DESC LIMIT ?");
        let mut q = sqlx::query(&sql);
        if let Some(v) = actor {
            q = q.bind(v);
        }
        if let Some(v) = action {
            q = q.bind(v);
        }
        if let Some(v) = target {
            q = q.bind(v);
        }
        q = q.bind(limit.clamp(1, 500) as i64);
        let rows = q.fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .map(|r| AuditRecord {
                id: r.get("id"),
                occurred_at: r.get("occurred_at"),
                actor: r.get("actor"),
                action: r.get("action"),
                target: r.get("target"),
                result: r.get("result"),
                detail: r.get("detail"),
            })
            .collect())
    }

    async fn role_window(
        &self,
        subject_key: &str,
    ) -> Result<Option<(String, Option<String>, Option<String>)>> {
        let row = sqlx::query(
            "SELECT COALESCE(semester,''), role_valid_from, role_valid_until
               FROM users WHERE id = ?",
        )
        .bind(subject_key)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some((
            row.get(0),
            row.get("role_valid_from"),
            row.get("role_valid_until"),
        )))
    }

    async fn list_role_assignments(&self, subject_key: &str) -> Result<Vec<RoleAssignment>> {
        let rows = sqlx::query(
            "SELECT id, subject_key, role, semester, valid_from, valid_until, created_at
               FROM role_assignments WHERE subject_key = ? ORDER BY valid_from DESC",
        )
        .bind(subject_key)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(role_assignment_from_row).collect()
    }

    async fn all_role_assignments(&self) -> Result<Vec<RoleAssignment>> {
        let rows = sqlx::query(
            "SELECT id, subject_key, role, semester, valid_from, valid_until, created_at
               FROM role_assignments ORDER BY valid_from DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(role_assignment_from_row).collect()
    }

    async fn upsert_role_assignment(&self, assignment: &RoleAssignment) -> Result<()> {
        sqlx::query(
            "INSERT INTO role_assignments
             (id, subject_key, role, semester, valid_from, valid_until, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
               role = excluded.role,
               semester = excluded.semester,
               valid_from = excluded.valid_from,
               valid_until = excluded.valid_until",
        )
        .bind(&assignment.id)
        .bind(&assignment.subject_key)
        .bind(assignment.role.as_str())
        .bind(&assignment.semester)
        .bind(&assignment.valid_from)
        .bind(&assignment.valid_until)
        .bind(&assignment.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete_role_assignment(&self, id: &str) -> Result<bool> {
        let changed = sqlx::query("DELETE FROM role_assignments WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(changed.rows_affected() > 0)
    }
}

fn role_assignment_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<RoleAssignment> {
    let raw: String = row.get("role");
    Ok(RoleAssignment {
        id: row.get("id"),
        subject_key: row.get("subject_key"),
        role: Role::from_str(&raw).unwrap_or_default(),
        semester: row.get("semester"),
        valid_from: row.get("valid_from"),
        valid_until: row.get("valid_until"),
        created_at: row.get("created_at"),
    })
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
        acknowledged_by: row.get::<Option<String>, _>("acknowledged_by").map(UserId),
    }
}

/// 按可见范围与查看者角色过滤一条笔记。
/// - Admin 可见全部；HeadTeacher 可见非 Private；Teacher 不可见 HeadTeacher 级、不可见他人 Private。
fn note_visible(note: &TeacherNote, viewer: &UserId, role: &Role) -> bool {
    match role {
        Role::Admin => true,
        Role::HeadTeacher => {
            !matches!(note.visibility, Visibility::Private) || note.author == *viewer
        }
        Role::Teacher => match note.visibility {
            Visibility::Private => note.author == *viewer,
            Visibility::SubjectGroup | Visibility::GradeGroup => true,
            Visibility::HeadTeacher => false,
        },
    }
}
