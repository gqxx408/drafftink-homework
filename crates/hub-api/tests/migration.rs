//! SQLite → PG 迁移的端到端测试。
//!
//! 用代码造一个带完整业务数据的 SQLite 源库（不依赖任何现成 hw.db），
//! 迁到专用于测试的 PG 库，再逐表对账。需要环境变量：
//! - `HUB_PG_TEST_DB`：测试用 PG 库名（如 drafftink_migrate_test）
//! - `HUB_PG_PASS`：PG 口令（含 `@` 时避免 URL 编码问题）
//! - 可选 `HUB_PG_HOST` / `HUB_PG_PORT` / `HUB_PG_USER`（默认 127.0.0.1:5432/postgres）
//! - 未设置库名则跳过，CI 无需 PG 容器也能跑全套测试。
//!
//! 迁移用 `--truncate` 语意（先清空测试库业务表），绝不碰生产库。

use anyhow::Result;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;

use hub_api::migration::migrate_sqlite_to_pg;

/// 用 homework-core 的迁移造一个空的 SQLite 源库。
async fn source_pool() -> Result<SqlitePool> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await?;
    // 直接建最小 schema（与 homework-core 迁移同构，避免跨 crate 迁移路径依赖）。
    for stmt in [
        "CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, username TEXT UNIQUE NOT NULL, password_hash TEXT NOT NULL, display_name TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)",
        "CREATE TABLE classes (id INTEGER PRIMARY KEY AUTOINCREMENT, teacher_id INTEGER NOT NULL, name TEXT NOT NULL, semester TEXT, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)",
        "CREATE TABLE students (id INTEGER PRIMARY KEY AUTOINCREMENT, class_id INTEGER NOT NULL, student_number TEXT NOT NULL, name TEXT NOT NULL, UNIQUE(class_id,student_number))",
        "CREATE TABLE assignments (id INTEGER PRIMARY KEY AUTOINCREMENT, class_id INTEGER NOT NULL, date TEXT NOT NULL, subject TEXT NOT NULL DEFAULT '', title TEXT NOT NULL, exam_type TEXT NOT NULL DEFAULT 'regular', created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)",
        "CREATE TABLE submissions (id INTEGER PRIMARY KEY AUTOINCREMENT, assignment_id INTEGER NOT NULL, student_id INTEGER NOT NULL, status TEXT NOT NULL DEFAULT '未交', score TEXT, correction_status TEXT NOT NULL DEFAULT '无需订正', wrong_questions TEXT, grade_level TEXT, hub_synced INTEGER NOT NULL DEFAULT 0, UNIQUE(assignment_id,student_id))",
    ] {
        sqlx::query(stmt).execute(&pool).await?;
    }
    Ok(pool)
}

/// 造一组有代表性的数据：2 老师 / 2 班 / 3 生 / 2 作业 / 4 提交，含 NULL 分数与 `已交` 无分格。
async fn seed_source(pool: &SqlitePool) -> Result<()> {
    for (id, username, display) in [(1, "teacher_a", "老师A"), (2, "teacher_b", "老师B")] {
        sqlx::query("INSERT INTO users (id,username,password_hash,display_name) VALUES (?,?,?,?)")
            .bind(id)
            .bind(username)
            .bind("bcrypt$hash")
            .bind(display)
            .execute(pool)
            .await?;
    }
    for (id, teacher, name) in [(10, 1, "高三(1)班"), (20, 2, "高三(2)班")] {
        sqlx::query("INSERT INTO classes (id,teacher_id,name) VALUES (?,?,?)")
            .bind(id)
            .bind(teacher)
            .bind(name)
            .execute(pool)
            .await?;
    }
    for (id, class, num, name) in [
        (100, 10, "0001", "张三"),
        (101, 10, "0002", "李四"),
        (200, 20, "0001", "王五"),
    ] {
        sqlx::query("INSERT INTO students (id,class_id,student_number,name) VALUES (?,?,?,?)")
            .bind(id)
            .bind(class)
            .bind(num)
            .bind(name)
            .execute(pool)
            .await?;
    }
    for (id, class, date, subject, title) in [
        (1000, 10, "2026-10-01", "语文", "第一次作业"),
        (1001, 10, "2026-10-08", "数学", "月考"),
    ] {
        sqlx::query("INSERT INTO assignments (id,class_id,date,subject,title) VALUES (?,?,?,?,?)")
            .bind(id)
            .bind(class)
            .bind(date)
            .bind(subject)
            .bind(title)
            .execute(pool)
            .await?;
    }
    for (id, asg, stu, status, score, grade, synced) in [
        (10000, 1000, 100, "已交", Some("85"), Some("良"), 1),
        (10001, 1000, 101, "未交", None, None, 0),
        (10002, 1001, 100, "已交", Some("92"), Some("优"), 0),
        (10003, 1001, 101, "请假", None, None, 0),
    ] {
        sqlx::query(
            "INSERT INTO submissions (id,assignment_id,student_id,status,score,grade_level,hub_synced) VALUES (?,?,?,?,?,?,?)",
        )
        .bind(id)
        .bind(asg)
        .bind(stu)
        .bind(status)
        .bind(score)
        .bind(grade)
        .bind(synced)
        .execute(pool)
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn migrate_source_to_pg_and_reconcile() -> Result<()> {
    let Ok(db_name) = std::env::var("HUB_PG_TEST_DB") else {
        eprintln!("跳过：HUB_PG_TEST_DB 未设");
        return Ok(());
    };
    let source = source_pool().await?;
    seed_source(&source).await?;

    // 用 PgConnectOptions 显式传密码：sqlx 的 URL 解析对 `%40` 等编码处理不可靠，
    // 而口令含 `@` 时不能裸拼进 URL。口令只从环境变量来，不进代码/日志。
    let opts = PgConnectOptions::new()
        .host(&std::env::var("HUB_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into()))
        .port(std::env::var("HUB_PG_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5432))
        .username(&std::env::var("HUB_PG_USER").unwrap_or_else(|_| "postgres".into()))
        .password(&std::env::var("HUB_PG_PASS").unwrap_or_default())
        .database(&db_name);
    let target = PgPoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await?;

    let report = migrate_sqlite_to_pg(&source, &target, true).await?;
    assert_eq!((report.users, report.classes, report.students), (2, 2, 3));
    assert_eq!((report.assignments, report.submissions), (2, 4));

    // 逐表对账：主键、业务字段、类型转换（DATE / BOOLEAN）全部保留。
    let name: String = sqlx::query_scalar("SELECT name FROM classes WHERE id = 10")
        .fetch_one(&target)
        .await?;
    assert_eq!(name, "高三(1)班");
    let date: chrono::NaiveDate = sqlx::query_scalar("SELECT date FROM assignments WHERE id = 1000")
        .fetch_one(&target)
        .await?;
    assert_eq!(date.to_string(), "2026-10-01");
    let (status, score, grade, synced): (String, Option<String>, Option<String>, bool) =
        sqlx::query_as(
            "SELECT status, score, grade_level, hub_synced FROM submissions WHERE id = 10000",
        )
        .fetch_one(&target)
        .await?;
    assert_eq!(
        (status.as_str(), score.as_deref(), grade.as_deref(), synced),
        ("已交", Some("85"), Some("良"), true),
        "等第须随成绩一起迁入 PG"
    );
    let missing: Option<String> =
        sqlx::query_scalar("SELECT score FROM submissions WHERE id = 10001")
            .fetch_one(&target)
            .await?;
    assert_eq!(missing, None, "未交无分格应保持 NULL");

    // 幂等：再跑一次（不清空），行数不翻倍。
    let report2 = migrate_sqlite_to_pg(&source, &target, false).await?;
    assert_eq!(report2, report);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM submissions")
        .fetch_one(&target)
        .await?;
    assert_eq!(count, 4);

    // sequence 已推进到已迁最大 id（新 INSERT 将从 max+1 开始，不撞已占用主键）。
    let seq: i64 = sqlx::query_scalar(
        "SELECT last_value FROM pg_sequences WHERE schemaname='public' AND sequencename='submissions_id_seq'",
    )
    .fetch_one(&target)
    .await?;
    assert!(seq >= 10003, "submissions 序列={seq} 应已推进到 >= 10003");
    Ok(())
}
