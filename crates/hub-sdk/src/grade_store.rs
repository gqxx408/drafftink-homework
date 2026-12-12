//! `GradeStore` 的 HTTP driver：C/S 架构里客户端一侧的实现。
//!
//! 与 `homework-core::grade_store::SqliteGradeStore` 实现同一个
//! [`homework_ports::GradeStore`] trait。调用方（桌面导出链）只认 trait，
//! 因此「本地读 SQLite」切到「远程读 hub-api」时**调用方一行不用改**——
//! 这正是 C/S 迁移第一步抽端口的意义。
//!
//! ## HTTP 契约（与 hub-api 对齐）
//!
//! - `GET /api/classes/{class_id}/grade-snapshot`
//! - 请求头 `Authorization: Bearer <token>`（由 [`HubClient`] 自动注入）
//! - 200 → JSON 序列化的 `GradeSnapshot`（四个 DTO 都 derive Serialize/Deserialize）
//! - 401 / 403 → `FORBIDDEN`，404 → `NOT_FOUND`，5xx / 网络错 → `TRANSPORT`
//!
//! ### 为什么 `teacher_id` 不进请求
//!
//! 端口签名里没有 `teacher_id`（与本地 driver 一致）：身份由 JWT 承载，
//! 服务端从 claims 取归属并校验。客户端传 teacher_id 等于让前端自证身份，
//! 是提示词 §6 的红线。因此本 driver 连查询参数都不带 teacher_id。
//!
//! ### 为什么错误不回显服务端 body
//!
//! hub-api 的 error body 是人读散文，可能含内部细节；稳定码取自 HTTP 状态，
//! 文案固定。调用方 switch 只认 `CoreError::code()`，不认字符串（§5/§6）。

use std::sync::Arc;

use homework_ports::error::{CoreError, CoreResult};
use homework_ports::grade::{GradeSnapshot, GradeStore};

use crate::client::HubClient;

/// 通过 hub-api 读成绩单快照的 driver。
///
/// 只持 `Arc<HubClient>`：token、base_url、rustls 客户端全部复用，
/// 不在本结构里复制配置，避免两端漂移。可 clone（Arc 廉价），便于并发命令共享。
#[derive(Clone)]
pub struct HttpGradeStore {
    client: Arc<HubClient>,
}

impl HttpGradeStore {
    /// 用一个已登录的 `HubClient` 构造。
    ///
    /// 未登录也能构造，但请求会 401 → `FORBIDDEN`；让调用方决定何时登录，
    /// 不在构造期做 I/O（保持纯构造）。
    pub fn new(client: Arc<HubClient>) -> Self {
        Self { client }
    }
}

#[async_trait::async_trait]
impl GradeStore for HttpGradeStore {
    async fn grade_snapshot(&self, class_id: i32) -> CoreResult<GradeSnapshot> {
        let url = format!(
            "{}/api/classes/{}/grade-snapshot",
            self.client.base_url(),
            class_id
        );
        let resp = self
            .client
            .http_client()
            .get(&url)
            .bearer_auth(self.client.current_token())
            .send()
            .await
            .map_err(|e| CoreError::Transport(format!("请求成绩单失败：{e}")))?;

        let status = resp.status();
        match status.as_u16() {
            200..=299 => resp
                .json::<GradeSnapshot>()
                .await
                .map_err(|e| CoreError::Internal(format!("成绩单响应格式错误：{e}"))),
            401 | 403 => Err(CoreError::Forbidden("无权访问该成绩单".into())),
            404 => Err(CoreError::NotFound("成绩单不存在".into())),
            429 => Err(CoreError::Transport("服务繁忙，请稍后重试".into())),
            500..=599 => Err(CoreError::Transport(format!("服务端错误（HTTP {status}）"))),
            // 未知 4xx（如 400）按入参非法处理，同样固定文案不回显 body。
            400..=499 => Err(CoreError::InvalidInput("成绩单请求被拒绝".into())),
            _ => Err(CoreError::Transport(format!("意外的 HTTP 状态（{status}）"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::{Request, State};
    use axum::response::{IntoResponse, Response};
    use axum::routing::get;
    use axum::{Json, Router};
    use homework_ports::grade::{
        GradeAssignmentRow, GradeSnapshot, GradeStudentRow, GradeSubmissionRow,
    };
    use serde_json::json;
    use std::net::SocketAddr;
    use tokio::net::TcpListener;

    /// mock server 的共享状态：用 struct 而非元组，避免 clippy type_complexity。
    #[derive(Clone)]
    struct MockState {
        status: u16,
        body: serde_json::Value,
        seen_auth: Arc<std::sync::Mutex<Option<String>>>,
    }

    /// 起一个 mock server，返回由 `status` 决定的响应；同时把收到的
    /// Authorization 头记录到 `seen_auth`，验证 driver 确实注入了 JWT。
    async fn spawn_mock(
        status: u16,
        body: serde_json::Value,
        seen_auth: Arc<std::sync::Mutex<Option<String>>>,
    ) -> String {
        async fn handler(State(state): State<MockState>, req: Request) -> Response {
            *state.seen_auth.lock().unwrap() = req
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            (
                axum::http::StatusCode::from_u16(state.status).unwrap(),
                Json(state.body),
            )
                .into_response()
        }

        let app = Router::new()
            .route("/api/classes/:class_id/grade-snapshot", get(handler))
            .with_state(MockState {
                status,
                body,
                seen_auth,
            });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn sample_snapshot() -> GradeSnapshot {
        GradeSnapshot {
            class_name: "成绩班".into(),
            students: vec![GradeStudentRow {
                id: 1,
                student_number: "0001".into(),
                name: "张三".into(),
            }],
            assignments: vec![GradeAssignmentRow {
                id: 10,
                date: "2026-10-01".into(),
                title: "第一次作业".into(),
            }],
            submissions: vec![GradeSubmissionRow {
                student_id: 1,
                assignment_id: 10,
                status: "已交".into(),
                score: Some("85".into()),
            }],
        }
    }

    #[tokio::test]
    async fn success_roundtrips_snapshot_and_sends_bearer() {
        let seen = Arc::new(std::sync::Mutex::new(None));
        let base = spawn_mock(200, json!(sample_snapshot()), seen.clone()).await;
        let client = Arc::new(HubClient::new(&base, "test-jwt"));
        let store = HttpGradeStore::new(client);

        let snap = store.grade_snapshot(7).await.unwrap();
        assert_eq!(snap, sample_snapshot());
        assert_eq!(seen.lock().unwrap().as_deref(), Some("Bearer test-jwt"));
    }

    #[tokio::test]
    async fn status_codes_map_to_stable_errors_without_echoing_body() {
        let cases = [
            (401, "FORBIDDEN", "张三的隐私班级"),
            (403, "FORBIDDEN", "teacher_id=99"),
            (404, "NOT_FOUND", "secret-class-name"),
            (429, "TRANSPORT", "internal stack trace"),
            (503, "TRANSPORT", "db password leak"),
            (400, "INVALID_INPUT", "raw sql"),
        ];
        for (status, want_code, poison) in cases {
            let base = spawn_mock(
                status,
                json!({ "error": poison }),
                Arc::new(std::sync::Mutex::new(None)),
            )
            .await;
            let store = HttpGradeStore::new(Arc::new(HubClient::new(&base, "t")));
            let err = store.grade_snapshot(1).await.unwrap_err();
            assert_eq!(err.code(), want_code, "HTTP {status} 的码不对");
            assert!(
                !err.detail().contains(poison),
                "HTTP {status} 回显了服务端 body（§6）"
            );
        }
        // 429/5xx 可重试，401/404/400 不可重试——与 CoreError::is_retryable 一致。
        assert!(CoreError::Transport("x".into()).is_retryable());
        assert!(!CoreError::Forbidden("x".into()).is_retryable());
    }

    #[tokio::test]
    async fn malformed_json_is_internal_not_empty_snapshot() {
        let base = spawn_mock(
            200,
            json!({ "unexpected": "shape" }),
            Arc::new(std::sync::Mutex::new(None)),
        )
        .await;
        let store = HttpGradeStore::new(Arc::new(HubClient::new(&base, "t")));
        let err = store.grade_snapshot(1).await.unwrap_err();
        assert_eq!(err.code(), "INTERNAL");
    }
}
