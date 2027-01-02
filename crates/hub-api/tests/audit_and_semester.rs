//! 全局只追加审计与学期边界/角色时间窗的端到端验证。
//!
//! 覆盖：操作者/动作/对象/时间留痕、只追加触发器禁改删、校管溯源查询、
//! 角色时间窗管理、换届后过期角色降级、全部任期过期后拒绝访问。

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use chrono::{Days, Utc};
use hub_core::models::{AuditRecord, Role, RoleAssignment};
use hub_core::Store;
use serde_json::{json, Value};

use common::{bearer_token, body_json, call, post_json, seed_user, test_app};

fn shift(days: i64) -> String {
    if days >= 0 {
        (Utc::now().date_naive() + Days::new(days as u64))
            .format("%Y-%m-%d")
            .to_string()
    } else {
        shift_back((-days) as u64)
    }
}

fn shift_back(days: u64) -> String {
    (Utc::now().date_naive() - Days::new(days))
        .format("%Y-%m-%d")
        .to_string()
}

fn get(uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

fn with_token(req: Request<Body>, token: &str) -> Request<Body> {
    let (mut parts, body) = req.into_parts();
    parts
        .headers
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    Request::from_parts(parts, body)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    body_json(call(app, req).await).await
}

#[tokio::test]
async fn audit_log_is_append_only_and_queryable_by_admin() {
    let app = test_app().await;
    let admin = seed_user(&app.store, "Admin", vec![]).await;
    let teacher = seed_user(&app.store, "Teacher", vec![]).await;
    let admin_token = bearer_token(&admin);
    let teacher_token = bearer_token(&teacher);

    // 追加「看学情」与「导出错题本」留痕，验证操作者/动作/对象/时间四要素与筛选。
    app.store
        .record_audit(&AuditRecord {
            id: "audit-1".into(),
            occurred_at: Utc::now().to_rfc3339(),
            actor: teacher.user.id.clone(),
            action: "analytics.view_class".into(),
            target: "class:12".into(),
            result: "ok".into(),
            detail: Some("scope=grade_snapshot".into()),
        })
        .await
        .unwrap();
    app.store
        .record_audit(&AuditRecord {
            id: "audit-2".into(),
            occurred_at: Utc::now().to_rfc3339(),
            actor: teacher.user.id.clone(),
            action: "mistakes.export".into(),
            target: "student:34".into(),
            result: "ok".into(),
            detail: Some("format=csv".into()),
        })
        .await
        .unwrap();

    // 教师无权查全量审计；校管可按动作/对象溯源。
    let (status, _) = send(&app.app, get("/api/audit", &teacher_token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, rows) = send(
        &app.app,
        get(
            "/api/audit?action=analytics.view_class&target=class:12",
            &admin_token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let arr = rows.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["actor"], teacher.user.id);
    assert_eq!(arr[0]["action"], "analytics.view_class");
    assert_eq!(arr[0]["target"], "class:12");
    assert!(arr[0]["occurredAt"].is_string());

    // 存储层只追加：UPDATE / DELETE 必须被 SQLite 触发器阻断。
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("append-only.db");
    let opts = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(opts)
        .await
        .unwrap();
    hub_core::migrator().run(&pool).await.unwrap();
    let store = hub_core::store::SqliteStore::new(pool.clone());
    store
        .record_audit(&AuditRecord {
            id: "a1".into(),
            occurred_at: Utc::now().to_rfc3339(),
            actor: "teacher-1".into(),
            action: "analytics.view_class".into(),
            target: "class:1".into(),
            result: "ok".into(),
            detail: None,
        })
        .await
        .unwrap();
    assert!(sqlx::query("UPDATE audit_log SET action = 'tampered'")
        .execute(&pool)
        .await
        .is_err());
    assert!(sqlx::query("DELETE FROM audit_log")
        .execute(&pool)
        .await
        .is_err());
}

#[tokio::test]
async fn role_time_windows_expire_previous_semester_and_deny_retired_teachers() {
    let app = test_app().await;
    let admin = seed_user(&app.store, "Admin", vec![]).await;
    let teacher = seed_user(&app.store, "Teacher", vec![]).await;
    let retired = seed_user(&app.store, "Teacher", vec![]).await;
    let admin_token = bearer_token(&admin);
    let teacher_token = bearer_token(&teacher);
    let retired_token = bearer_token(&retired);

    // 校管通过 API 写入两学期时间窗：上届已过期，本届有效。
    let active = post_json(
        "/api/role-assignments",
        json!({
            "subjectKey": teacher.user.id,
            "role": "Teacher",
            "semester": "2026-2027-2",
            "validFrom": shift_back(10),
            "validUntil": null
        }),
    );
    let (status, created) = send(&app.app, with_token(active, &admin_token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["role"], "Teacher");

    let expired = post_json(
        "/api/role-assignments",
        json!({
            "subjectKey": teacher.user.id,
            "role": "HeadTeacher",
            "semester": "2026-2027-1",
            "validFrom": shift_back(400),
            "validUntil": shift_back(30)
        }),
    );
    let (status, _) = send(&app.app, with_token(expired, &admin_token)).await;
    assert_eq!(status, StatusCode::OK);

    // 换届后生效角色为 Teacher（而非过期的 HeadTeacher）：
    // 仍可访问登录用户端点，但不能访问 HeadTeacher 专属的 /api/warnings。
    let (status, _) = send(&app.app, get("/api/warnings", &teacher_token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, assignments) = send(&app.app, get("/api/role-assignments", &admin_token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(assignments.as_array().unwrap().len(), 2);

    // 角色窗口写入与删除都留审计。
    let (status, logs) = send(
        &app.app,
        get("/api/audit?action=role.assignment_change", &admin_token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(logs.as_array().unwrap().len(), 2);

    // 全部任期已过期的退休教师：任何受保护端点一律 403。
    let retired_assignment = RoleAssignment {
        id: "role-retired".into(),
        subject_key: retired.user.id.clone(),
        role: Role::Teacher,
        semester: "2025-2026-2".into(),
        valid_from: shift_back(400),
        valid_until: Some(shift_back(30)),
        created_at: Utc::now().to_rfc3339(),
    };
    app.store
        .upsert_role_assignment(&retired_assignment)
        .await
        .unwrap();
    let (status, _) = send(&app.app, get("/api/audit", &retired_token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 非法时间窗（validUntil 早于 validFrom）被拒绝，不污染数据库。
    let bad = post_json(
        "/api/role-assignments",
        json!({
            "subjectKey": teacher.user.id,
            "role": "Teacher",
            "semester": "2027-2028-1",
            "validFrom": shift(10),
            "validUntil": shift_back(10)
        }),
    );
    let (status, _) = send(&app.app, with_token(bad, &admin_token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 撤销一条时间窗（留审计）。
    let id = created["id"].as_str().unwrap();
    let (status, _) = send(
        &app.app,
        Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/role-assignments/{id}"))
            .header("authorization", format!("Bearer {admin_token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, logs) = send(
        &app.app,
        get("/api/audit?action=role.assignment_change", &admin_token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(logs.as_array().unwrap().len(), 3);
}
