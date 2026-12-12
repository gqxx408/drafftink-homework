//! PostgreSQL 业务库上的成绩单端点集成测试（服务端权威读路径的生产形态）。
//!
//! 认证源统一后（PG 模式），JWT sub 就是 PG users.username，
//! auth 中间件按 PG 查 principal —— 测试不再往中枢库造账号。
//! 需要 HUB_PG_TEST_DB / HUB_PG_PASS；未配则跳过，配了连不上则 panic。
//! 只读现有班级数据；越权账号用临时 PG 用户，跑完删除。

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::Row;
use tower::ServiceExt;

use hub_core::auth::{claims_for, create_token, hash_password, jwt_secret};
use hub_core::event_bus::EventBus;
use hub_core::store::{SharedStore, SqliteStore};
use homework_ports::grade::GradeSnapshot;

fn ensure_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("HUB_JWT_SECRET").is_err() {
            std::env::set_var("HUB_JWT_SECRET", "pg-grade-snapshot-test-secret");
        }
        std::env::set_var("HUB_LOG_DIR", std::env::temp_dir());
    });
}

/// 连测试 PG。口令含 `@`，用 PgConnectOptions 显式传，避免 URL 编码坑。
/// 配了库名就必须连上：连不上直接 panic，绝不静默跳过造成「假通过」。
async fn pg_pool() -> Option<sqlx::PgPool> {
    let Ok(db) = std::env::var("HUB_PG_TEST_DB") else {
        return None;
    };
    let opts = PgConnectOptions::new()
        .host(&std::env::var("HUB_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into()))
        .port(std::env::var("HUB_PG_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5432))
        .username(&std::env::var("HUB_PG_USER").unwrap_or_else(|_| "postgres".into()))
        .password(&std::env::var("HUB_PG_PASS").unwrap_or_default())
        .database(&db);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(opts)
        .await
        .expect("HUB_PG_TEST_DB 已配但 PG 连不上（不要再静默跳过）");
    // 认证源 SELECT role，测试库可能尚未补列——先跑幂等 DDL。
    hub_api::pg_schema::ensure_all(&pool).await.expect("PG schema 补丁");
    Some(pool)
}

/// 找一个有学生的班及其归属老师的 username（PG 现有数据）。
async fn pick_class_with_data(pool: &sqlx::PgPool) -> Option<(String, i32)> {
    let row = sqlx::query(
        "SELECT u.username AS username, c.id AS class_id
         FROM classes c
         JOIN users u ON u.id = c.teacher_id
         WHERE EXISTS (SELECT 1 FROM students s WHERE s.class_id = c.id)
         ORDER BY c.id
         LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()??;
    Some((row.get("username"), row.get("class_id")))
}

fn token(sub: &str) -> String {
    let claims = claims_for(sub, "Teacher", vec![], vec![]);
    create_token(&claims, &jwt_secret().expect("secret")).expect("token")
}

/// 组装 PG 模式的 app（auth 中间件按 PG 查 principal，不再需要中枢库账号）。
async fn app_with_pg(pool: sqlx::PgPool) -> axum::Router {
    let central: SharedStore = Arc::new(SqliteStore::connect("sqlite::memory:").await.expect("central db"));
    let (bus, _rx) = EventBus::new();
    hub_api::routes::router_with_business(central, bus, Some(hub_api::routes::BusinessDb::Pg(pool)))
}

async fn get(app: &axum::Router, path: &str, bearer: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header("authorization", format!("Bearer {bearer}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
    (status, json)
}

#[tokio::test]
async fn pg_endpoint_returns_snapshot_from_authoritative_db() {
    ensure_env();
    let Some(pool) = pg_pool().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    let Some((username, class_id)) = pick_class_with_data(&pool).await else {
        eprintln!("跳过：PG 里没有带学生的班级");
        return;
    };
    let app = app_with_pg(pool.clone()).await;

    let (status, body) = get(
        &app,
        &format!("/api/classes/{class_id}/grade-snapshot"),
        &token(&username),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "PG 端点返回 {}：{}",
        status,
        body
    );

    let snap: GradeSnapshot = serde_json::from_value(body).expect("snapshot shape");
    // 与直接 SQL 对账：班名、学生数一致（证明走的是同一份权威库）。
    let class_name: String = sqlx::query_scalar("SELECT name FROM classes WHERE id = $1")
        .bind(class_id)
        .fetch_one(&pool)
        .await
        .expect("class name");
    let student_count: i64 = sqlx::query_scalar("SELECT count(*) FROM students WHERE class_id = $1")
        .bind(class_id)
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(snap.class_name, class_name);
    assert_eq!(snap.students.len() as i64, student_count);
    assert!(snap.students.iter().any(|s| !s.student_number.is_empty()));
}

#[tokio::test]
async fn pg_endpoint_rejects_non_owner_with_403() {
    ensure_env();
    let Some(pool) = pg_pool().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    let Some((_, class_id)) = pick_class_with_data(&pool).await else {
        eprintln!("跳过：PG 里没有带学生的班级");
        return;
    };
    // PG 里造真实账号（能通过 auth），但不是该班 teacher → handler 归属校验 403。
    let outsider = format!("pg_other_teacher_{}", std::process::id());
    let hash = hash_password("pw").expect("hash");
    sqlx::query("INSERT INTO users (username, password_hash, display_name) VALUES ($1,$2,$3)")
        .bind(&outsider)
        .bind(&hash)
        .bind("越权测试")
        .execute(&pool)
        .await
        .expect("造越权账号");
    let app = app_with_pg(pool.clone()).await;

    let (status, body) = get(
        &app,
        &format!("/api/classes/{class_id}/grade-snapshot"),
        &token(&outsider),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "FORBIDDEN");
    assert!(!body.to_string().contains("三年二班"), "不得回显班级名（§6）");

    sqlx::query("DELETE FROM users WHERE username = $1")
        .bind(&outsider)
        .execute(&pool)
        .await
        .expect("清理越权账号");
}
