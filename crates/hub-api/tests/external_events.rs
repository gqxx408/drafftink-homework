//! P1 跨产品事件闭环：admin 的 grade.published 经网关投递到中枢，
//! 按契约 event_id 幂等去重并复用成绩/预警引擎。

mod common;

use axum::{http::StatusCode, Router};
use chrono::Utc;
use drafftink_contracts::{Actor, ActorRole, EventEnvelope, EventPayload, Scope, SCHEMA_VERSION};
use hub_core::models::Subject;
use serde_json::{json, Value};

use common::{authed_post_json, body_json, call, seed_student, seed_user, test_app};

fn delivery(event_id: &str, student_id: &str, score: f32) -> Value {
    json!({
        "envelope": {
            "eventId": event_id,
            "schemaVersion": SCHEMA_VERSION,
            "occurredAt": Utc::now().to_rfc3339(),
            "actor": {
                "id": "admin-1",
                "role": "school_admin",
                "scope": { "schoolId": "sch-1", "classIds": [], "subjectIds": [] }
            },
            "payload": {
                "kind": "grade_published",
                "school_id": "sch-1",
                "class_id": "class-A",
                "subject_id": "Math",
                "record_id": "grade-1",
                "review_id": "review-1"
            }
        },
        "gradeDetail": {
            "studentId": student_id,
            "score": score,
            "maxScore": 100.0,
            "assignmentId": "grade-1",
            "subjectId": "Math"
        }
    })
}

async fn post_delivery(app: &Router, token: &str, body: Value) -> (StatusCode, Value) {
    body_json(
        call(
            app,
            authed_post_json(token, "/api/integration/events", body),
        )
        .await,
    )
    .await
}

#[tokio::test]
async fn external_grade_published_is_idempotent_by_event_id() {
    let app = test_app().await;
    let admin = seed_user(&app.store, "Admin", vec![]).await;
    let token = common::bearer_token(&admin);
    let student = seed_student(&app.store, "class-A", 9).await;

    let body = delivery("evt-grade-1", &student, 88.0);
    let (status, resp) = post_delivery(&app.app, &token, body.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["status"], "ok");

    // 同 event_id 重放：不得重复计分。
    let (status, resp) = post_delivery(&app.app, &token, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["status"], "duplicate");

    let profile = app.store.get_profile(&student).await.unwrap().unwrap();
    assert_eq!(profile.scores.get(&Subject::Math).unwrap().records.len(), 1);
    assert_eq!(profile.scores[&Subject::Math].records[0].score, 88.0);

    // 不同 event_id 视为新事件，正常追加。
    let (status, resp) =
        post_delivery(&app.app, &token, delivery("evt-grade-2", &student, 95.0)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["status"], "ok");
    let profile = app.store.get_profile(&student).await.unwrap().unwrap();
    assert_eq!(profile.scores.get(&Subject::Math).unwrap().records.len(), 2);
}

#[tokio::test]
async fn external_event_requires_admin_and_valid_envelope() {
    let app = test_app().await;
    let teacher = seed_user(&app.store, "Teacher", vec![]).await;
    let teacher_token = common::bearer_token(&teacher);
    let student = seed_student(&app.store, "class-A", 9).await;

    let (status, _) = post_delivery(
        &app.app,
        &teacher_token,
        delivery("evt-no-perm", &student, 80.0),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let admin = seed_user(&app.store, "Admin", vec![]).await;
    let token = common::bearer_token(&admin);
    let mut bad = delivery("evt-bad-scope", &student, 80.0);
    bad["envelope"]["actor"]["scope"]["schoolId"] = json!("other-school");
    let (status, _) = post_delivery(&app.app, &token, bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 校验失败的事件未被认领，同 event_id 的合法版本仍可消费。
    let (status, _) =
        post_delivery(&app.app, &token, delivery("evt-bad-scope", &student, 80.0)).await;
    assert_eq!(status, StatusCode::OK);
}

// 编译期契约对齐断言：确保测试用的 envelope 满足契约校验。
#[test]
fn envelope_shape_matches_contract() {
    let envelope = EventEnvelope {
        event_id: "evt-shape".into(),
        schema_version: SCHEMA_VERSION,
        occurred_at: Utc::now(),
        actor: Actor::new("admin-1", ActorRole::SchoolAdmin, Scope::new("sch-1")),
        payload: EventPayload::GradePublished {
            school_id: "sch-1".into(),
            class_id: "class-A".into(),
            subject_id: "Math".into(),
            record_id: "grade-1".into(),
            review_id: "review-1".into(),
        },
        causes: vec![],
    };
    assert!(envelope.validate().is_ok());
}
