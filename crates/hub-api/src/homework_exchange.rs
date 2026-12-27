//! P3 主链第二、三段：homework 按契约出包、接收 quickmark 回传结果。
//!
//! 出包题目来自本地题库 `item` 表（携带 P2 导入时写入的 `examgen_item_id` 引用），
//! 替代人工 xlsx 模板；回传结果按 `package_id` 幂等落学生档案并触发预警评估。

use axum::{extract::State, http::StatusCode, Json};
use drafftink_contracts::{
    ExchangePaperRef, ExchangeQuestion, ExchangeQuestionKind, ExchangeResponse, ExchangeResultPackage,
    ExchangeStudent, HomeworkPackage, SCHEMA_VERSION,
};
use hub_core::{
    event_bus::process_event,
    models::{DomainEvent, StudentId, Subject},
};
use itembank_core::db::get_items;
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use crate::{
    itembank_import::local_itembank_pool,
    routes::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildPackageRequest {
    pub package_id: String,
    pub title: String,
    pub school_id: String,
    pub class_id: String,
    pub subject_id: String,
    pub item_ids: Vec<i64>,
    /// 不传时按 `classId` 从本地学生档案取名册（student_no = student_id）。
    #[serde(default)]
    pub students: Option<Vec<ExchangeStudent>>,
    #[serde(default)]
    pub responses: Vec<ExchangeResponse>,
    #[serde(default)]
    pub paper_ref: Option<ExchangePaperRef>,
}

fn bad_request(msg: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })))
}

/// POST /api/exchange/packages —— 组装 `HomeworkPackage`（纯本地，不发网络请求）。
pub async fn build_package(
    State(state): State<AppState>,
    Json(req): Json<BuildPackageRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if req.item_ids.is_empty() {
        return Err(bad_request("itemIds must not be empty"));
    }
    let pool = local_itembank_pool().await?;
    let items = get_items(pool, &req.item_ids)
        .await
        .map_err(|_| bad_request("itemIds contains non-existent local item"))?;

    let questions: Vec<ExchangeQuestion> = items
        .into_iter()
        .enumerate()
        .map(|(idx, it)| ExchangeQuestion {
            question_no: (idx + 1) as u32,
            item_id: it.examgen_item_id,
            kind: ExchangeQuestionKind::from_qtype_str(&it.qtype),
            stem: it.stem,
            options: it.options,
            answer: it.answer,
            full_score: f64::from(it.score),
            solution: if it.solution.is_empty() { None } else { Some(it.solution) },
        })
        .collect();

    let students = match req.students {
        Some(list) => list,
        None => state
            .store
            .get_students_in_class(&req.class_id)
            .await
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "store error"}))))?
            .into_iter()
            .map(|p| ExchangeStudent {
                student_no: p.student_id.0.clone(),
                name: p.student_id.0.clone(),
                class_id: req.class_id.clone(),
            })
            .collect(),
    };

    let pkg = HomeworkPackage {
        schema_version: SCHEMA_VERSION,
        package_id: req.package_id,
        school_id: req.school_id,
        class_id: req.class_id,
        subject_id: req.subject_id,
        title: req.title,
        paper_ref: req.paper_ref,
        questions,
        students,
        responses: req.responses,
    };
    pkg.validate().map_err(|_| bad_request("invalid HomeworkPackage"))?;
    serde_json::to_value(&pkg)
        .map(Json)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "serialize failed"}))))
}

/// POST /api/exchange/results —— 按包接收 quickmark 回传结果（按 `package_id` 幂等）。
pub async fn ingest_results(
    State(state): State<AppState>,
    Json(pkg): Json<ExchangeResultPackage>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    pkg.validate().map_err(|_| bad_request("invalid ExchangeResultPackage"))?;
    let claim_key = format!("exchange-result:{}", pkg.package_id);
    let payload_hash = serde_json::to_string(&pkg.question_stats).unwrap_or_default();
    let first = state
        .store
        .claim_event(&claim_key, "exchange.result", &payload_hash)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "store error"}))))?;
    if !first {
        return Ok(Json(json!({ "status": "duplicate", "packageId": pkg.package_id })));
    }

    let subject = Subject::from_str(&pkg.subject_id).unwrap_or(Subject::Other);
    for st in &pkg.students {
        if st.items.is_empty() {
            continue;
        }
        let max_score: f32 = st.items.iter().map(|it| it.full_score as f32).sum();
        let domain = DomainEvent::AssignmentGraded {
            student_id: StudentId(st.student_no.clone()),
            assignment_id: format!("exchange:{}", pkg.package_id),
            score: st.total_score as f32,
            subject,
            max_score: if max_score > 0.0 { max_score } else { 100.0 },
            graded_at: None,
            work_type: Some("regular".to_string()),
        };
        if let Err(e) = process_event(state.store.as_ref(), domain).await {
            let _ = state.store.release_event(&claim_key).await;
            tracing::warn!(error = %e, "ingest exchange results failed");
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "result processing failed" })),
            ));
        }
    }

    Ok(Json(json!({
        "status": "ok",
        "packageId": pkg.package_id,
        "applied": pkg.students.len(),
    })))
}
