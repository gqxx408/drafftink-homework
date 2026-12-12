//! C/S 写路径的 HTTP 集成测试（真 PG）：保存成绩 + 导入名单。
//!
//! 与 pg_grade_snapshot 共用测试库约定（HUB_PG_TEST_DB / HUB_PG_PASS），
//! 用高 ID 段种子数据避免与其它测试冲突。配了库名就必须连上，连不上直接 panic。

use std::str::FromStr;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use hub_core::auth::{claims_for, create_token, hash_password, jwt_secret};
use hub_core::event_bus::EventBus;
use hub_core::models::{Role, User};
use hub_core::store::{SharedStore, SqliteStore};
use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tower::ServiceExt;

fn ensure_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("HUB_JWT_SECRET").is_err() {
            std::env::set_var("HUB_JWT_SECRET", "write-paths-test-secret");
        }
        std::env::set_var("HUB_LOG_DIR", std::env::temp_dir());
    });
}

/// 未配 HUB_PG_TEST_DB → None（跳过，CI 无需 PG）；配了但连不上 → panic（杜绝假通过）。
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

fn token(sub: &str) -> String {
    create_token(
        &claims_for(sub, "Teacher", vec![], vec![]),
        &jwt_secret().expect("secret"),
    )
    .expect("token")
}

async fn app(pool: sqlx::PgPool, subs: &[&str]) -> axum::Router {
    let store: SharedStore = Arc::new(SqliteStore::connect("sqlite::memory:").await.unwrap());
    for sub in subs {
        store
            .create_user(&User {
                id: sub.to_string(),
                name: sub.to_string(),
                password_hash: hash_password("pw").unwrap(),
                role: Role::from_str("Teacher").unwrap(),
                subjects: vec![],
                class_ids: vec![],
            })
            .await
            .unwrap();
    }
    let (bus, _rx) = EventBus::new();
    hub_api::routes::router_with_business(store, bus, Some(hub_api::routes::BusinessDb::Pg(pool)))
}

/// 造独立数据（sub 带进程内唯一后缀，可重复跑测试不撞 users.username）。
/// 返回 (class_id, student_id, assignment_id)。
async fn seed(pool: &sqlx::PgPool, sub: &str) -> (String, i32, i32, i32) {
    let sub = format!("{sub}_{}", std::process::id());
    let uid: i32 = sqlx::query_scalar(
        "INSERT INTO users (username, password_hash, display_name) VALUES ($1,'h','T') RETURNING id",
    )
    .bind(&sub)
    .fetch_one(pool)
    .await
    .unwrap();
    let class_id: i32 = sqlx::query_scalar(
        "INSERT INTO classes (teacher_id, name) VALUES ($1,'写入测试班') RETURNING id",
    )
    .bind(uid)
    .fetch_one(pool)
    .await
    .unwrap();
    let sid: i32 = sqlx::query_scalar(
        "INSERT INTO students (class_id, student_number, name) VALUES ($1,'W001','写入生') RETURNING id",
    )
    .bind(class_id)
    .fetch_one(pool)
    .await
    .unwrap();
    let aid: i32 = sqlx::query_scalar(
        "INSERT INTO assignments (class_id, date, title) VALUES ($1,'2026-11-01','写入作业') RETURNING id",
    )
    .bind(class_id)
    .fetch_one(pool)
    .await
    .unwrap();
    (sub, class_id, sid, aid)
}

#[tokio::test]
async fn save_submissions_merges_and_is_idempotent() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    let (sub, class_id, sid, aid) = seed(&pool, "write_teacher").await;
    let app = app(pool.clone(), &[&sub]).await;

    // 同一格送多条 delta（score + status + grade 等第），应归并成一行。
    let body = json!([
        {"studentId": sid, "assignmentId": aid, "field": "score", "value": "88"},
        {"studentId": sid, "assignmentId": aid, "field": "status", "value": "已交"},
        {"studentId": sid, "assignmentId": aid, "field": "grade", "value": "优"}
    ]);
    for _ in 0..2 {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/classes/{class_id}/submissions"))
            .header("authorization", format!("Bearer {}", token(&sub)))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
    let (status, score, grade): (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT status, score, grade_level FROM submissions WHERE assignment_id=$1 AND student_id=$2",
    )
    .bind(aid)
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (status.as_str(), score.as_deref(), grade.as_deref()),
        ("已交", Some("88"), Some("优")),
        "等第须与分数独立落库"
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM submissions WHERE assignment_id=$1 AND student_id=$2",
    )
    .bind(aid)
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1, "同格多次保存不应产生重复行");

    // 等第清空（value=null）应落 NULL，与本地 worker 的 None 语义一致。
    let clear = json!([{
        "studentId": sid, "assignmentId": aid, "field": "grade", "value": null
    }]);
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/classes/{class_id}/submissions"))
        .header("authorization", format!("Bearer {}", token(&sub)))
        .header("content-type", "application/json")
        .body(Body::from(clear.to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
    let grade: Option<String> = sqlx::query_scalar(
        "SELECT grade_level FROM submissions WHERE assignment_id=$1 AND student_id=$2",
    )
    .bind(aid)
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(grade, None, "grade=null 应清空等第");
}

#[tokio::test]
async fn save_submissions_rejects_other_teacher() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    let (_owner, class_id, sid, aid) = seed(&pool, "write_owner").await;
    // PG 模式下 JWT 必须对应 PG 用户：造一个真实 PG 账号但不是该班 teacher → 403。
    let intruder = format!("write_intruder_{}", std::process::id());
    let hash = hash_password("pw").unwrap();
    sqlx::query("INSERT INTO users (username, password_hash, display_name) VALUES ($1,$2,$3)")
        .bind(&intruder)
        .bind(&hash)
        .bind("越权测试")
        .execute(&pool)
        .await
        .unwrap();
    let app = app(pool.clone(), &[]).await;

    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/classes/{class_id}/submissions"))
        .header("authorization", format!("Bearer {}", token(&intruder)))
        .header("content-type", "application/json")
        .body(Body::from(
            json!([{"studentId":sid,"assignmentId":aid,"field":"score","value":"100"}]).to_string(),
        ))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    // 越权写入不应落库
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM submissions WHERE assignment_id=$1 AND student_id=$2",
    )
    .bind(aid)
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);

    sqlx::query("DELETE FROM users WHERE username = $1")
        .bind(&intruder)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn import_students_uses_shared_xlsx_parser_and_is_idempotent() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    let (sub, class_id, _, _) = seed(&pool, "import_teacher").await;
    let app = app(pool.clone(), &[&sub]).await;

    // 用 rust_xlsxwriter 造名单 xlsx（与桌面端同一份解析口径）。
    let bytes = {
        let mut wb = rust_xlsxwriter::Workbook::new();
        let ws = wb.add_worksheet();
        ws.write_string(0, 0, "学号").unwrap();
        ws.write_string(0, 1, "姓名").unwrap();
        ws.write_string(1, 0, "W002").unwrap();
        ws.write_string(1, 1, "新同学").unwrap();
        wb.save_to_buffer().unwrap()
    };
    for _ in 0..2 {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/classes/{class_id}/students/import"))
            .header("authorization", format!("Bearer {}", token(&sub)))
            .header("content-type", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
            .body(Body::from(bytes.clone()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM students WHERE class_id=$1 AND student_number='W002'")
            .bind(class_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1, "重导同一学号不应新增行");
    let name: String = sqlx::query_scalar(
        "SELECT name FROM students WHERE class_id=$1 AND student_number='W002'",
    )
    .bind(class_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(name, "新同学");
}
