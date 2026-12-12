//! C/S 服务端预警重算的端到端测试（真 PG）。
//!
//! 验证链路：写成绩（HTTP）→ 服务端用同一份判定源重算 → PG local_warnings 落 Open；
//! 成绩恢复后旧的 Open 预警翻 Acknowledged（圆点变绿但留痕）。
//! 未配 HUB_PG_TEST_DB → 跳过；配了连不上 → panic（不假通过）。

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use hub_core::auth::{claims_for, create_token, hash_password, jwt_secret};
use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tower::ServiceExt;

fn ensure_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("HUB_JWT_SECRET", "warning-recompute-test-secret");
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

fn token(sub: &str) -> String {
    create_token(
        &claims_for(sub, "Teacher", vec![], vec![]),
        &jwt_secret().unwrap(),
    )
    .unwrap()
}

async fn app(pool: sqlx::PgPool) -> axum::Router {
    let central: hub_core::store::SharedStore = std::sync::Arc::new(
        hub_core::store::SqliteStore::connect("sqlite::memory:").await.unwrap(),
    );
    let (bus, _rx) = hub_core::event_bus::EventBus::new();
    hub_api::routes::router_with_business(central, bus, Some(hub_api::routes::BusinessDb::Pg(pool)))
}

/// 造独立数据：teacher / class / 1 student / 2 作业（近 3 天内，有学科标记）。
/// 返回 (sub, class_id, student_id, assignment_ids)。
async fn seed(pool: &sqlx::PgPool) -> (String, i32, i32, [i32; 2]) {
    let sub = format!("warn_teacher_{}", std::process::id());
    let hash = hash_password("pw").unwrap();
    let uid: i32 = sqlx::query_scalar(
        "INSERT INTO users (username, password_hash, display_name) VALUES ($1,$2,$3) RETURNING id",
    )
    .bind(&sub)
    .bind(&hash)
    .bind("预警测试")
    .fetch_one(pool)
    .await
    .unwrap();
    let class_id: i32 = sqlx::query_scalar(
        "INSERT INTO classes (teacher_id, name) VALUES ($1,'初一(1)班') RETURNING id",
    )
    .bind(uid)
    .fetch_one(pool)
    .await
    .unwrap();
    let sid: i32 = sqlx::query_scalar(
        "INSERT INTO students (class_id, student_number, name) VALUES ($1,'W001','预警生') RETURNING id",
    )
    .bind(class_id)
    .fetch_one(pool)
    .await
    .unwrap();
    let day = |offset: i64| {
        chrono::Utc::now()
            .checked_sub_signed(chrono::Duration::days(offset))
            .unwrap()
            .date_naive()
    };
    let mut aids = [0; 2];
    for (i, aid) in aids.iter_mut().enumerate() {
        *aid = sqlx::query_scalar(
            "INSERT INTO assignments (class_id, date, subject, title) VALUES ($1,$2,'语文',$3) RETURNING id",
        )
        .bind(class_id)
        .bind(day(3 - i as i64))
        .bind(format!("作业{}", i + 1))
        .fetch_one(pool)
        .await
        .unwrap();
    }
    (sub, class_id, sid, aids)
}

async fn save_deltas(app: &axum::Router, sub: &str, class_id: i32, aids: &[i32], sid: i32, status: &str) {
    let body = aids
        .iter()
        .map(|aid| {
            json!({
                "studentId": sid,
                "assignmentId": aid,
                "field": "status",
                "value": status,
            })
        })
        .collect::<Vec<_>>();
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/classes/{class_id}/submissions"))
        .header("authorization", format!("Bearer {}", token(sub)))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_string(&body).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn save_grades_recomputes_warnings_on_server() {
    ensure_env();
    let Some(pool) = pg().await else {
        eprintln!("跳过：未配 HUB_PG_TEST_DB");
        return;
    };
    // 上次失败可能留下同名账号（username 唯一键），先清理保证可重复跑。
    sqlx::query("DELETE FROM users WHERE username LIKE 'warn_teacher_%'")
        .execute(&pool)
        .await
        .unwrap();
    let (sub, class_id, sid, aids) = seed(&pool).await;
    let app = app(pool.clone()).await;

    // 两笔未交 → 达到缺交阈值(2) → 应产出 Open 预警
    save_deltas(&app, &sub, class_id, &aids, sid, "未交").await;
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM local_warnings WHERE student_id=$1 AND status='Open' AND warning_id LIKE '%-missing'",
    )
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(open >= 1, "两笔未交应触发缺交预警，实际 Open={open}");

    // 改成已交 → 旧 Open 预警应被确认（Acknowledged）
    save_deltas(&app, &sub, class_id, &aids, sid, "已交").await;
    let still_open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM local_warnings WHERE student_id=$1 AND status='Open' AND warning_id LIKE '%-missing'",
    )
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_open, 0, "成绩恢复后缺交预警应转为 Acknowledged");
    let acknowledged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM local_warnings WHERE student_id=$1 AND status='Acknowledged' AND warning_id LIKE '%-missing'",
    )
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(acknowledged >= 1, "旧预警应留痕为 Acknowledged");

    // 服务端读端点：C/S 桌面预警页拿到的就是这批 PG 预警（camelCase）
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/classes/{class_id}/warnings"))
        .header("authorization", format!("Bearer {}", token(&sub)))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let warnings: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
    assert!(warnings.iter().any(|w| w["studentId"] == sid && w["status"] == "Acknowledged"));

    // 清理（本测试造的数据）
    sqlx::query("DELETE FROM users WHERE username=$1")
        .bind(&sub)
        .execute(&pool)
        .await
        .unwrap();
}
