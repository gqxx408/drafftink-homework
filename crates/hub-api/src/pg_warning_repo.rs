//! `SnapshotRepository` 的 PostgreSQL driver（服务端预警重算）。
//!
//! 与桌面版的 `SqlxSnapshotRepo` 实现**同一个端口**，复用
//! `homework_domain::decide_class` 唯一判定源——C/S 两端预警口径不会漂移。
//!
//! PG schema 与 hw.db 有三处差异，在此显式收敛（不为此改领域层）：
//! - `classes.class_uid`：PG 无列 → 空串（`class_key_of` 会按 id+name 兜底）；
//! - `assignments.exam_type`：PG 无列 → `'regular'`（ExamType::Regular 的落库值，
//!   判定层默认难度基准，不会因为缺列把成绩误判成回家作业）；
//! - `p2p_remote_events`：PG 无表 → 远端事件恒空。C/S 模式下成绩直接写服务端，
//!   同事之间不再走 P2P 投影，本地那条 `remote_events` 分支在服务端无数据来源。
//!
//! 其余方法按 PG 方言（$n 占位、`DATE` 投影为文本）逐条对齐 SQLite 版语义。

use homework_ports::snapshot::{
    ClassRow, RemoteEventRow, SnapshotRepository, StudentRow, SubmissionRow, WarningWrite,
};
use homework_ports::CoreError;
use sqlx::{PgPool, Row};

/// 把 sqlx 错误映射为端口错误（不回显细节，§6）。
fn map_err(e: sqlx::Error) -> CoreError {
    CoreError::Storage(format!("PG 预警仓储错误：{e}"))
}

pub struct PgSnapshotRepo {
    pool: PgPool,
}

impl PgSnapshotRepo {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl SnapshotRepository for PgSnapshotRepo {
    async fn class(&self, class_id: i32) -> Result<Option<ClassRow>, CoreError> {
        let row = sqlx::query(
            "SELECT id, name, ''::varchar AS class_uid FROM classes WHERE id = $1",
        )
        .bind(class_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(row.map(|r| ClassRow {
            id: r.get("id"),
            name: r.get("name"),
            class_uid: r.get("class_uid"),
        }))
    }

    async fn students(&self, class_id: i32) -> Result<Vec<StudentRow>, CoreError> {
        let rows = sqlx::query(
            "SELECT id, class_id, student_number, name FROM students
             WHERE class_id = $1 ORDER BY student_number",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(rows
            .into_iter()
            .map(|r| StudentRow {
                id: r.get("id"),
                class_id: r.get("class_id"),
                student_number: r.get("student_number"),
                name: r.get("name"),
            })
            .collect())
    }

    async fn subject_raws(&self, class_id: i32) -> Result<Vec<String>, CoreError> {
        sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT subject FROM assignments WHERE class_id = $1",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)
    }

    async fn class_id_of(&self, student_id: i32) -> Result<i32, CoreError> {
        let v: Option<i32> = sqlx::query_scalar("SELECT class_id FROM students WHERE id = $1")
            .bind(student_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_err)?;
        Ok(v.unwrap_or(-1))
    }

    async fn local_submissions(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> Result<Vec<SubmissionRow>, CoreError> {
        // PG 的 assignments.date 是 DATE，投影成 TEXT 与 SQLite/端口 DTO 对齐。
        // exam_type 无列 → 'regular'（见模块头）。
        let rows = sqlx::query(
            "SELECT a.date::text AS date, a.title AS title, 'regular'::varchar AS exam_type,
                    a.subject AS subject, sub.status AS status, sub.score AS score
             FROM submissions sub
             JOIN assignments a ON a.id = sub.assignment_id
             WHERE a.class_id = $1 AND sub.student_id = $2
             ORDER BY a.date ASC, a.id ASC",
        )
        .bind(class_id)
        .bind(student_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(rows
            .into_iter()
            .map(|r| SubmissionRow {
                date: r.get("date"),
                title: r.get("title"),
                exam_type: r.get("exam_type"),
                subject: r.get("subject"),
                status: r.get("status"),
                score: r.get("score"),
            })
            .collect())
    }

    async fn remote_events(
        &self,
        _class_key: &str,
        _student_number: &str,
        _exclude_author: &str,
    ) -> Result<Vec<RemoteEventRow>, CoreError> {
        // C/S 模式无 P2P 投影表：恒空，与桌面版「离线时少一份同事数据」的降级语义一致。
        Ok(Vec::new())
    }

    async fn upsert_warning(&self, w: &WarningWrite) -> Result<(), CoreError> {
        sqlx::query(
            "INSERT INTO local_warnings
                (student_id, warning_id, reason, severity, status, created_at)
             VALUES ($1,$2,$3,$4,$5, now())
             ON CONFLICT (warning_id) DO UPDATE SET
                student_id = EXCLUDED.student_id,
                reason     = EXCLUDED.reason,
                severity   = EXCLUDED.severity,
                status     = EXCLUDED.status,
                created_at = EXCLUDED.created_at",
        )
        .bind(w.student_id)
        .bind(&w.warning_id)
        .bind(&w.reason)
        .bind(&w.severity)
        .bind(&w.status)
        .execute(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(())
    }

    async fn acknowledge_warning(&self, warning_id: &str) -> Result<(), CoreError> {
        sqlx::query(
            "UPDATE local_warnings SET status = 'Acknowledged'
             WHERE warning_id = $1 AND status = 'Open'",
        )
        .bind(warning_id)
        .execute(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(())
    }

    // 其余读方法（分页/概览/作业列表等）非预警链路所需，沿用 trait 默认实现
    // 报「未实现」——比给出半吊子实现更诚实，调用方一眼知道该服务端化哪条读路径。
}
