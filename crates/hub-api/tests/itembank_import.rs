//! P2 主链第一段：examgen → homework 按引用拉题入库。
//!
//! 用本地 mock 模拟 examgen 的 `/api/papers/by-ref`（能力卡券鉴权），
//! 验证题目内容按指定 commit 落到 homework 本地题库、`examgen_item_id/commit`
//! 引用字段正确、重复导入幂等、卡券被拒时不落库。

mod common;

use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::collections::HashMap;

use common::{authed_post_json, body_json, call, seed_user, test_app};

fn paper_response(paper_id: &str, commit: &str, sid: &str) -> Value {
    json!({
        "paperId": paper_id,
        "schoolId": "sch-1",
        "repoId": "repo-1",
        "commitHash": commit,
        "refName": "main",
        "sid": sid,
        "seed": 42,
        "docHash": "doc-hash-1",
        "objectKey": "papers/p1.odt",
        "blueprint": { "schoolId": "sch-1", "repoId": "repo-1", "refName": "main",
                       "totalScore": 10, "maxMinutes": 30, "seed": 42 },
        "plan": {
            "items": [
                { "stableId": "item-1", "blobHash": "blob-1", "score": 4, "minutes": 5,
                  "knowledgePath": "代数/函数", "difficulty": "medium", "itemType": "choice" },
                { "stableId": "item-2", "blobHash": "blob-2", "score": 6, "minutes": 10,
                  "knowledgePath": "代数/方程", "difficulty": "hard", "itemType": "fill" }
            ],
            "coverage": { "knowledgeHits": {}, "difficultyHits": {}, "typeHits": {},
                          "totalScore": 10, "estimatedMinutes": 15 },
            "seed": 42,
            "fitness": 0.1
        },
        "questions": [
            { "stableId": "item-1", "stem": "函数 f(x)=x^2-4x+3 的最小值是？",
              "answer": "A", "options": [["A", "-1"], ["B", "0"], ["C", "1"], ["D", "3"]],
              "score": 4, "minutes": 5 },
            { "stableId": "item-2", "stem": "方程 x^2-1=0 的正根是？",
              "answer": "1", "options": [], "score": 6, "minutes": 10 }
        ],
        "createdBy": "admin-1",
        "createdAt": "2026-12-27T00:00:00Z"
    })
}

async fn spawn_examgen_mock() -> String {
    let app = Router::new().route(
        "/api/papers/by-ref",
        get(|headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
            let auth_ok = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                == Some("Bearer cap-valid");
            if !auth_ok {
                return (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" })));
            }
            let body = paper_response(
                q.get("paperId").map(String::as_str).unwrap_or(""),
                q.get("commit").map(String::as_str).unwrap_or(""),
                q.get("sid").map(String::as_str).unwrap_or(""),
            );
            (StatusCode::OK, Json(body))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

fn import_body(paper_id: &str, commit: &str, sid: &str, capability: &str) -> Value {
    json!({
        "paperId": paper_id,
        "commit": commit,
        "sid": sid,
        "capability": capability
    })
}

#[tokio::test]
async fn import_by_ref_persists_items_with_examgen_reference_idempotently() {
    let dir = tempfile::tempdir().expect("tempdir for itembank");
    let db_path = dir.path().join("itembank-test.sqlite3");
    // 连接池进程级复用，临时目录需随进程存活。
    std::mem::forget(dir);
    std::env::set_var("HUB_ITEMBANK_DB_PATH", &db_path);
    let mock_url = spawn_examgen_mock().await;
    std::env::set_var("EXAMGEN_BASE_URL", &mock_url);

    let app = test_app().await;
    let teacher = seed_user(&app.store, "Teacher", vec![]).await;
    let token = common::bearer_token(&teacher);

    // 卡券无效 → 502，不落库。
    let bad = import_body("paper-p1", "commit-v1", "sid-1", "cap-wrong");
    let (status, _) =
        body_json(call(&app.app, authed_post_json(&token, "/api/itembank/import-by-ref", bad)).await).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);

    let body = import_body("paper-p1", "commit-v1", "sid-1", "cap-valid");
    let (status, resp) = body_json(
        call(
            &app.app,
            authed_post_json(&token, "/api/itembank/import-by-ref", body.clone()),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["status"], "ok");
    assert_eq!(resp["imported"], 2);
    let ids = resp["itemIds"].as_array().unwrap();
    assert_eq!(ids.len(), 2);

    // 本地题库已有两道题，带引用字段与 homework 自有 QType。
    let pool = hub_api::itembank_import::local_itembank_pool()
        .await
        .unwrap();
    #[derive(sqlx::FromRow)]
    struct ImportedRow {
        qtype: String,
        answer: String,
        examgen_item_id: Option<String>,
        examgen_commit: Option<String>,
    }
    let rows: Vec<ImportedRow> = sqlx::query_as(
        "SELECT qtype, answer, examgen_item_id, examgen_commit FROM item \
         ORDER BY examgen_item_id",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].examgen_item_id.as_deref(), Some("item-1"));
    assert_eq!(rows[0].examgen_commit.as_deref(), Some("commit-v1"));
    assert_eq!(rows[0].qtype, "single");
    assert_eq!(rows[0].answer, "A");
    assert_eq!(rows[1].examgen_item_id.as_deref(), Some("item-2"));
    assert_eq!(rows[1].qtype, "blank");

    // 同引用重导：幂等，不新增行、本地 id 不变。
    let (status, resp2) = body_json(
        call(
            &app.app,
            authed_post_json(&token, "/api/itembank/import-by-ref", body),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp2["itemIds"], json!(ids));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM item")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}
