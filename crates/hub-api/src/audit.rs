//! 全局敏感读/导出审计：本地只追加落库 + 可选汇聚到 drafftink-id。
//!
//! 数据主权在校内服务，因此**本地 SQLite 审计表是必达路径**（写失败即拒绝本次敏感读，
//! fail-closed）；配置了 `ID_AUDIT_TOKEN` 时再异步把同一条契约事件转发到 id 的
//! `/api/id/audit` 做全校汇总，转发失败只告警，不影响本地留痕与业务可用性。

use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use drafftink_contracts::{audit_action, AuditEvent, RESULT_DENIED, RESULT_OK};
use hub_core::auth::UserClaims;
use hub_core::models::AuditRecord;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::routes::AppState;

/// 可选的全校审计汇聚通道。令牌应是 id 签发的校管服务令牌（允许代报真实操作者）。
#[derive(Clone)]
pub struct AuditSink {
    pub base_url: String,
    pub token: String,
    pub client: reqwest::Client,
}

impl AuditSink {
    pub fn from_env() -> Option<Self> {
        let base = std::env::var("ID_BASE_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())?;
        let token = std::env::var("ID_AUDIT_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        Some(Self {
            base_url: base,
            token,
            client: reqwest::Client::new(),
        })
    }
}

fn clamp(s: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in s.chars().take(max) {
        out.push(ch);
    }
    out
}

/// 追加一条审计留痕。`result` 取 `RESULT_OK` / `RESULT_DENIED`。
pub async fn record_audit(
    state: &AppState,
    actor: &str,
    action: &str,
    target: &str,
    result: &str,
    detail: Option<&str>,
) -> Result<(), (StatusCode, Json<Value>)> {
    let event = AuditEvent {
        actor: clamp(actor, 128),
        action: clamp(action, 128),
        target: clamp(target, 256),
        occurred_at: Utc::now().to_rfc3339(),
        result: result.to_string(),
        detail: detail.map(|d| clamp(d, 1024)),
    };
    if !event.is_well_formed() {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "code": "AUDIT_INVALID", "error": "审计记录校验失败" })),
        ));
    }
    state
        .store
        .record_audit(&AuditRecord {
            id: hub_core::new_id("audit"),
            occurred_at: event.occurred_at.clone(),
            actor: event.actor.clone(),
            action: event.action.clone(),
            target: event.target.clone(),
            result: event.result.clone(),
            detail: event.detail.clone(),
        })
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": "AUDIT_STORAGE", "error": "审计写入失败" })),
            )
        })?;

    if let Some(sink) = state.audit_sink.as_ref() {
        let sink = Arc::clone(sink);
        let payload = json!({
            "actor": event.actor,
            "action": event.action,
            "target": event.target,
            "occurredAt": event.occurred_at,
            "result": event.result,
            "detail": event.detail,
        });
        tokio::spawn(async move {
            let url = format!("{}/api/id/audit", sink.base_url.trim_end_matches('/'));
            match sink
                .client
                .post(url)
                .bearer_auth(&sink.token)
                .json(&payload)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {}
                Ok(resp) => {
                    tracing::warn!("审计汇聚到 id 被拒绝：HTTP {}", resp.status());
                }
                Err(e) => {
                    tracing::warn!("审计汇聚到 id 失败（本地留痕已落库）：{e}");
                }
            }
        });
    }
    Ok(())
}

/// 敏感读成功留痕（如查看班级学情、导出错题本）。
pub async fn record_read(
    state: &AppState,
    actor: &str,
    action: &str,
    target: &str,
    detail: Option<&str>,
) -> Result<(), (StatusCode, Json<Value>)> {
    record_audit(state, actor, action, target, RESULT_OK, detail).await
}

/// 越权/过期学期访问被拒留痕（威慑 + 溯源）。
pub async fn record_denied(
    state: &AppState,
    actor: &str,
    action: &str,
    target: &str,
    detail: Option<&str>,
) -> Result<(), (StatusCode, Json<Value>)> {
    record_audit(state, actor, action, target, RESULT_DENIED, detail).await
}

/// 常用动作名（与 contracts::audit_action 对齐）。
pub const VIEW_CLASS: &str = audit_action::ANALYTICS_VIEW_CLASS;
pub const VIEW_STUDENT: &str = audit_action::ANALYTICS_VIEW_STUDENT;
pub const ROLE_CHANGE: &str = audit_action::ROLE_ASSIGNMENT_CHANGE;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    pub actor: Option<String>,
    pub action: Option<String>,
    pub target: Option<String>,
    pub limit: Option<usize>,
}

/// GET /api/audit —— 校管溯源查询（只追加审计表，按时间倒序）。
pub async fn list_audit_handler(
    State(state): State<AppState>,
    _user: Extension<UserClaims>,
    Query(q): Query<AuditQuery>,
) -> Result<Json<Vec<AuditRecord>>, (StatusCode, Json<Value>)> {
    let rows = state
        .store
        .list_audit(
            q.actor.as_deref(),
            q.action.as_deref(),
            q.target.as_deref(),
            q.limit.unwrap_or(100),
        )
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": "AUDIT_STORAGE", "error": "审计读取失败" })),
            )
        })?;
    Ok(Json(rows))
}
