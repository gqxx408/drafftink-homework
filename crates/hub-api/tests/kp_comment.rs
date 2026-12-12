//! 阶段 C1 端到端：知识点树（DFS 序 + 父子约束）与教师评语（唯一键 + 清空语义）。
//!
//! 与阶段 B 的 class_crud.rs 共用测试脚手架风格；真连 PG，未配 HUB_PG_TEST_DB 则跳过。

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
        std::env::set_var("HUB_JWT_SECRET", "kp-comment-test-secret");
        std::env::set_var("HUB_LOG_DIR", std::env::temp_dir());
    });
}

async fn pg() -> Option<sqlx::PgPool> {
    let Ok(db) = std::env::var("HUB_PG_TEST_DB") else { return None };
    let opts = PgConnectOptions::new()
        .host(&std::env::var("HUB_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into()))
        .port(std::env::var("HUB_PG_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5432))
        .username(&std::env::var("HUB_PG_USER").unwrap_or_else(|_| "postgres".into()))
        .password(&std::env::var("HUB_PG_PASS").unwrap_or_default())
        .database(&db);
    let pool = PgPoolOptions::new().max_connections(5).connect_with(opts).await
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
    let mut b = Request::builder().method(method).uri(uri)
        .header("authorization", format!("Bearer {}", token(sub)));
    if body.is_some() { b = b.header("content-type", "application/json"); }
    let req = b.body(Body::from(body.map(|v| v.to_string()).unwrap_or_default())).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn knowledge_point_tree_and_comments_on_server() {
    ensure_env();
    let Some(pool) = pg().await else { eprintln!("跳过：未配 HUB_PG_TEST_DB"); return };
    let sub = format!("kp_{}", std::process::id());
    let other = format!("kp_other_{}", std::process::id());
    for s in [&sub, &other] {
        sqlx::query("DELETE FROM users WHERE username=$1").bind(s).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO users (username,password_hash,display_name) VALUES ($1,$2,$3)")
            .bind(s).bind(hash_password("pw").unwrap()).bind("C1 测试").execute(&pool).await.unwrap();
    }
    // 清掉上次残留的同科目知识点（CASCADE 子节点）
    sqlx::query("DELETE FROM knowledge_points WHERE subject=$1")
        .bind(format!("测试科目{}", std::process::id()))
        .execute(&pool).await.unwrap();
    let subject = format!("测试科目{}", std::process::id());
    let app = app(pool.clone()).await;

    // 建根 + 子，DFS 应按 根(depth0) → 子(depth1) 顺序
    let (s, root) = call(&app, Method::POST, "/api/knowledge-points", &sub,
        Some(json!({"subject":subject,"parentId":null,"name":"一元二次方程"}))).await;
    assert_eq!(s, StatusCode::OK, "建根：{root}");
    let root_id = root.as_i64().unwrap() as i32;
    let (s, child) = call(&app, Method::POST, "/api/knowledge-points", &sub,
        Some(json!({"subject":subject,"parentId":root_id,"name":"判别式"}))).await;
    assert_eq!(s, StatusCode::OK, "建子：{child}");
    let child_id = child.as_i64().unwrap() as i32;

    // 根节点重名（parent_id=NULL，UNIQUE 不生效）必须被显式查重挡住 → 409
    let (s, _) = call(&app, Method::POST, "/api/knowledge-points", &sub,
        Some(json!({"subject":subject,"parentId":null,"name":"一元二次方程"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "根节点重名应被显式查重拒绝");

    let (s, kps) = call(&app, Method::GET, &format!("/api/knowledge-points/{}", subject), &sub, None).await;
    assert_eq!(s, StatusCode::OK);
    let kps = kps.as_array().unwrap();
    assert_eq!(kps.len(), 2);
    assert_eq!(kps[0]["depth"], 0);
    assert_eq!(kps[1]["depth"], 1, "DFS 子节点 depth 应为 1");

    // 有子节点时删除被拒
    let (s, _) = call(&app, Method::DELETE, &format!("/api/knowledge-points/{root_id}"), &sub, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    // 删子（无引用、无子节点）成功
    let (s, _) = call(&app, Method::DELETE, &format!("/api/knowledge-points/{child_id}"), &sub, None).await;
    assert_eq!(s, StatusCode::OK);

    // ── 教师评语 ──
    let class_id: i32 = sqlx::query_scalar(
        "INSERT INTO classes (teacher_id,name,semester) VALUES ($1,$2,$3) RETURNING id",
    ).bind(sqlx::query_scalar::<_,i32>("SELECT id FROM users WHERE username=$1").bind(&sub).fetch_one(&pool).await.unwrap())
     .bind("C1班").bind("2026-上").fetch_one(&pool).await.unwrap();
    let sid: i32 = sqlx::query_scalar(
        "INSERT INTO students (class_id,student_number,name) VALUES ($1,$2,$3) RETURNING id",
    ).bind(class_id).bind("C001").bind("张三").fetch_one(&pool).await.unwrap();

    let uri = format!("/api/classes/{class_id}/comments/{sid}");
    // 越权读：非归属老师应 403
    let (s, _) = call(&app, Method::GET, &uri, &other, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // 写入 → 读回（学期从班级推导）
    let (s, _) = call(&app, Method::POST, &uri, &sub, Some(json!({"studentId":sid,"text":"表现优秀"}))).await;
    assert_eq!(s, StatusCode::OK, "写评语应成功");
    let (s, c) = call(&app, Method::GET, &uri, &sub, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(c["text"], "表现优秀");
    assert_eq!(c["semester"], "2026-上");
    let id1: i32 = sqlx::query_scalar("SELECT id FROM teacher_comments WHERE student_id=$1").bind(sid).fetch_one(&pool).await.unwrap();

    // 覆盖写（唯一键）：不新增行
    let (s, _) = call(&app, Method::POST, &uri, &sub, Some(json!({"studentId":sid,"text":"进步明显"}))).await;
    assert_eq!(s, StatusCode::OK);
    let id2: i32 = sqlx::query_scalar("SELECT id FROM teacher_comments WHERE student_id=$1").bind(sid).fetch_one(&pool).await.unwrap();
    assert_eq!(id1, id2, "同一学生学期评语只有一行");

    // 清空（text 空白）→ 读回 null
    let (s, _) = call(&app, Method::POST, &uri, &sub, Some(json!({"studentId":sid,"text":"  "}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, c) = call(&app, Method::GET, &uri, &sub, None).await;
    assert!(c.is_null(), "清空后应返回 null");

    // 清理
    sqlx::query("DELETE FROM users WHERE username=$1").bind(&sub).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM users WHERE username=$1").bind(&other).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM knowledge_points WHERE subject=$1").bind(&subject).execute(&pool).await.unwrap();
}
