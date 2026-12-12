//! PG 认证源的端到端测试：登录 sub=PG username、吊销检查查 PG。
//!
//! 未配 HUB_PG_TEST_DB → 跳过；配了但连不上 → panic（不假通过）。
//! 测试在 PG 建临时账号，跑完删除，不污染现有数据。

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tower::ServiceExt;

use hub_core::auth::{hash_password, jwt_secret};
use hub_core::event_bus::EventBus;
use hub_core::store::{SharedStore, SqliteStore};
use std::sync::Arc;

fn ensure_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("HUB_JWT_SECRET", "pg-auth-test-secret");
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
    Some(
        PgPoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await
            .expect("HUB_PG_TEST_DB 已配但 PG 连不上"),
    )
}

async fn app(pool: sqlx::PgPool) -> axum::Router {
    let store: SharedStore = Arc::new(SqliteStore::connect("sqlite::memory:").await.unwrap());
    let (bus, _rx) = EventBus::new();
    hub_api::routes::router_with_business(store, bus, Some(hub_api::routes::BusinessDb::Pg(pool)))
        .layer(axum::middleware::from_fn(
            |mut req: axum::extract::Request, next: axum::middleware::Next| async move {
                // oneshot 不走网络，login 需要 ConnectInfo 取 IP 做限流——显式注入。
                req.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>(
                    "127.0.0.1:9999".parse().unwrap(),
                ));
                next.run(req).await
            },
        ))
}

async fn post_login(app: &axum::Router, username: &str, password: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "username": username, "password": password }).to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let parsed = serde_json::from_slice(&body).unwrap_or_else(|e| {
        eprintln!("登录响应非 JSON（{}）：{}", e, String::from_utf8_lossy(&body));
        Value::Null
    });
    (status, parsed)
}

#[tokio::test]
async fn pg_login_uses_pg_username_and_sub() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    // 测试库可能还没有 role 列，先跑与生产同一份幂等 DDL。
    hub_api::pg_schema::ensure_all(&pool).await.expect("PG schema 补丁");
    let username = format!("auth_test_{}", std::process::id());
    let hash = hash_password("secret-pw").unwrap();
    sqlx::query("INSERT INTO users (username, password_hash, display_name) VALUES ($1,$2,$3)")
        .bind(&username)
        .bind(&hash)
        .bind("认证测试")
        .execute(&pool)
        .await
        .unwrap();
    let app = app(pool.clone()).await;

    // 正确口令 → 200 且 JWT sub == PG username
    let (status, body) = post_login(&app, &username, "secret-pw").await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let token = body["token"].as_str().expect("token");
    let claims = hub_core::auth::verify_and_extract_claims(token, &jwt_secret().unwrap())
        .expect("token 可校验");
    assert_eq!(claims.sub, username, "JWT sub 必须是 PG username");

    // 阶段 D 契约：login 必须回传 userId（PG users.id），
    // 桌面端用它当 UserDto.id，从而不需要本地教师影子账号。
    let user_id = body["userId"].as_i64().expect("登录响应必须带 userId");
    let pg_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(&username)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(user_id, pg_id as i64, "userId 必须等于 PG users.id");

    // 错误口令 → 401
    let (status, _) = post_login(&app, &username, "wrong").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 用该 JWT 访问业务端点：auth 中间件查 PG username（不是中枢库）→ 放行到 handler。
    // 该账号无班级，grade-snapshot 应 404（班级不存在）而非 401（被中间件拒）。
    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/classes/999999/grade-snapshot")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::NOT_FOUND,
        "JWT 应通过 PG 中间件的吊销检查，到达 handler 报 404"
    );

    // 删除 PG 用户 → 同一 JWT 失效（吊销语义）
    sqlx::query("DELETE FROM users WHERE username = $1")
        .bind(&username)
        .execute(&pool)
        .await
        .unwrap();
    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/classes/999999/grade-snapshot")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "PG 用户删除后 JWT 应被吊销");
}

#[tokio::test]
async fn pg_role_drives_admin_guard() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    hub_api::pg_schema::ensure_all(&pool).await.expect("PG schema 补丁");
    let app = app(pool.clone()).await;
    let hash = hash_password("pw").unwrap();
    let admin = format!("pg_admin_{}", std::process::id());
    let teacher = format!("pg_teacher_{}", std::process::id());

    for (name, role) in [(&admin, "Admin"), (&teacher, "Teacher")] {
        sqlx::query("INSERT INTO users (username, password_hash, display_name, role) VALUES ($1,$2,$3,$4)")
            .bind(name)
            .bind(&hash)
            .bind("角色测试")
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
    }

    // 登录 → JWT claim 带 PG role；GET /api/rules 受 require_admin 保护。
    async fn get_rules(app: &axum::Router, token: &str) -> StatusCode {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/rules")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(req).await.unwrap().status()
    }

    let (_, body) = post_login(&app, &admin, "pw").await;
    let admin_token = body["token"].as_str().expect("admin token").to_string();
    let claims = hub_core::auth::verify_and_extract_claims(&admin_token, &jwt_secret().unwrap())
        .expect("admin claims");
    assert_eq!(claims.role, "Admin", "JWT role 必须来自 PG users.role");
    assert_eq!(get_rules(&app, &admin_token).await, StatusCode::OK, "Admin 应能访问规则端点");

    let (_, body) = post_login(&app, &teacher, "pw").await;
    let teacher_token = body["token"].as_str().expect("teacher token").to_string();
    assert_eq!(get_rules(&app, &teacher_token).await, StatusCode::FORBIDDEN, "Teacher 应被 require_admin 拒");

    for name in [&admin, &teacher] {
        sqlx::query("DELETE FROM users WHERE username = $1")
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn pg_register_creates_account_and_returns_usable_token() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    hub_api::pg_schema::ensure_all(&pool).await.expect("PG schema 补丁");
    let username = format!("reg_test_{}", std::process::id());
    // 上次失败留的同名账号先清理
    sqlx::query("DELETE FROM users WHERE username = $1")
        .bind(&username)
        .execute(&pool)
        .await
        .unwrap();
    let app = app(pool.clone()).await;

    async fn post(app: &axum::Router, path: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    let body = json!({
        "username": username,
        "password": "secret-pw",
        "displayName": "注册测试",
    });
    let (status, body) = post(&app, "/api/auth/register", body).await;
    assert_eq!(status, StatusCode::OK, "注册应成功：{body}");
    let token = body["token"].as_str().expect("注册即返回 token");
    let claims = hub_core::auth::verify_and_extract_claims(token, &jwt_secret().unwrap())
        .expect("token 可校验");
    assert_eq!(claims.sub, username);
    assert_eq!(claims.role, "Teacher", "开放注册不得授予特权角色");

    // 阶段 D 契约：register 必须回传 userId（PG users.id）。
    // 桌面端靠它当 UserDto.id——没有它就只能退回写本地教师影子账号。
    let user_id = body["userId"].as_i64().expect("注册响应必须带 userId");
    let pg_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(&username)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(user_id, pg_id as i64, "userId 必须等于 PG users.id");

    // PG 里确实建了账号，且后续可登录
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE username = $1")
        .bind(&username)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(role, "Teacher");
    let (status, _) = post_login(&app, &username, "secret-pw").await;
    assert_eq!(status, StatusCode::OK);

    // 重复注册 → 409
    let (status, _) = post(
        &app,
        "/api/auth/register",
        json!({"username": username, "password": "secret-pw"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // 口令过短 → 400（且不建号）
    let short = format!("reg_short_{}", std::process::id());
    let (status, _) = post(
        &app,
        "/api/auth/register",
        json!({"username": short, "password": "123"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    sqlx::query("DELETE FROM users WHERE username = $1")
        .bind(&username)
        .execute(&pool)
        .await
        .unwrap();
}
