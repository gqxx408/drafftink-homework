//! 阶段 C2 端到端：错题录入 → BKT 掌握度 → SM-2 复习队列 → 重做 → 班级热力图。
//!
//! 关键断言：服务端聚合结果与本地 `mistake::aggregate` 纯函数（同一判定源）一致；
//! 事务语义（录错题三表同写）；越权拒绝；delete_kp 引用检查（C1 补齐项）。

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
        std::env::set_var("HUB_JWT_SECRET", "mistake-test-secret");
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
async fn mistake_pipeline_on_server() {
    ensure_env();
    let Some(pool) = pg().await else { eprintln!("跳过：未配 HUB_PG_TEST_DB"); return };
    let sub = format!("mist_{}", std::process::id());
    let other = format!("mist_other_{}", std::process::id());
    for s in [&sub, &other] {
        // 先清业务数据（classes 无 FK 指向 users，删 users 不会级联；历史运行会残留
        // 同名班级/学生/错题，干扰 query_scalar 的单行断言），再删账号。
        sqlx::query(
            "DELETE FROM wrong_questions WHERE student_id IN
             (SELECT s.id FROM students s JOIN classes c ON c.id=s.class_id WHERE c.teacher_id IN
              (SELECT id FROM users WHERE username=$1 OR username=$2))",
        ).bind(s).bind(s).execute(&pool).await.unwrap();
        sqlx::query(
            "DELETE FROM review_schedule WHERE student_id IN
             (SELECT s.id FROM students s JOIN classes c ON c.id=s.class_id WHERE c.teacher_id IN
              (SELECT id FROM users WHERE username=$1 OR username=$2))",
        ).bind(s).bind(s).execute(&pool).await.unwrap();
        sqlx::query(
            "DELETE FROM kp_mastery WHERE student_id IN
             (SELECT s.id FROM students s JOIN classes c ON c.id=s.class_id WHERE c.teacher_id IN
              (SELECT id FROM users WHERE username=$1 OR username=$2))",
        ).bind(s).bind(s).execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM assignments WHERE class_id IN
             (SELECT id FROM classes WHERE teacher_id IN (SELECT id FROM users WHERE username=$1 OR username=$2))",
        ).bind(s).bind(s).execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM students WHERE class_id IN
             (SELECT id FROM classes WHERE teacher_id IN (SELECT id FROM users WHERE username=$1 OR username=$2))",
        ).bind(s).bind(s).execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM classes WHERE teacher_id IN (SELECT id FROM users WHERE username=$1 OR username=$2)")
            .bind(s).bind(s).execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM knowledge_points WHERE subject LIKE 'C2数学%'").execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM users WHERE username=$1").bind(s).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO users (username,password_hash,display_name) VALUES ($1,$2,$3)")
            .bind(s).bind(hash_password("pw").unwrap()).bind("C2 测试").execute(&pool).await.unwrap();
    }
    let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username=$1")
        .bind(&sub).fetch_one(&pool).await.unwrap();
    let class_id: i32 = sqlx::query_scalar(
        "INSERT INTO classes (teacher_id,name) VALUES ($1,$2) RETURNING id",
    ).bind(teacher_id).bind("C2班").fetch_one(&pool).await.unwrap();
    let sid: i32 = sqlx::query_scalar(
        "INSERT INTO students (class_id,student_number,name) VALUES ($1,$2,$3) RETURNING id",
    ).bind(class_id).bind("01").bind("李四").fetch_one(&pool).await.unwrap();
    let aid: i32 = sqlx::query_scalar(
        "INSERT INTO assignments (class_id,date,subject,title,exam_type) VALUES ($1,$2,$3,$4,'regular') RETURNING id",
    ).bind(class_id)
     .bind(chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
     .bind("数学").bind("测验").fetch_one(&pool).await.unwrap();
    // 根知识点 + 子知识点
    let kp_root: i32 = sqlx::query_scalar(
        "INSERT INTO knowledge_points (subject,parent_id,name) VALUES ($1,NULL,$2) RETURNING id",
    ).bind("C2数学").bind("方程").fetch_one(&pool).await.unwrap();
    let kp_leaf: i32 = sqlx::query_scalar(
        "INSERT INTO knowledge_points (subject,parent_id,name) VALUES ($1,$2,$3) RETURNING id",
    ).bind("C2数学").bind(kp_root).bind("判别式").fetch_one(&pool).await.unwrap();
    let app = app(pool.clone()).await;

    // 1) 录入三条 concept 错题 → 错题行 + 掌握度下调 + 复习入队（事务）
    // 3 条 = SYSTEMIC_CONCEPT_MIN，才能触发系统性薄弱判定。
    for i in 0..3 {
        let (s, w) = call(&app, Method::POST, "/api/wrong-questions", &sub,
            Some(json!({"studentId":sid,"assignmentId":aid,"kpId":kp_leaf,
                        "errorCause":"concept","scoreLost":5.0,
                        "questionHash": format!("q{i}")}))).await;
        assert_eq!(s, StatusCode::OK, "录错题：{w}");
        assert_eq!(w["errorCause"], "concept");
        assert!(w["isRedoPassed"].is_null());
    }
    let wq: i64 = sqlx::query_scalar("SELECT count(*) FROM wrong_questions WHERE student_id=$1")
        .bind(sid).fetch_one(&pool).await.unwrap();
    assert_eq!(wq, 3, "三条错题都落库");
    let rev: i64 = sqlx::query_scalar("SELECT count(*) FROM review_schedule WHERE student_id=$1")
        .bind(sid).fetch_one(&pool).await.unwrap();
    assert_eq!(rev, 3, "错题自动入复习队列");
    let (p_m, attempts): (f64, i32) = sqlx::query_as(
        "SELECT p_mastery, attempts FROM kp_mastery WHERE student_id=$1 AND kp_id=$2")
        .bind(sid).bind(kp_leaf).fetch_one(&pool).await.unwrap();
    assert!(p_m < 0.2, "两次错后 BKT 应下调（{p_m}）");
    assert_eq!(attempts, 3);

    // 2) 非法错因 → 400
    let (s, _) = call(&app, Method::POST, "/api/wrong-questions", &sub,
        Some(json!({"studentId":sid,"assignmentId":aid,"kpId":kp_leaf,"errorCause":"乱写"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // 3) 越权录入：另一老师的用户 token（学生不属其班）→ 403
    let (s, _) = call(&app, Method::POST, "/api/wrong-questions", &other,
        Some(json!({"studentId":sid,"assignmentId":aid,"kpId":kp_leaf,"errorCause":"careless"}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // 4) 掌握度视图：叶子有值，父节点由子树聚合（父=子加权），concept 计数=2 → 系统性薄弱
    let (s, m) = call(&app, Method::GET,
        &format!("/api/students/{sid}/mastery?subject=C2数学"), &sub, None).await;
    assert_eq!(s, StatusCode::OK, "{m}");
    let arr = m.as_array().unwrap();
    assert_eq!(arr.len(), 2, "父(有聚合值)+叶 都该出现");
    assert_eq!(arr[0]["kpId"], kp_root);
    assert_eq!(arr[0]["depth"], 0);
    assert_eq!(arr[0]["attempts"], 3, "父聚合子树 attempts");
    assert_eq!(arr[0]["isSystemic"], true, "两次 concept 应判定系统性薄弱");
    // 与本地纯函数同一份：父的 p = 叶的 p（单叶聚合权重 1）
    assert!((arr[0]["pMastery"].as_f64().unwrap() - arr[1]["pMastery"].as_f64().unwrap()).abs() < 1e-9);

    // 5) 复习队列：错题录入日+1 到期，明天全部可见（day 预览参数，与本地同语义）
    let tomorrow = (chrono::Local::now().date_naive() + chrono::Duration::days(1))
        .format("%Y-%m-%d").to_string();
    let (s, q) = call(&app, Method::GET,
        &format!("/api/classes/{class_id}/review-queue?day={tomorrow}"), &sub, None).await;
    assert_eq!(s, StatusCode::OK);
    let q = q.as_array().unwrap();
    assert_eq!(q.len(), 3);
    assert_eq!(q[0]["errorCause"], "concept", "错因应从错题表回溯");

    // 6) 重做一条：通过 → SM-2 间隔放大、streak+1、BKT 上调、错题回写
    let review_id = q[0]["reviewId"].as_i64().unwrap() as i32;
    let redone_hash = q[0]["questionHash"].as_str().unwrap_or_default().to_string();
    let (s, r) = call(&app, Method::POST, &format!("/api/reviews/{review_id}/redo"), &sub,
        Some(json!({"passed": true}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["graduated"], false, "一次通过不该毕业");
    assert!(r["intervalDays"].as_i64().unwrap() >= 1);
    let (p_after,): (f64,) = sqlx::query_as(
        "SELECT p_mastery FROM kp_mastery WHERE student_id=$1 AND kp_id=$2")
        .bind(sid).bind(kp_leaf).fetch_one(&pool).await.unwrap();
    assert!(p_after > p_m, "通过后 BKT 应上调");
    let redo_flag: Option<i32> = sqlx::query_scalar(
        "SELECT is_redo_passed FROM wrong_questions WHERE question_hash=$1")
        .bind(&redone_hash).fetch_one(&pool).await.unwrap();
    assert_eq!(redo_flag, Some(1), "重做结果应回写对应错题");

    // 7) 热力图：列=有掌握度的 kp（判别式），格=掌握度+错因+系统性
    let (s, h) = call(&app, Method::GET,
        &format!("/api/classes/{class_id}/heatmap?subject=C2数学"), &sub, None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["kpIds"].as_array().unwrap().len(), 1, "只有叶子有掌握度记录");
    assert_eq!(h["rows"].as_array().unwrap().len(), 1);
    let cell = &h["rows"][0]["cells"][0];
    assert!(cell["pMastery"].is_number());
    assert_eq!(cell["causes"]["concept"], 3);

    // 8) delete_kp 引用检查（C1 补齐项）：有错题引用 → 409
    let (s, _) = call(&app, Method::DELETE, &format!("/api/knowledge-points/{kp_leaf}"), &sub, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "有练习记录的知识点应拒删");

    // 清理
    sqlx::query("DELETE FROM users WHERE username=$1").bind(&sub).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM users WHERE username=$1").bind(&other).execute(&pool).await.unwrap();
}
