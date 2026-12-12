//! `GradeStore` 的 sqlx 实现：桌面端本地库（hw.db）driver。
//!
//! 这是 C/S 迁移第一步的「本地实现」端点：调用方只认
//! [`homework_ports::GradeStore`]，将来换 HTTP driver 时调用方一行不用改。
//!
//! ## 为什么保留原 facade 的 `list_students` 等函数不动
//!
//! 那些函数被 700+ 测试、Android UniFFI、桌面其它命令直接引用。
//! 一次性全量改签名 blast radius 太大；本实现先用与既有 worker **逐字一致的 SQL**
//! 提供同一份数据，等导出链切过来并验证逐格一致后，再考虑逐步收编其它读路径。
//!
//! ## 安全约束（提示词 §6）
//!
//! `teacher_id` 由构造时注入（桌面端来自登录态），**不是**端口方法参数。
//! 本 driver 在每次 `grade_snapshot` 时都重新校验归属，不缓存「已验证」状态：
//! 数据库可能被另一个进程改动，缓存的归属结论会过期。

use homework_ports::error::{CoreError, CoreResult};
use homework_ports::grade::{
    GradeAssignmentRow, GradeSnapshot, GradeStore, GradeStudentRow, GradeSubmissionRow,
};
use sqlx::{Row, SqlitePool};

/// 本地 SQLite 成绩单 driver。
///
/// 持连接池 + 注入的教师 id；clone 很便宜（池是 `Arc` 内部），便于同时挂到
/// 多个 Tauri 命令上。
#[derive(Clone)]
pub struct SqliteGradeStore {
    pool: SqlitePool,
    teacher_id: i32,
}

impl SqliteGradeStore {
    /// 构造 driver。`teacher_id` 必须来自服务端托管的登录态，禁止由前端传入。
    pub fn new(pool: SqlitePool, teacher_id: i32) -> Self {
        Self { pool, teacher_id }
    }
}

#[async_trait::async_trait]
impl GradeStore for SqliteGradeStore {
    async fn grade_snapshot(&self, class_id: i32) -> CoreResult<GradeSnapshot> {
        // 归属闸 + 班级名一次查完：与 facade::assert_class_owner 的判定口径一致
        // （owner 不符 / 不存在都挡下），但错误信息不回显班级归属细节（§6）。
        let row = sqlx::query("SELECT name, teacher_id FROM classes WHERE id = ?")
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

        // 以下 SQL 与 db/worker 的 get_students / get_assignments /
        // get_all_submissions 逐字一致（含 ORDER BY），保证与 facade 导出逐格一致。
        let student_rows = sqlx::query(
            "SELECT id, student_number, name FROM students WHERE class_id = ? ORDER BY student_number",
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

        let assignment_rows = sqlx::query(
            "SELECT id, date, title FROM assignments WHERE class_id = ? ORDER BY date, id",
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
             WHERE a.class_id = ?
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::facade;
    use homework_ports::error::CoreError;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::str::FromStr;

    async fn temp_pool() -> SqlitePool {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        crate::db::ensure_grade_level_column(&pool).await.unwrap();
        pool
    }

    /// 端口快照必须与既有 facade 的三条查询**逐字段一致**：
    /// 这是「C/S 切换不改变档案内容」的可测试证据，也是导出逐格一致的保证。
    #[tokio::test]
    async fn snapshot_matches_facade_queries_field_by_field() {
        let pool = temp_pool().await;
        let teacher = facade::register_user(&pool, "grade_t", "pw", "grade_t")
            .await
            .unwrap()
            .id;
        let class_id = facade::add_class(&pool, teacher, "成绩班")
            .await
            .unwrap();

        // 两名学生（乱序插入，验证端口的 ORDER BY student_number 与 worker 一致）
        for (num, name) in [("0002", "李四"), ("0001", "张三")] {
            sqlx::query("INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?)")
                .bind(class_id)
                .bind(num)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
        }
        let asg = facade::add_assignment(
            &pool,
            class_id,
            "2026-10-01",
            "语文",
            "第一次作业",
            crate::db::models::ExamType::Regular,
        )
        .await
        .unwrap();
        let students = facade::list_students(&pool, class_id).await.unwrap();
        facade::upsert_submission(
            &pool,
            asg.id,
            students[0].id,
            "已交",
            &Some("85".to_string()),
            "无需订正",
            &None,
            &None,
        )
        .await
        .unwrap();

        let store = SqliteGradeStore::new(pool.clone(), teacher);
        let snap = store.grade_snapshot(class_id).await.unwrap();

        assert_eq!(snap.class_name, "成绩班");
        let facade_students = facade::list_students(&pool, class_id).await.unwrap();
        assert_eq!(snap.students.len(), facade_students.len());
        for (got, want) in snap.students.iter().zip(facade_students.iter()) {
            assert_eq!((got.id, &got.student_number, &got.name),
                       (want.id, &want.student_number, &want.name));
        }
        // 端口按学号升序（与 worker 一致），不按插入顺序
        assert_eq!(snap.students[0].student_number, "0001");

        let facade_asgs = facade::list_assignments(&pool, class_id).await.unwrap();
        assert_eq!(snap.assignments.len(), facade_asgs.len());
        for (got, want) in snap.assignments.iter().zip(facade_asgs.iter()) {
            assert_eq!((got.id, &got.date, &got.title), (want.id, &want.date, &want.title));
        }

        let facade_subs = facade::get_submissions(&pool, class_id).await.unwrap();
        assert_eq!(snap.submissions.len(), facade_subs.len());
        let got = &snap.submissions[0];
        let want = facade_subs
            .iter()
            .find(|s| s.student_id == got.student_id && s.assignment_id == got.assignment_id)
            .unwrap();
        assert_eq!((got.status.as_str(), got.score.as_deref()),
                   (want.status.as_str(), want.score.as_deref()));
    }

    /// 归属闸：越权与不存在分别报稳定码，且不回显班级归属细节（§6）。
    #[tokio::test]
    async fn snapshot_enforces_owner_and_hides_details() {
        let pool = temp_pool().await;
        let owner = facade::register_user(&pool, "owner", "pw", "owner")
            .await
            .unwrap()
            .id;
        let other = facade::register_user(&pool, "other", "pw", "other")
            .await
            .unwrap()
            .id;
        let class_id = facade::add_class(&pool, owner, "私密班").await.unwrap();

        let wrong = SqliteGradeStore::new(pool.clone(), other)
            .grade_snapshot(class_id)
            .await
            .unwrap_err();
        assert_eq!(wrong.code(), "FORBIDDEN");
        assert!(!wrong.detail().contains(&class_id.to_string()));
        assert!(!wrong.detail().contains("owner"));

        let missing = SqliteGradeStore::new(pool.clone(), owner)
            .grade_snapshot(9999)
            .await
            .unwrap_err();
        assert_eq!(missing.code(), "NOT_FOUND");
        assert!(matches!(missing, CoreError::NotFound(_)));
    }
}
