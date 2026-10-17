//! sqlx（桌面）→ 端口快照的适配器：**只做 I/O，不含任何领域规则**。
//!
//! 这是桌面端唯一允许为造快照而碰 SQL 的地方。它读出原始行，交给
//! [`homework_domain::merge::build_snapshot`] 组装——合并规则（去重、分桶、
//! 学科归属）与判定都在 domain 层，两个 driver 共用同一份。
//!
//! 改造前这里混着 SQL 与判定（`LocalWarningEngine::evaluate_student`），
//! 移动端换 rusqlite 时只能把判定抄一遍= 双判定源。
//! 现在的分工：
//!
//! ```text
//!   [sqlx_repo]        [homework_domain]        [driver 回写]
//!   读原始行   ──►     合并 + 判定     ──►     UPSERT / ACK
//!   （本文件）          （两端共用）            （本文件）
//! ```

use homework_ports::error::{CoreError, CoreResult};
use homework_ports::snapshot::{ClassRow, ClassSnapshot, SnapshotRepository};
use sqlx::{Row, SqlitePool};

use crate::hub::local_engine::WINDOW_HOURS;

/// 窗口天数（供调用方从 Clock 取 `days_ago` 用）。
///
/// 口径与旧的 `WINDOW_HOURS / 24` 一致（336h = 14 天），但换成**天**这个单位：
/// 判定是按 `YYYY-MM-DD` 字符串比较切窗口的，用小时会让人误以为存在
/// 「36 小时前」这种精度，实际没有。
pub const fn window_days() -> i64 {
    WINDOW_HOURS / 24
}

/// 把任意可`Display` 的错误收敛成稳定错误码（FFI 边界不允许漏出散文）。
///
/// 用泛型而不是 `anyhow::Error`：sqlx 的方法直接返回 `sqlx::Error`，
/// 包一层 `anyhow` 会丢类型信息，而我们需要看错误**文本**来区分
/// 「唯一约束冲突」（可退避重试）与「磁盘 IO 错误」（不能重试）。
fn map_err<E: std::fmt::Display>(e: E) -> CoreError {
    let msg = e.to_string();
    if msg.contains("UNIQUE constraint failed") {
        CoreError::Conflict(msg)
    } else {
        CoreError::Storage(msg)
    }
}

/// 基于 sqlx 连接池的快照仓储（桌面端）。
pub struct SqlxSnapshotRepo {
    pool: SqlitePool,
}

impl SqlxSnapshotRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl SnapshotRepository for SqlxSnapshotRepo {
    async fn class(&self, class_id: i32) -> CoreResult<Option<ClassRow>> {
        let row = sqlx::query(
            "SELECT id, name, COALESCE(class_uid, '') AS class_uid FROM classes WHERE id = ?",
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

    async fn students(&self, class_id: i32) -> CoreResult<Vec<homework_ports::snapshot::StudentRow>> {
        let rows = sqlx::query(
            "SELECT id, class_id, student_number, name FROM students
             WHERE class_id = ? ORDER BY student_number",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(rows
            .into_iter()
            .map(|r| homework_ports::snapshot::StudentRow {
                id: r.get("id"),
                class_id: r.get("class_id"),
                student_number: r.get("student_number"),
                name: r.get("name"),
            })
            .collect())
    }

    async fn subject_raws(&self, class_id: i32) -> CoreResult<Vec<String>> {
        sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT subject FROM assignments WHERE class_id = ?",
        )
        .bind(class_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)
    }

    async fn class_id_of(&self, student_id: i32) -> CoreResult<i32> {
        let v: Option<i32> = sqlx::query_scalar("SELECT class_id FROM students WHERE id = ?")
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
    ) -> CoreResult<Vec<homework_ports::snapshot::SubmissionRow>> {
        let rows = sqlx::query(
            "SELECT a.date AS date, a.title AS title, a.exam_type AS exam_type,
                    a.subject AS subject, sub.status AS status, sub.score AS score
             FROM submissions sub
             JOIN assignments a ON a.id = sub.assignment_id
             WHERE a.class_id = ? AND sub.student_id = ?
             ORDER BY a.date ASC, a.id ASC",
        )
        .bind(class_id)
        .bind(student_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(rows
            .into_iter()
            .map(|r| homework_ports::snapshot::SubmissionRow {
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
        class_key: &str,
        student_number: &str,
        exclude_author: &str,
    ) -> CoreResult<Vec<homework_ports::snapshot::RemoteEventRow>> {
        let rows = sqlx::query(
            "SELECT assignment_id, subject, work_type, kind, score, max_score, occurred_at, author
             FROM p2p_remote_events
             WHERE class_key = ? AND student_number = ? AND author <> ?
             ORDER BY occurred_at ASC",
        )
        .bind(class_key)
        .bind(student_number)
        .bind(exclude_author)
        .fetch_all(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(rows
            .into_iter()
            .map(|r| homework_ports::snapshot::RemoteEventRow {
                assignment_key: r.get("assignment_id"),
                subject: r.get("subject"),
                work_type: r.get("work_type"),
                kind: r.get("kind"),
                score: r.get("score"),
                max_score: r.get("max_score"),
                occurred_at: r.get("occurred_at"),
                author: r.get("author"),
            })
            .collect())
    }

    async fn upsert_warning(&self, w: &homework_ports::snapshot::WarningWrite) -> CoreResult<()> {
        let row = crate::db::models::LocalWarning {
            student_id: w.student_id,
            warning_id: w.warning_id.clone(),
            reason: w.reason.clone(),
            severity: w.severity.clone(),
            status: w.status.clone(),
            created_at: chrono::Utc::now(),
        };
        crate::db::worker::upsert_local_warning(&self.pool, &row)
            .await
            .map_err(map_err)
    }

    async fn acknowledge_warning(&self, warning_id: &str) -> CoreResult<()> {
        sqlx::query(
            "UPDATE local_warnings SET status = 'Acknowledged'
             WHERE warning_id = ? AND status = 'Open'",
        )
        .bind(warning_id)
        .execute(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(())
    }
}

/// 造一个班的完整快照（**纯读取，零判定**）。
///
/// `since` 由调用方从 [`homework_ports::Clock`] 取——判定层自己不碰时钟，
/// 这样窗口起点在桌面/移动/测试三处完全一致（跨设备时区漂移的根治点）。
pub async fn build_class_snapshot(
    repo: &dyn SnapshotRepository,
    class_id: i32,
    subject_filter: Option<&str>,
    since: &str,
    peer_id: &str,
) -> CoreResult<ClassSnapshot> {
    use homework_ports::snapshot::{
        RemoteEventRow, StudentRow, SubmissionRow,
    };

    let Some(class) = repo.class(class_id).await? else {
        // 班级不存在 → 空快照（判定层会自然产出空决策，不写库）
        return Ok(homework_domain::merge::build_snapshot(
            ClassRow { id: class_id, name: String::new(), class_uid: String::new() },
            String::new(),
            subject_filter,
            &[],
            &[],
            &[],
            since,
        ));
    };
    let class_key = homework_domain::merge::class_key_of(class.id, &class.name, &class.class_uid);

    let subject_raws = repo.subject_raws(class_id).await?;
    let roster: Vec<StudentRow> = repo.students(class_id).await?;

    // 逐个学生读本机 + 远端（SQLite 单写者，本来也没法并行）
    let mut per_student: Vec<(Vec<SubmissionRow>, Vec<RemoteEventRow>)> =
        Vec::with_capacity(roster.len());
    for stu in &roster {
        let local = repo.local_submissions(class_id, stu.id).await?;
        let remote = repo
            .remote_events(&class_key, &stu.student_number, peer_id)
            .await?;
        per_student.push((local, remote));
    }

    // 合并 + 分桶 + 编号全部交给 domain 层（两端共用同一份规则）
    Ok(homework_domain::merge::build_snapshot(
        class,
        class_key,
        subject_filter,
        &subject_raws,
        &roster,
        &per_student,
        since,
    ))
}
