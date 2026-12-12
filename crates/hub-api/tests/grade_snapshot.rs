//! 服务端权威读路径的 HTTP 集成测试（C/S 迁移：hub-api 持业务库出成绩单）。
//!
//! 不监听端口，走 `tower::ServiceExt::oneshot`。覆盖：
//! - 正常：JWT sub → 业务库 teacher_id → 逐字段 GradeSnapshot；
//! - 未登录 401；业务库无对应账号 403（不自动开号）；
//! - 跨账号数据隔离（越权班 403，不回显归属细节）；
//! - 班级不存在 404；业务库未配置 503。

use std::str::FromStr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use serde_json::Value;
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;
use tower::ServiceExt;

use hub_core::auth::{claims_for, create_token, hash_password, jwt_secret};
use hub_core::event_bus::EventBus;
use hub_core::models::{Role, User};
use hub_core::store::{SharedStore, SqliteStore};
use homework_ports::grade::GradeSnapshot;

// ───────────────────────── 测试脚手架 ─────────────────────────

/// 每个测试进程固定一次 JWT secret 与日志目录（release 下 secret 必设，否则 main 拒绝启动）。
fn ensure_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("HUB_JWT_SECRET").is_err() {
            std::env::set_var("HUB_JWT_SECRET", "grade-snapshot-test-secret");
        }
        std::env::set_var("HUB_LOG_DIR", std::env::temp_dir());
    });
}

async fn central_pool() -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    hub_core::migrator().run(&pool).await.unwrap();
    pool
}

async fn business_pool() -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    // 路径相对 hub-api 的 Cargo.toml 目录。
    sqlx::migrate!("../homework-core/migrations")
        .run(&pool)
        .await
        .expect("business migrations");
    pool
}

struct TestApp {
    app: axum::Router,
    store: SharedStore,
}

async fn app_with(business: Option<SqlitePool>) -> TestApp {
    let store: SharedStore = Arc::new(SqliteStore::new(central_pool().await));
    let (bus, _rx) = EventBus::new();
    let business = business.map(hub_api::routes::BusinessDb::Sqlite);
    let app = hub_api::routes::router_with_business(store.clone(), bus, business).layer(
        axum::middleware::from_fn(
            |mut req: Request<Body>, next: axum::middleware::Next| async move {
                req.extensions_mut().insert(ConnectInfo::<std::net::SocketAddr>(
                    "127.0.0.1:9999".parse().unwrap(),
                ));
                next.run(req).await
            },
        ),
    );
    TestApp { app, store }
}

fn token(sub: &str) -> String {
    let claims = claims_for(sub, "Teacher", vec![], vec![]);
    create_token(&claims, &jwt_secret().expect("secret")).expect("token")
}

/// 中枢库插入用户，使 auth 中间件 `user_exists` 通过。sub 必须与此一致。
async fn insert_central_user(store: &SharedStore, sub: &str) {
    store
        .create_user(&User {
            id: sub.to_string(),
            name: sub.to_string(),
            password_hash: hash_password("pw").expect("hash"),
            role: Role::from_str("Teacher").expect("role"),
            subjects: vec![],
            class_ids: vec![],
        })
        .await
        .expect("create central user");
}

/// 业务库建账号 + 班 + 学生 + 作业 + 提交，返回 (teacher_id, class_id)。
/// JWT sub 与业务库 username 取同一个字符串（服务端身份映射规则）。
async fn seed_business(pool: &SqlitePool, sub: &str, class_name: &str) -> (i32, i32) {
    let teacher_id: i32 = sqlx::query_scalar(
        "INSERT INTO users (username, password_hash, display_name) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(sub)
    .bind("unused-on-server")
    .bind(sub)
    .fetch_one(pool)
    .await
    .unwrap();
    let class_id: i32 = sqlx::query_scalar(
        "INSERT INTO classes (teacher_id, name) VALUES (?, ?) RETURNING id",
    )
    .bind(teacher_id)
    .bind(class_name)
    .fetch_one(pool)
    .await
    .unwrap();
    let student_id: i32 = sqlx::query_scalar(
        "INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(class_id)
    .bind("0001")
    .bind("张三")
    .fetch_one(pool)
    .await
    .unwrap();
    let assignment_id: i32 = sqlx::query_scalar(
        "INSERT INTO assignments (class_id, date, title, subject, exam_type) VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(class_id)
    .bind("2026-10-01")
    .bind("第一次作业")
    .bind("语文")
    .bind("regular")
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (?, ?, ?, ?)",
    )
    .bind(assignment_id)
    .bind(student_id)
    .bind("已交")
    .bind("85")
    .execute(pool)
    .await
    .unwrap();
    (teacher_id, class_id)
}

async fn get(app: &axum::Router, path: &str, bearer: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(Method::GET)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    if let Some(t) = bearer {
        req.headers_mut().insert("authorization", format!("Bearer {t}").parse().unwrap());
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json)
}

// ───────────────────────── 用例 ─────────────────────────

#[tokio::test]
async fn authenticated_owner_gets_full_snapshot() {
    ensure_env();
    let biz = business_pool().await;
    let (_, class_id) = seed_business(&biz, "teacher_a", "成绩班").await;
    let test = app_with(Some(biz)).await;
    insert_central_user(&test.store, "teacher_a").await;

    let (status, body) = get(
        &test.app,
        &format!("/api/classes/{class_id}/grade-snapshot"),
        Some(&token("teacher_a")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let snap: GradeSnapshot = serde_json::from_value(body).expect("snapshot shape");
    assert_eq!(snap.class_name, "成绩班");
    assert_eq!(snap.students.len(), 1);
    assert_eq!(snap.students[0].student_number, "0001");
    assert_eq!(snap.assignments[0].title, "第一次作业");
    assert_eq!(snap.submissions[0].score.as_deref(), Some("85"));
}

#[tokio::test]
async fn missing_token_is_401() {
    ensure_env();
    let biz = business_pool().await;
    let (_, class_id) = seed_business(&biz, "teacher_b", "某班").await;
    let test = app_with(Some(biz)).await;
    let (status, _) = get(
        &test.app,
        &format!("/api/classes/{class_id}/grade-snapshot"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn other_teacher_is_403_without_leaking_class() {
    ensure_env();
    let biz = business_pool().await;
    let (_, class_id) = seed_business(&biz, "teacher_c", "私密班").await;
    let test = app_with(Some(biz)).await;
    // intruder 在中枢有账号，但在业务库没有 → 403（不自动开号）
    insert_central_user(&test.store, "intruder").await;

    let (status, body) = get(
        &test.app,
        &format!("/api/classes/{class_id}/grade-snapshot"),
        Some(&token("intruder")),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "FORBIDDEN");
    let text = body.to_string();
    assert!(!text.contains("私密班"), "不得回显班级名（§6）");
    assert!(!text.contains("teacher_c"), "不得回显归属者（§6）");
}

#[tokio::test]
async fn missing_class_is_404() {
    ensure_env();
    let biz = business_pool().await;
    seed_business(&biz, "teacher_d", "某班").await;
    let test = app_with(Some(biz)).await;
    insert_central_user(&test.store, "teacher_d").await;

    let (status, body) = get(
        &test.app,
        "/api/classes/9999/grade-snapshot",
        Some(&token("teacher_d")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "NOT_FOUND");
}

#[tokio::test]
async fn no_business_pool_is_503() {
    ensure_env();
    let test = app_with(None).await;
    insert_central_user(&test.store, "teacher_e").await;

    let (status, body) = get(
        &test.app,
        "/api/classes/1/grade-snapshot",
        Some(&token("teacher_e")),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["code"], "UNAVAILABLE");
}
