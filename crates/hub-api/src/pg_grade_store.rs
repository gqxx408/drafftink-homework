//! `GradeStore` 的 PostgreSQL driver：服务端权威业务库（C/S 迁移后的生产实现）。
//!
//! 与 `homework_core::grade_store::SqliteGradeStore` 实现同一个
//! [`homework_ports::GradeStore`] trait——SQL 语义一致（含 ORDER BY），
//! 只有 PG 的类型差异需要适配：
//! - `assignments.date` 在 PG 是 `DATE`，SQLite 是 `TEXT` → SQL 里 `::text` 投影，
//!   让端口 DTO 的 `String` 在两端都能 `try_get`，不把 chrono 类型漏进端口层。
//! - `username` / `status` 在 PG 是 `VARCHAR`，try_get::<String> 同样可行。
//!
//! 归属校验口径与 SQLite driver 一致：每次调用现查 `users.username = JWT sub`
//! 得 teacher_id 并校验班级归属，不缓存。

use sqlx::{PgPool, Row};

use homework_ports::error::{CoreError, CoreResult};
use homework_ports::grade::{
    GradeAssignmentRow, GradeSnapshot, GradeStore, GradeStudentRow, GradeSubmissionRow,
};

/// PG 版成绩单 driver。
#[derive(Clone)]
pub struct PgGradeStore {
    pool: PgPool,
    teacher_id: i32,
}

impl PgGradeStore {
    pub fn new(pool: PgPool, teacher_id: i32) -> Self {
        Self { pool, teacher_id }
    }
}

#[async_trait::async_trait]
impl GradeStore for PgGradeStore {
    async fn grade_snapshot(&self, class_id: i32) -> CoreResult<GradeSnapshot> {
        let row = sqlx::query("SELECT name, teacher_id FROM classes WHERE id = $1")
            .bind(class_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let class_name: String = match row {
            Some(r) => {
                let owner: i32 = r
                    .try_get("teacher_id")
                    .map_err(|e| CoreError::Storage(e.to_string()))?;
                if owner != self.teacher_id {
                    return Err(CoreError::Forbidden("无权访问该班级".into()));
                }
                r.try_get("name")
                    .map_err(|e| CoreError::Storage(e.to_string()))?
            }
            None => return Err(CoreError::NotFound("班级不存在".into())),
        };

        let student_rows = sqlx::query(
            "SELECT id, student_number, name FROM students WHERE class_id = $1 ORDER BY student_number",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        let students: Vec<GradeStudentRow> = student_rows
            .iter()
            .map(|r| {
                Ok(GradeStudentRow {
                    id: r.try_get("id").map_err(|e| CoreError::Storage(e.to_string()))?,
                    student_number: r
                        .try_get("student_number")
                        .map_err(|e| CoreError::Storage(e.to_string()))?,
                    name: r.try_get("name").map_err(|e| CoreError::Storage(e.to_string()))?,
                })
            })
            .collect::<CoreResult<Vec<_>>>()?;

        // PG 的 DATE → ::text 投影，与 SQLite 的 TEXT 行为对齐（格式 YYYY-MM-DD）。
        let assignment_rows = sqlx::query(
            "SELECT id, date::text AS date, title FROM assignments WHERE class_id = $1 ORDER BY date, id",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        let assignments: Vec<GradeAssignmentRow> = assignment_rows
            .iter()
            .map(|r| {
                Ok(GradeAssignmentRow {
                    id: r.try_get("id").map_err(|e| CoreError::Storage(e.to_string()))?,
                    date: r.try_get("date").map_err(|e| CoreError::Storage(e.to_string()))?,
                    title: r
                        .try_get("title")
                        .map_err(|e| CoreError::Storage(e.to_string()))?,
                })
            })
            .collect::<CoreResult<Vec<_>>>()?;

        let submission_rows = sqlx::query(
            "SELECT sub.student_id, sub.assignment_id, sub.status, sub.score
             FROM submissions sub
             JOIN assignments a ON a.id = sub.assignment_id
             WHERE a.class_id = $1
             ORDER BY a.date, sub.student_id",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        let submissions: Vec<GradeSubmissionRow> = submission_rows
            .iter()
            .map(|r| {
                Ok(GradeSubmissionRow {
                    student_id: r
                        .try_get("student_id")
                        .map_err(|e| CoreError::Storage(e.to_string()))?,
                    assignment_id: r
                        .try_get("assignment_id")
                        .map_err(|e| CoreError::Storage(e.to_string()))?,
                    status: r
                        .try_get("status")
                        .map_err(|e| CoreError::Storage(e.to_string()))?,
                    score: r
                        .try_get("score")
                        .map_err(|e| CoreError::Storage(e.to_string()))?,
                })
            })
            .collect::<CoreResult<Vec<_>>>()?;

        Ok(GradeSnapshot {
            class_name,
            students,
            assignments,
            submissions,
        })
    }
}
