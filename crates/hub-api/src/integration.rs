//! 跨产品契约事件入口（P1 事件闭环）。
//!
//! 网关从 admin 的 outbox 拉取 `EventEnvelope`，按订阅关系补齐成绩详情后投递到此处。
//! 消费端按契约 `event_id` 幂等去重（与业务逻辑共用同一 Store），再复用中枢
//! `process_event` 的成绩记录与预警引擎——重复投递不产生重复成绩/预警。
//!
//! 契约正文只放引用（`record_id` / `review_id`），不含分数；`gradeDetail` 是网关按
//! `record_id` 从 admin 拉取的同步数据，属于投递命令的一部分，不写回事件 outbox。

use std::str::FromStr;

use axum::{extract::State, http::StatusCode, Json};
use drafftink_contracts::{EventEnvelope, EventKind, EventPayload};
use hub_core::{
    event_bus::process_event,
    models::{DomainEvent, StudentId, Subject},
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::routes::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalEventDelivery {
    /// 契约事件信封；`event_id` 为全局幂等键。
    pub envelope: EventEnvelope,
    /// 仅 `grade.published` 需要：网关按 `record_id` 从 admin 拉取的成绩详情。
    pub grade_detail: Option<PublishedGradeDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedGradeDetail {
    pub student_id: String,
    pub score: f32,
    pub max_score: f32,
    pub assignment_id: String,
    pub subject_id: String,
}

fn bad_request(msg: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })))
}

/// POST /api/integration/events —— 接收外部契约事件（需 Admin 角色）。
pub async fn ingest_external_event(
    State(state): State<AppState>,
    Json(delivery): Json<ExternalEventDelivery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let envelope: EventEnvelope = delivery.envelope;
    envelope
        .validate()
        .map_err(|_| bad_request("invalid event envelope"))?;
    if envelope.kind() != EventKind::GradePublished {
        return Err(bad_request("unsupported event topic"));
    }
    let EventPayload::GradePublished { record_id, .. } = &envelope.payload else {
        return Err(bad_request("unsupported event payload"));
    };
    let detail = delivery
        .grade_detail
        .ok_or_else(|| bad_request("gradeDetail is required for grade.published"))?;

    // 指纹仅用于审计/排查同 event_id 异内容；幂等判定以 event_id 主键为准。
    let payload_hash = serde_json::to_string(&envelope.payload)
        .map_err(|_| bad_request("invalid event payload"))?;
    let first = state
        .store
        .claim_event(&envelope.event_id, envelope.topic(), &payload_hash)
        .await
        .map_err(|_| internal_error())?;
    if !first {
        return Ok(Json(json!({
            "status": "duplicate",
            "eventId": envelope.event_id,
        })));
    }

    let domain = DomainEvent::AssignmentGraded {
        student_id: StudentId(detail.student_id),
        assignment_id: detail.assignment_id,
        score: detail.score,
        subject: Subject::from_str(&detail.subject_id).unwrap_or(Subject::Other),
        max_score: if detail.max_score > 0.0 {
            detail.max_score
        } else {
            100.0
        },
        graded_at: Some(envelope.occurred_at),
        work_type: Some("regular".to_string()),
    };
    // 与 EventBus 共用同一处理函数；失败时释放认领，允许网关重放。
    if let Err(e) = process_event(state.store.as_ref(), domain).await {
        let _ = state.store.release_event(&envelope.event_id).await;
        tracing::warn!("external event {} failed: {e}", envelope.event_id);
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "event processing failed" })),
        ));
    }
    tracing::info!(
        event_id = %envelope.event_id,
        topic = envelope.topic(),
        record_id = %record_id,
        "external event consumed"
    );
    Ok(Json(json!({
        "status": "ok",
        "eventId": envelope.event_id,
        "topic": envelope.topic(),
    })))
}

fn internal_error() -> (StatusCode, Json<Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "error": "internal server error" })),
    )
}
