//! 阶段 B 端到端：班级/学生/作业/提交/预警确认的服务端权威库链路（真 PG）。
//!
//! 验证「全新 hw.db、只有影子账号」的 CP 模式核心流程完全由 PG 承载：
//! 建班 → 建作业 → 列班/列作业/列提交 → 保存成绩 → 预警确认 → 删班。
//! 同时验证跨老师越权被拒（归属从 JWT 推导，不信请求体）。

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use hub_core::auth::{claims_for, create_token, hash_password, jwt_secret};
use hub_core::event_bus::EventBus;
use hub_core::store::{SharedStore, SqliteStore};
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::sync::Arc;
use tower::ServiceExt;

fn ensure_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("HUB_JWT_SECRET", "class-crud-test-secret");
        std::env::set_var("HUB_LOG_DIR", std::env::temp_dir());
    });
}

async fn pg() -> Option<sqlx::PgPool> {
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
        .max_connections(5)
        .connect_with(opts)
        .await
        .expect("HUB_PG_TEST_DB 已配但 PG 连不上");
    hub_api::pg_schema::ensure_all(&pool).await.expect("PG schema 补丁");
    Some(pool)
}

async fn app(pool: sqlx::PgPool) -> axum::Router {
    let store: SharedStore = Arc::new(SqliteStore::connect("sqlite::memory:").await.unwrap());
    let (bus, _rx) = EventBus::new();
    hub_api::routes::router_with_business(store, bus, Some(hub_api::routes::BusinessDb::Pg(pool)))
}

fn token(sub: &str) -> String {
    create_token(&claims_for(sub, "Teacher", vec![], vec![]), &jwt_secret().unwrap()).unwrap()
}

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    sub: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut b = Request::builder().method(method).uri(uri).header(
        "authorization",
        format!("Bearer {}", token(sub)),
    );
    if body.is_some() {
        b = b.header("content-type", "application/json");
    }
    let req = b
        .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn class_crud_full_flow_on_server() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    let sub = format!("crud_{}", std::process::id());
    let other_sub = format!("crud_other_{}", std::process::id());
    for s in [&sub, &other_sub] {
        sqlx::query("DELETE FROM users WHERE username = $1")
            .bind(s)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (username, password_hash, display_name) VALUES ($1,$2,$3)",
        )
        .bind(s)
        .bind(hash_password("pw").unwrap())
        .bind("CRUD 测试")
        .execute(&pool)
        .await
        .unwrap();
    }
    let app = app(pool.clone()).await;

    // 建班 → 列班
    let (status, body) = call(&app, Method::POST, "/api/classes", &sub, Some(json!({"name":"初一(3)班"}))).await;
    assert_eq!(status, StatusCode::OK, "建班：{body}");
    let class_id = body["id"].as_i64().unwrap() as i32;
    let (status, body) = call(&app, Method::GET, "/api/classes", &sub, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.as_array().unwrap().iter().any(|c| c["id"] == class_id));

    // 越权：另一位老师列该班学生/删该班都应被拒
    let (status, _) = call(
        &app, Method::GET, &format!("/api/classes/{class_id}/students"), &other_sub, None,
    ).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "非归属老师不得列学生");
    let (status, _) = call(
        &app, Method::DELETE, &format!("/api/classes/{class_id}"), &other_sub, None,
    ).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "非归属老师不得删班");

    // 建作业（带 exam_type）→ 列作业，验证类型不丢（阶段 B-1 补列）
    let (status, body) = call(
        &app, Method::POST, &format!("/api/classes/{class_id}/assignments"), &sub,
        Some(json!({"date":"2026-12-01","content":"期中测验","examType":"midterm","subject":"数学"})),
    ).await;
    assert_eq!(status, StatusCode::OK, "建作业：{body}");
    let aid = body["id"].as_i64().unwrap() as i32;
    assert_eq!(body["examType"], "midterm", "exam_type 必须落库并回显");
    let (status, body) = call(
        &app, Method::GET, &format!("/api/classes/{class_id}/assignments"), &sub, None,
    ).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body[0]["examType"] == "midterm", "列作业应保留考试类型");

    // 建学生 → 保存成绩（含等第）→ 列提交
    let sid: i32 = sqlx::query_scalar(
        "INSERT INTO students (class_id, student_number, name) VALUES ($1,$2,$3) RETURNING id",
    )
    .bind(class_id)
    .bind("C001")
    .bind("张三")
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &app, Method::POST, &format!("/api/classes/{class_id}/submissions"), &sub,
        Some(json!([
            {"studentId":sid,"assignmentId":aid,"field":"score","value":"85"},
            {"studentId":sid,"assignmentId":aid,"field":"grade","value":"良"}
        ])),
    ).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(
        &app, Method::GET, &format!("/api/classes/{class_id}/submissions"), &sub, None,
    ).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["score"], "85");
    assert_eq!(body[0]["gradeLevel"], "良", "等第须经读端点回显");

    // 预警确认：造一条 Open 预警 → POST /api/warning-ack → 翻 Acknowledged
    sqlx::query(
        "INSERT INTO local_warnings (student_id, warning_id, reason, severity, status)
         VALUES ($1,$2,'测试预警','Medium','Open')",
    )
    .bind(sid)
    .bind(format!("test-warn-{class_id}"))
    .execute(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &app, Method::POST, "/api/warning-ack", &sub,
        Some(json!({"warningId": format!("test-warn-{class_id}")})),
    ).await;
    assert_eq!(status, StatusCode::OK);
    let st: String = sqlx::query_scalar("SELECT status FROM local_warnings WHERE warning_id = $1")
        .bind(format!("test-warn-{class_id}"))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(st, "Acknowledged");

    // 越权确认：另一老师确认这条预警应被拒
    sqlx::query(
        "UPDATE local_warnings SET status='Open' WHERE warning_id = $1",
    )
    .bind(format!("test-warn-{class_id}"))
    .execute(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &app, Method::POST, "/api/warning-ack", &other_sub,
        Some(json!({"warningId": format!("test-warn-{class_id}")})),
    ).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "非归属老师不得确认预警");

    // 删班（CASCADE 清空学生/作业/提交/预警）
    let (status, _) = call(
        &app, Method::DELETE, &format!("/api/classes/{class_id}"), &sub, None,
    ).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM students WHERE class_id = $1")
        .bind(class_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0, "删班应 CASCADE 清空学生");

    for s in [&sub, &other_sub] {
        sqlx::query("DELETE FROM users WHERE username = $1")
            .bind(s)
            .execute(&pool)
            .await
            .unwrap();
    }
}
