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

/// 应用全部 PG schema 补丁（启动与测试共用）。
pub async fn ensure_all(pool: &PgPool) -> anyhow::Result<()> {
    ensure_user_role(pool).await?;
    ensure_warning_id_unique(pool).await?;
    ensure_submission_grade_level(pool).await?;
    Ok(())
}
