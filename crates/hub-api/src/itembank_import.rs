//! P2 主链第一段：examgen → homework（题库进作业）。
//!
//! 不搞双轨大迁移、不做运行时远程调用：老师按引用（paperId + commit + sid + 能力卡券）
//! 调一次 `POST /api/itembank/import-by-ref`，复用 examgen 已实现的
//! `GET /api/papers/by-ref` 把指定 commit 版本的题目内容拉到 homework 本地 `item` 表，
//! 并写入 `examgen_item_id` / `examgen_commit` 引用字段。之后作业系统完全离线可用。
//!
//! homework 自有 `QType` 保留：examgen 的 `itemType` 只用于映射到本地题型，
//! 不统一题型枚举，也不改变本地评分/组卷口径。

use std::time::Duration;

use axum::{extract::State, http::StatusCode, Json};
use itembank_core::{
    db::{open_db, upsert_imported_item},
    models::{ItemDraft, QType},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tokio::sync::OnceCell;

use crate::routes::AppState;

/// 本地题库连接池：首次导入时按 `HUB_ITEMBANK_DB_PATH` 打开并幂等建表/补列。
static ITEMBANK_DB: OnceCell<SqlitePool> = OnceCell::const_new();

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportByRefRequest {
    pub paper_id: String,
    pub commit: String,
    pub sid: String,
    /// examgen 签发的 capability token（aud=sharing, resource=paperId）。
    pub capability: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PaperRefResponse {
    paper_id: String,
    commit_hash: String,
    #[serde(default)]
    questions: Vec<ExportQuestionDto>,
    #[serde(default)]
    plan: Option<PaperPlanDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportQuestionDto {
    stable_id: String,
    stem: String,
    answer: String,
    #[serde(default)]
    options: Vec<(String, String)>,
    score: i32,
    minutes: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PaperPlanDto {
    #[serde(default)]
    items: Vec<PlannedItemDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlannedItemDto {
    stable_id: String,
    #[serde(default)]
    knowledge_path: String,
    #[serde(default)]
    difficulty: String,
    #[serde(default)]
    item_type: String,
}

fn examgen_base_url() -> Result<String, (StatusCode, Json<Value>)> {
    std::env::var("EXAMGEN_BASE_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "EXAMGEN_BASE_URL is not configured" })),
            )
        })
}

/// 本地题库连接池（首次调用按 `HUB_ITEMBANK_DB_PATH` 打开并幂等建表/补列）。
pub async fn local_itembank_pool() -> Result<&'static SqlitePool, (StatusCode, Json<Value>)> {
    ITEMBANK_DB
        .get_or_try_init(|| async {
            let path = std::env::var("HUB_ITEMBANK_DB_PATH")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "itembank.sqlite3".to_owned());
            open_db(&path)
                .await
                .map_err(|e| anyhow::anyhow!("open itembank db: {e}"))
        })
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "itembank db unavailable");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "itembank db unavailable" })),
            )
        })
}

/// 把 examgen 的 itemType 映射到 homework 自有 QType（不做题型大统一）。
fn map_qtype(item_type: &str, answer: &str, stem: &str) -> QType {
    match item_type {
        "choice" => {
            let letters = answer.trim();
            if letters.len() > 1 && letters.chars().all(|c| c.is_ascii_alphabetic()) {
                QType::Multi
            } else {
                QType::Single
            }
        }
        "fill" => QType::Blank,
        "judgment" => QType::Judge,
        "essay" | "short_answer" => QType::Calc,
        _ => QType::from_tag(stem).unwrap_or(QType::Single),
    }
}

fn map_difficulty(raw: &str) -> Option<i32> {
    match raw {
        "easy" => Some(2),
        "medium" => Some(3),
        "hard" => Some(4),
        _ => None,
    }
}

fn bad_request(msg: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })))
}

/// GET /api/itembank/items —— 列出本地题库（含 P2 examgen 引用字段），供出包 UI 选题。
pub async fn list_local_items() -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = local_itembank_pool().await?;
    let items = itembank_core::db::list_items(pool, None, None)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "itembank read failed"}))))?;
    serde_json::to_value(items)
        .map(Json)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "serialize failed"}))))
}

/// POST /api/itembank/import-by-ref —— 按引用把 examgen 指定 commit 的题目拉入本地题库。
pub async fn import_by_ref(
    State(_state): State<AppState>,
    Json(req): Json<ImportByRefRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if req.paper_id.is_empty() || req.commit.is_empty() || req.sid.is_empty() || req.capability.is_empty() {
        return Err(bad_request("paperId / commit / sid / capability are required"));
    }
    let base = examgen_base_url()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    let url = format!("{base}/api/papers/by-ref");
    let resp = client
        .get(url)
        .bearer_auth(&req.capability)
        .query(&[
            ("paperId", req.paper_id.as_str()),
            ("commit", req.commit.as_str()),
            ("sid", req.sid.as_str()),
        ])
        .send()
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "fetch examgen paper by ref failed");
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": "examgen by-ref unavailable" })),
            )
        })?;
    if !resp.status().is_success() {
        return Err((
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "examgen by-ref rejected capability or reference" })),
        ));
    }
    let paper: PaperRefResponse = resp.json().await.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "invalid examgen by-ref response" })),
        )
    })?;
    if paper.paper_id != req.paper_id || paper.commit_hash != req.commit {
        return Err(bad_request("paperId / commit mismatch in by-ref response"));
    }

    let planned = paper.plan.as_ref().map(|p| p.items.as_slice()).unwrap_or(&[]);
    let pool = local_itembank_pool().await?;
    let mut local_ids = Vec::with_capacity(paper.questions.len());
    for (idx, q) in paper.questions.iter().enumerate() {
        let meta = planned.iter().find(|p| p.stable_id == q.stable_id);
        let qtype = map_qtype(
            meta.map(|m| m.item_type.as_str()).unwrap_or(""),
            &q.answer,
            &q.stem,
        );
        let draft = ItemDraft {
            label: format!("T{}", idx + 1),
            subject: String::new(),
            qtype,
            stem: q.stem.clone(),
            options: q.options.iter().map(|(_, text)| text.clone()).collect(),
            answer: q.answer.clone(),
            solution: String::new(),
            diff_manual: meta.and_then(|m| map_difficulty(&m.difficulty)),
            knowledge: meta
                .and_then(|m| {
                    if m.knowledge_path.is_empty() {
                        None
                    } else {
                        Some(vec![m.knowledge_path.clone()])
                    }
                })
                .unwrap_or_default(),
            time_sec: (q.minutes.max(1) * 60),
            score: q.score as f32,
        };
        let id = upsert_imported_item(pool, &draft, &q.stable_id, &paper.commit_hash)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "upsert imported item failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": "import item failed" })),
                )
            })?;
        local_ids.push(id);
    }

    tracing::info!(
        paper_id = %paper.paper_id,
        commit = %paper.commit_hash,
        imported = local_ids.len(),
        "examgen paper imported into local itembank"
    );
    Ok(Json(json!({
        "status": "ok",
        "paperId": paper.paper_id,
        "commit": paper.commit_hash,
        "sid": req.sid,
        "imported": local_ids.len(),
        "itemIds": local_ids,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examgen_item_type_maps_to_homework_qtype() {
        assert_eq!(map_qtype("choice", "A", ""), QType::Single);
        assert_eq!(map_qtype("choice", "AB", ""), QType::Multi);
        assert_eq!(map_qtype("fill", "", ""), QType::Blank);
        assert_eq!(map_qtype("judgment", "对", ""), QType::Judge);
        assert_eq!(map_qtype("essay", "", ""), QType::Calc);
        assert_eq!(map_qtype("short_answer", "", ""), QType::Calc);
    }

    #[test]
    fn difficulty_maps_to_homework_scale() {
        assert_eq!(map_difficulty("easy"), Some(2));
        assert_eq!(map_difficulty("medium"), Some(3));
        assert_eq!(map_difficulty("hard"), Some(4));
        assert_eq!(map_difficulty("unknown"), None);
    }
}
