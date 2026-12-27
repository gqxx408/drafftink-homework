//! P3 homework 侧契约闭环：本地题库（带 P2 examgen 引用）出包 → 接收回传结果幂等落库。

mod common;

use axum::{http::StatusCode, Router};
use drafftink_contracts::{
    ExchangeResultPackage, HomeworkPackage, ItemScore, QuestionStat, StudentResult, SCHEMA_VERSION,
};
use itembank_core::{
    db::{open_db, upsert_imported_item},
    models::{ItemDraft, QType},
};
use serde_json::{json, Value};
use std::str::FromStr;

use common::{authed_post_json, body_json, call, seed_student, seed_user, test_app};

async fn post<T: serde::Serialize>(app: &Router, token: &str, uri: &str, body: &T) -> (StatusCode, Value) {
    body_json(
        call(
            app,
            authed_post_json(token, uri, serde_json::to_value(body).unwrap()),
        )
        .await,
    )
    .await
}

#[tokio::test]
async fn homework_builds_contract_package_and_ingests_results_idempotently() {
    let dir = tempfile::tempdir().expect("tempdir itembank");
    let db_path = dir.path().join("ib.sqlite3");
    std::mem::forget(dir);
    // 预先用 open_db 建库（含 examgen 引用列），再导入两道带引用的题。
    let init_pool = open_db(&db_path.to_string_lossy()).await.unwrap();
    std::env::set_var("HUB_ITEMBANK_DB_PATH", &db_path);
    std::env::set_var("EXAMGEN_BASE_URL", "http://127.0.0.1:1");

    let q1 = ItemDraft {
        label: "T1".into(),
        subject: "Math".into(),
        qtype: QType::Single,
        stem: "函数最小值？".into(),
        options: vec!["-1".into(), "0".into()],
        answer: "A".into(),
        solution: "".into(),
        diff_manual: Some(2),
        knowledge: vec![],
        time_sec: 120,
        score: 4.0,
    };
    let q2 = ItemDraft {
        label: "T2".into(),
        subject: "Math".into(),
        qtype: QType::Blank,
        stem: "x^2=1 的根".into(),
        options: vec![],
        answer: "±1".into(),
        solution: "".into(),
        diff_manual: Some(3),
        knowledge: vec![],
        time_sec: 180,
        score: 6.0,
    };
    let id1 = upsert_imported_item(&init_pool, &q1, "examgen-item-1", "commit-1")
        .await
        .unwrap();
    let id2 = upsert_imported_item(&init_pool, &q2, "examgen-item-2", "commit-1")
        .await
        .unwrap();

    let app = test_app().await;
    let teacher = seed_user(&app.store, "Teacher", vec![]).await;
    let token = common::bearer_token(&teacher);
    let s1 = seed_student(&app.store, "class-A", 9).await;
    let s2 = seed_student(&app.store, "class-A", 9).await;

    let req = json!({
        "packageId": "pkg-hw-1",
        "title": "函数作业",
        "schoolId": "sch-1",
        "classId": "class-A",
        "subjectId": "Math",
        "itemIds": [id1, id2]
    });
    let (status, pkg_val) = post(&app.app, &token, "/api/exchange/packages", &req).await;
    assert_eq!(status, StatusCode::OK);
    let pkg: HomeworkPackage = serde_json::from_value(pkg_val).unwrap();
    assert!(pkg.validate().is_ok());
    assert_eq!(pkg.questions[0].item_id.as_deref(), Some("examgen-item-1"));
    assert_eq!(pkg.questions[1].item_id.as_deref(), Some("examgen-item-2"));
    assert_eq!(pkg.students.len(), 2);

    let result = ExchangeResultPackage {
        schema_version: SCHEMA_VERSION,
        package_id: "pkg-hw-1".into(),
        exam_id: "101".into(),
        school_id: "sch-1".into(),
        class_id: "class-A".into(),
        subject_id: "Math".into(),
        students: vec![
            StudentResult {
                student_no: s1.clone(),
                total_score: 9.0,
                items: vec![
                    ItemScore { question_no: 1, item_id: pkg.questions[0].item_id.clone(), score: 4.0, full_score: 4.0 },
                    ItemScore { question_no: 2, item_id: pkg.questions[1].item_id.clone(), score: 5.0, full_score: 6.0 },
                ],
            },
            StudentResult {
                student_no: s2.clone(),
                total_score: 4.0,
                items: vec![
                    ItemScore { question_no: 1, item_id: pkg.questions[0].item_id.clone(), score: 0.0, full_score: 4.0 },
                    ItemScore { question_no: 2, item_id: pkg.questions[1].item_id.clone(), score: 4.0, full_score: 6.0 },
                ],
            },
        ],
        question_stats: vec![QuestionStat {
            question_no: 1,
            item_id: pkg.questions[0].item_id.clone(),
            answered_count: 2,
            full_count: 1,
            avg_score: 2.0,
            correct_rate: 0.5,
            discrimination: 0.5,
        }],
    };
    assert!(result.validate().is_ok());

    let (status, r1) = post(&app.app, &token, "/api/exchange/results", &result).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r1["status"], "ok");
    // 同一包重传：幂等，不重复计分。
    let (status, r2) = post(&app.app, &token, "/api/exchange/results", &result).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r2["status"], "duplicate");

    let subject = hub_core::models::Subject::from_str("Math").unwrap();
    for sid in [&s1, &s2] {
        let profile = app.store.get_profile(sid).await.unwrap().unwrap();
        assert_eq!(profile.scores.get(&subject).unwrap().records.len(), 1);
    }
}
