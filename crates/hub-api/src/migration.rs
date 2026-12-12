//! SQLite → PostgreSQL 的业务数据迁移（C/S 迁移：本地 hw.db → 服务端权威库）。
//!
//! 按 `homework-core` 的表结构逐表搬迁：users → classes → students →
//! assignments → submissions。三个类型的差异在此收敛，调用方与 GradeStore 都不感知：
//! - `assignments.date`：SQLite TEXT `YYYY-MM-DD` → PG `DATE`
//! - `created_at`：SQLite TEXT `YYYY-MM-DD HH:MM:SS` → PG `TIMESTAMPTZ`
//! - `submissions.hub_synced`：SQLite INTEGER → PG BOOLEAN
//!
//! ## 幂等策略
//!
//! 按主键 `ON CONFLICT (id) DO UPDATE` UPSERT，可重复执行不产生重复行。
//! 保留源主键 ID：submissions 用 assignment_id / student_id 引用，
//! 重映射 ID 会破坏引用关系。迁移后必须推进 PG 的 sequence（见 `resync_sequences`），
//! 否则后续 INSERT 会撞已占用的 ID——这是手工迁移最常见的坑。
//!
//! ## 不迁移的表
//!
//! `local_warnings` 是本机预警缓存（中枢可重建），不是权威数据，不搬。
//! `exam_type` 在 PG 表结构里不存在，SQLite 侧的值丢弃（界面/判定不依赖它跨端一致）。

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use sqlx::{PgPool, Row, SqlitePool};

/// 一张表的搬迁计数。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub users: usize,
    pub classes: usize,
    pub students: usize,
    pub assignments: usize,
    pub submissions: usize,
}

fn parse_date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .with_context(|| format!("作业日期格式非法（应为 YYYY-MM-DD）：{s}"))
}

fn parse_ts(s: &str) -> Result<DateTime<Utc>> {
    // SQLite CURRENT_TIMESTAMP 产出 "YYYY-MM-DD HH:MM:SS"（无时区），按 UTC 解释。
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
        .map(|n| n.and_utc())
        .with_context(|| format!("时间戳格式非法：{s}"))
}

/// 清空 PG 业务表（仅本工具用）。顺序按外键依赖反向，RESTART IDENTITY 重置自增。
/// 用事务包裹，调用方中途失败可整体回滚。
pub async fn truncate_business_tables(pg: &PgPool) -> Result<()> {
    sqlx::query(
        "TRUNCATE TABLE submissions, assignments, students, classes, users RESTART IDENTITY CASCADE",
    )
    .execute(pg)
    .await
    .context("清空 PG 业务表失败")?;
    Ok(())
}

/// 把源 SQLite 的数据迁到目标 PG。`truncate=true` 时先清空目标（幂等重跑用）。
pub async fn migrate_sqlite_to_pg(
    sqlite: &SqlitePool,
    pg: &PgPool,
    truncate: bool,
) -> Result<MigrationReport> {
    // 目标库可能尚未补 role/grade_level/唯一索引——先幂等应用 schema 补丁（事务外）。
    crate::pg_schema::ensure_all(pg)
        .await
        .context("应用 PG schema 补丁失败")?;
    let mut tx = pg.begin().await.context("开启 PG 事务失败")?;
    if truncate {
        sqlx::query(
            "TRUNCATE TABLE submissions, assignments, students, classes, users RESTART IDENTITY CASCADE",
        )
        .execute(&mut *tx)
        .await
        .context("清空 PG 业务表失败")?;
    }

    // ── users ──
    let rows = sqlx::query(
        "SELECT id, username, password_hash, display_name, created_at FROM users ORDER BY id",
    )
    .fetch_all(sqlite)
    .await
    .context("读源 users 失败")?;
    for r in &rows {
        let created: DateTime<Utc> = parse_ts(r.get("created_at"))?;
        sqlx::query(
            "INSERT INTO users (id, username, password_hash, display_name, created_at)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (id) DO UPDATE SET
               username=EXCLUDED.username, password_hash=EXCLUDED.password_hash,
               display_name=EXCLUDED.display_name, created_at=EXCLUDED.created_at",
        )
        .bind(r.get::<i32, _>("id"))
        .bind(r.get::<String, _>("username"))
        .bind(r.get::<String, _>("password_hash"))
        .bind(r.get::<String, _>("display_name"))
        .bind(created)
        .execute(&mut *tx)
        .await
        .context("写 PG users 失败")?;
    }
    let users = rows.len();

    // ── classes ──
    let rows = sqlx::query(
        "SELECT id, teacher_id, name, semester, created_at FROM classes ORDER BY id",
    )
    .fetch_all(sqlite)
    .await
    .context("读源 classes 失败")?;
    for r in &rows {
        let created: DateTime<Utc> = parse_ts(r.get("created_at"))?;
        sqlx::query(
            "INSERT INTO classes (id, teacher_id, name, semester, created_at)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (id) DO UPDATE SET
               teacher_id=EXCLUDED.teacher_id, name=EXCLUDED.name,
               semester=EXCLUDED.semester, created_at=EXCLUDED.created_at",
        )
        .bind(r.get::<i32, _>("id"))
        .bind(r.get::<i32, _>("teacher_id"))
        .bind(r.get::<String, _>("name"))
        .bind(r.get::<Option<String>, _>("semester"))
        .bind(created)
        .execute(&mut *tx)
        .await
        .context("写 PG classes 失败")?;
    }
    let classes = rows.len();

    // ── students ──
    let rows = sqlx::query(
        "SELECT id, class_id, student_number, name FROM students ORDER BY id",
    )
    .fetch_all(sqlite)
    .await
    .context("读源 students 失败")?;
    for r in &rows {
        sqlx::query(
            "INSERT INTO students (id, class_id, student_number, name)
             VALUES ($1,$2,$3,$4)
             ON CONFLICT (id) DO UPDATE SET
               class_id=EXCLUDED.class_id, student_number=EXCLUDED.student_number,
               name=EXCLUDED.name",
        )
        .bind(r.get::<i32, _>("id"))
        .bind(r.get::<i32, _>("class_id"))
        .bind(r.get::<String, _>("student_number"))
        .bind(r.get::<String, _>("name"))
        .execute(&mut *tx)
        .await
        .context("写 PG students 失败")?;
    }
    let students = rows.len();

    // ── assignments（date: TEXT → DATE）──
    let rows = sqlx::query(
        "SELECT id, class_id, date, subject, title, exam_type, created_at FROM assignments ORDER BY id",
    )
    .fetch_all(sqlite)
    .await
    .context("读源 assignments 失败")?;
    for r in &rows {
        let date: NaiveDate = parse_date(r.get("date"))?;
        let created: DateTime<Utc> = parse_ts(r.get("created_at"))?;
        sqlx::query(
            "INSERT INTO assignments (id, class_id, date, subject, title, exam_type, created_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7)
             ON CONFLICT (id) DO UPDATE SET
               class_id=EXCLUDED.class_id, date=EXCLUDED.date, subject=EXCLUDED.subject,
               title=EXCLUDED.title, exam_type=EXCLUDED.exam_type,
               created_at=EXCLUDED.created_at",
        )
        .bind(r.get::<i32, _>("id"))
        .bind(r.get::<i32, _>("class_id"))
        .bind(date)
        .bind(r.get::<String, _>("subject"))
        .bind(r.get::<String, _>("title"))
        .bind(r.get::<String, _>("exam_type"))
        .bind(created)
        .execute(&mut *tx)
        .await
        .context("写 PG assignments 失败")?;
    }
    let assignments = rows.len();

    // ── submissions（hub_synced: INTEGER → BOOLEAN；grade_level 等第独立列）──
    let rows = sqlx::query(
        "SELECT id, assignment_id, student_id, status, score, correction_status,
                wrong_questions, grade_level, hub_synced
         FROM submissions ORDER BY id",
    )
    .fetch_all(sqlite)
    .await
    .context("读源 submissions 失败")?;
    for r in &rows {
        sqlx::query(
            "INSERT INTO submissions (id, assignment_id, student_id, status, score,
                                      correction_status, wrong_questions, grade_level, hub_synced)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
             ON CONFLICT (id) DO UPDATE SET
               assignment_id=EXCLUDED.assignment_id, student_id=EXCLUDED.student_id,
               status=EXCLUDED.status, score=EXCLUDED.score,
               correction_status=EXCLUDED.correction_status,
               wrong_questions=EXCLUDED.wrong_questions,
               grade_level=EXCLUDED.grade_level, hub_synced=EXCLUDED.hub_synced",
        )
        .bind(r.get::<i32, _>("id"))
        .bind(r.get::<i32, _>("assignment_id"))
        .bind(r.get::<i32, _>("student_id"))
        .bind(r.get::<String, _>("status"))
        .bind(r.get::<Option<String>, _>("score"))
        .bind(r.get::<String, _>("correction_status"))
        .bind(r.get::<Option<String>, _>("wrong_questions"))
        .bind(r.get::<Option<String>, _>("grade_level"))
        .bind(r.get::<i32, _>("hub_synced") != 0)
        .execute(&mut *tx)
        .await
        .context("写 PG submissions 失败")?;
    }
    let submissions = rows.len();

    // 推进 sequence：显式 ID 插入不会更新 serial，后续 INSERT 会撞已占用 ID。
    resync_sequences(&mut tx).await?;

    tx.commit().await.context("提交 PG 事务失败")?;
    Ok(MigrationReport {
        users,
        classes,
        students,
        assignments,
        submissions,
    })
}

/// 把每张表的自增序列推进到当前 MAX(id)，避免显式 ID 迁移后新记录撞键。
async fn resync_sequences(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<()> {
    for table in ["users", "classes", "students", "assignments", "submissions"] {
        let sql = format!(
            "SELECT setval(pg_get_serial_sequence('{table}','id'),
                           GREATEST((SELECT COALESCE(MAX(id),0) FROM {table}), 1),
                           (SELECT COUNT(*) FROM {table}) > 0)"
        );
        sqlx::query(&sql)
            .execute(&mut **tx)
            .await
            .with_context(|| format!("推进 {table} 序列失败"))?;
    }
    Ok(())
}
