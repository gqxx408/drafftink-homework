//! PG 业务库的幂等 DDL 补丁。
//!
//! 项目早期 PG 库是从 SQLite schema 手工 `pg_dump -s` 复制过来的，
//! 没有 sqlx 版 PG migrations。为避免「加列后下次重建库又丢」，
//! 把新增列收敛到这里，hub-api 连 PG 后与测试都调用 `ensure_user_role()`。
//!
//! 用 `ADD COLUMN IF NOT EXISTS` 保证幂等；默认值 `Teacher` 让存量账号
//! 与 SQLite→PG 迁移工具（源表无 role 列）无需改动即可获得合法角色。

use sqlx::PgPool;

/// 确保 PG users 表有 role 列。幂等，可每次启动调用。
pub async fn ensure_user_role(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "ALTER TABLE users ADD COLUMN IF NOT EXISTS role VARCHAR(20) NOT NULL DEFAULT 'Teacher'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 预警 UPSERT 依赖 `warning_id` 唯一（SQLite 表本来就有唯一约束，
/// PG 从早期 schema 复制时漏了）。幂等创建，可每次启动调用。
pub async fn ensure_warning_id_unique(pool: &PgPool) -> anyhow::Result<()> {
    // 必须建**完整**唯一索引（不加 WHERE）：PG 的 `ON CONFLICT (warning_id)` 不会
    // 匹配 partial index，否则 upsert 会报「no unique constraint matching」。
    // warning_id 实际由判定层稳定生成、从不写 NULL（列可空只是历史 schema 遗留）。
    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS local_warnings_warning_id_key
         ON local_warnings (warning_id)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 等第列：与 SQLite 的 `submissions.grade_level` 对齐（优/良/及格/待及格，
/// 与 score 相互独立）。早期 PG schema 复制时漏了，这里幂等补上。
pub async fn ensure_submission_grade_level(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "ALTER TABLE submissions ADD COLUMN IF NOT EXISTS grade_level TEXT",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 考试类型列：桌面建作业时按 regular/homework/quiz/mock/midterm/final/competition
/// 落库，预警判定据此映射 WorkType（难度系数）。SQLite 有此列，PG 早期 schema 漏了；
/// 默认 regular 与 SQLite 的历史数据迁移口径一致。
pub async fn ensure_assignment_exam_type(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "ALTER TABLE assignments ADD COLUMN IF NOT EXISTS exam_type VARCHAR(20) NOT NULL DEFAULT 'regular'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 知识点树：每科目一棵，parent_id 自引用。与 SQLite 同构（阶段 C1）。
pub async fn ensure_knowledge_points(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS knowledge_points (
            id         SERIAL PRIMARY KEY,
            subject    TEXT NOT NULL,
            parent_id  INTEGER REFERENCES knowledge_points(id) ON DELETE CASCADE,
            name       TEXT NOT NULL,
            UNIQUE (subject, parent_id, name)
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 教师评语：唯一键 (student_id, semester) 不带 class_id（学生换班评语跟着走）。
pub async fn ensure_teacher_comments(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS teacher_comments (
            id         SERIAL PRIMARY KEY,
            student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
            class_id   INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
            semester   TEXT NOT NULL,
            kind       TEXT NOT NULL DEFAULT 'teacher',
            text       TEXT NOT NULL,
            author     TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
            UNIQUE (student_id, semester)
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_teacher_comments_class_semester
         ON teacher_comments (class_id, semester)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 错题库三表（阶段 C2）：错题记录、BKT 掌握度、SM-2 复习队列。与 SQLite 同构。
pub async fn ensure_mistake_tables(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS wrong_questions (
            id             SERIAL PRIMARY KEY,
            student_id     INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
            assignment_id  INTEGER NOT NULL REFERENCES assignments(id) ON DELETE CASCADE,
            kp_id          INTEGER NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
            question_hash  TEXT,
            error_cause    TEXT NOT NULL,
            score_lost     DOUBLE PRECISION NOT NULL DEFAULT 0,
            is_redo_passed INTEGER,
            created_at     TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_wrong_questions_student_kp
         ON wrong_questions (student_id, kp_id)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_wrong_questions_hash ON wrong_questions (question_hash)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS kp_mastery (
            student_id      INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
            kp_id           INTEGER NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
            p_mastery       DOUBLE PRECISION NOT NULL DEFAULT 0.2,
            attempts        INTEGER NOT NULL DEFAULT 0,
            last_error_at   TEXT,
            last_correct_at TEXT,
            PRIMARY KEY (student_id, kp_id)
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS review_schedule (
            id            SERIAL PRIMARY KEY,
            student_id    INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
            question_hash TEXT NOT NULL,
            kp_id         INTEGER NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
            ease          DOUBLE PRECISION NOT NULL DEFAULT 2.5,
            interval_days INTEGER NOT NULL DEFAULT 1,
            due_at        TEXT NOT NULL,
            streak        INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_review_schedule_due ON review_schedule (due_at)")
        .execute(pool)
        .await?;
    Ok(())
}

/// 角色时间窗与全局只追加审计表（与 SQLite 006/007 迁移同构）。
/// PG 侧同样用触发器在数据库层阻断 UPDATE/DELETE，应用侧无法绕过。
pub async fn ensure_audit_and_roles(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "ALTER TABLE users ADD COLUMN IF NOT EXISTS semester TEXT;
         ALTER TABLE users ADD COLUMN IF NOT EXISTS role_valid_from TEXT;
         ALTER TABLE users ADD COLUMN IF NOT EXISTS role_valid_until TEXT;
         CREATE TABLE IF NOT EXISTS audit_log (
             id          TEXT PRIMARY KEY,
             occurred_at TEXT NOT NULL,
             actor       TEXT NOT NULL,
             action      TEXT NOT NULL,
             target      TEXT NOT NULL,
             result      TEXT NOT NULL DEFAULT 'ok',
             detail      TEXT
         );
         CREATE INDEX IF NOT EXISTS idx_audit_occurred ON audit_log (occurred_at DESC);
         CREATE INDEX IF NOT EXISTS idx_audit_actor ON audit_log (actor, occurred_at DESC);
         CREATE INDEX IF NOT EXISTS idx_audit_target ON audit_log (target, occurred_at DESC);
         CREATE OR REPLACE FUNCTION forbid_audit_mutation() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             RAISE EXCEPTION 'audit_log is append-only';
         END; $$;
         DROP TRIGGER IF EXISTS audit_no_update ON audit_log;
         CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit_log
             FOR EACH ROW EXECUTE FUNCTION forbid_audit_mutation();
         DROP TRIGGER IF EXISTS audit_no_delete ON audit_log;
         CREATE TRIGGER audit_no_delete BEFORE DELETE ON audit_log
             FOR EACH ROW EXECUTE FUNCTION forbid_audit_mutation();
         CREATE TABLE IF NOT EXISTS role_assignments (
             id          TEXT PRIMARY KEY,
             subject_key TEXT NOT NULL,
             role        TEXT NOT NULL,
             semester    TEXT NOT NULL,
             valid_from  TEXT NOT NULL,
             valid_until TEXT,
             created_at  TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_role_assignments_subject
             ON role_assignments (subject_key, valid_from, valid_until);
         CREATE INDEX IF NOT EXISTS idx_role_assignments_semester
             ON role_assignments (semester);",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 应用全部 PG schema 补丁（启动与测试共用）。
pub async fn ensure_all(pool: &PgPool) -> anyhow::Result<()> {
    ensure_user_role(pool).await?;
    ensure_warning_id_unique(pool).await?;
    ensure_submission_grade_level(pool).await?;
    ensure_assignment_exam_type(pool).await?;
    ensure_knowledge_points(pool).await?;
    ensure_teacher_comments(pool).await?;
    ensure_mistake_tables(pool).await?;
    ensure_audit_and_roles(pool).await?;
    Ok(())
}
