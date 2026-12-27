//! 集成测试共享脚手架。
//!
//! 提供不监听端口的 `test_app()`（内存化独立 SQLite），以及用户/学生数据的 seed 与
//! 请求辅助函数。所有测试共用同一个**进程级**日志初始化（`Once`）与独立数据库
//! （`tempfile`），故互不干扰。
//!
//! ## 受信任 peer 配置
//! 本版本 hub-api 布局不含 P2P peer 信任清单——信任边界收敛为「JWT 角色 + 班级归属」。
//! 这里的等价配置是：确定性 JWT 密钥（`HUB_JWT_SECRET`）+ 角色/班级的作用域 seed，
//! 见 [`seed_user`]。
#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tower::ServiceExt;

use hub_core::auth::{claims_for, create_token, hash_password, jwt_secret};
use hub_core::event_bus::EventBus;
use hub_core::models::{Role, StudentId, StudentProfile, User};

pub type SharedStore = hub_core::store::SharedStore;

/// 组装好的应用味测试对象：持有 Router（不监听端口）、共享存储与事件总线。
pub struct TestApp {
    pub app: Router,
    pub store: SharedStore,
    pub bus: EventBus,
    /// 持有临时目录句柄：一旦 drop 就删目录，SQLite 文件随之消失。
    /// 必须随 TestApp 存活到测试结束，否则并发 seed 会报 "unable to open database file"。
    _db_dir: tempfile::TempDir,
    _consumer: tokio::task::JoinHandle<()>,
}

pub struct SeededUser {
    pub user: User,
    pub password: String,
}

/// 为 `login` handler 注入一个假的 `ConnectInfo`。
/// `oneshot` 不走真实网络，不会自动填充连接信息；而 `login` 依赖它取客户端 IP 记审计。
/// 这里在测试中间件里显式塞入一个占位地址，保证 handler 能正常提取。
async fn inject_connect_info(mut req: Request, next: Next) -> Response {
    req.extensions_mut().insert(ConnectInfo::<SocketAddr>(
        "127.0.0.1:9999".parse().expect("valid test addr"),
    ));
    next.run(req).await
}

// ---- 进程级一次性环境：日志目录 + 确定性 JWT 密钥 ----

static ENV_INIT: std::sync::Once = std::sync::Once::new();
static LOG_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// 每个测试进程只初始化一次日志系统，并把 HUB_LOG_DIR 指向临时目录（保证审计可读断言）。
/// 同时固定 HUB_JWT_SECRET，使 dev/release 两种 profile 下签发与校验用到同一密钥（确定性）。
fn ensure_logging() {
    ENV_INIT.call_once(|| {
        let dir = tempfile::tempdir().expect("tempdir for logs");
        let path = dir.path().to_path_buf();
        // 释放 TempDir 守卫：目录需存活至进程结束，供 read_audit 反复读取。
        std::mem::forget(dir);
        std::env::set_var("HUB_JWT_SECRET", "hs-test-secret");
        std::env::set_var("HUB_LOG_DIR", &path);
        hub_core::logging::init_logging().expect("init_logging");
        let _ = LOG_DIR.set(path);
    });
}

/// 读取全部审计日志行（JSON）。
pub fn read_audit_lines() -> Vec<Value> {
    let mut out = Vec::new();
    let Some(dir) = LOG_DIR.get() else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("audit") && name.ends_with(".log") {
            let content = std::fs::read_to_string(entry.path()).unwrap_or_default();
            for line in content.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// 审计日志中是否存在某事件类型，且 details 里含 `needle`。
///
/// 审计由 tracing 异步写入，且进程内所有测试共用同一个 HUB_LOG_DIR；
/// CI 并行跑时可能读到尚未 flush 的行，故短暂重试（最多 ~500ms）。
pub fn audit_has_event(event_type: &str, needle: &str) -> bool {
    for _ in 0..50 {
        let hit = read_audit_lines().iter().any(|v| {
            v["event_type"].as_str() == Some(event_type)
                && v["details"].as_str().is_some_and(|d| d.contains(needle))
        });
        if hit {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

/// 进程级测试日志目录（由 `ensure_logging` 指向临时目录）。
pub fn log_dir() -> Option<PathBuf> {
    LOG_DIR.get().cloned()
}

/// 拼接日志目录下所有 `.log` 文件的文本（业务 + 审计 + P2P）。
/// 用于安全断言：凭据（密码 / JWT token 原文）不得出现在任何日志输出里。
pub fn read_all_log_text() -> String {
    let Some(dir) = LOG_DIR.get() else {
        return String::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return String::new();
    };
    let mut out = String::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".log") {
            out.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
        }
    }
    out
}

// ---- 数据库 / Router 组装 ----

/// 建一个**独立**的临时文件 SQLite 数据库并跑迁移；组装 Router 与事件总线消费者。
/// 不做任何 TCP 监听，请求一律走 `tower::ServiceExt::oneshot`。
pub async fn test_app() -> TestApp {
    test_app_with_id_auth(None).await
}

/// 同 `test_app`，但可注入 id JWKS 验签通道（P0 身份收敛双通道测试）。
/// `Some` = 鉴权中间件优先 id RS256，失败回退 HS256。
pub async fn test_app_with_id_auth(
    id_auth: Option<Arc<drafftink_id_client::JwksVerifier>>,
) -> TestApp {
    ensure_logging();

    let dir = tempfile::tempdir().expect("tempdir for db");
    let db_path = dir.path().join("test.db");
    let opts = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await
        .expect("connect sqlite");
    hub_core::migrator().run(&pool).await.expect("migrate");

    let store: SharedStore = Arc::new(hub_core::store::SqliteStore::new(pool));
    let (bus, rx) = EventBus::new();
    let consumer_store = store.clone();
    let consumer = tokio::spawn(async move {
        EventBus::run(rx, consumer_store).await;
    });

    let app = hub_api::routes::router_with_id_auth(store.clone(), bus.clone(), None, id_auth)
        .layer(axum::middleware::from_fn(inject_connect_info));

    TestApp {
        app,
        store,
        bus,
        _db_dir: dir,
        _consumer: consumer,
    }
}

// ---- 用户 / 学生 seed ----

static USER_SEQ: AtomicU64 = AtomicU64::new(0);

/// 造一个指定角色、指定班级归属的用户（固定已知口令），入库并返回完整信息。
pub async fn seed_user(store: &SharedStore, role: &str, class_ids: Vec<String>) -> SeededUser {
    let n = USER_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!("u{n}_{role}");
    let password = "hs-pass-123".to_string();
    let user = User {
        id: hub_core::new_id("user"),
        name,
        password_hash: hash_password(&password).expect("hash"),
        role: Role::from_str(role).expect("valid role"),
        subjects: Vec::new(),
        class_ids,
    };
    store.create_user(&user).await.expect("create user");
    SeededUser { user, password }
}

/// 为已 seed 的用户签发 JWT。
pub fn bearer_token(u: &SeededUser) -> String {
    let secret = jwt_secret().expect("jwt secret");
    let claims = claims_for(
        &u.user.id,
        u.user.role.as_str(),
        u.user.subjects.clone(),
        u.user.class_ids.clone(),
    );
    create_token(&claims, &secret).expect("create token")
}

/// 造用户并登录，返回 JWT（快捷路径，不走 HTTP）。
pub async fn login_as(store: &SharedStore, role: &str, class_ids: Vec<String>) -> String {
    let seeded = seed_user(store, role, class_ids).await;
    bearer_token(&seeded)
}

/// 造一个学生档案（班级 + 年级），返回 `student_id`。
pub async fn seed_student(store: &SharedStore, class: &str, grade: u8) -> String {
    let id = hub_core::new_id("stu");
    let profile = StudentProfile {
        student_id: StudentId(id.clone()),
        class_id: if class.is_empty() {
            None
        } else {
            Some(class.to_string())
        },
        grade: Some(grade),
        ..Default::default()
    };
    store.save_profile(&profile).await.expect("save student");
    id
}

// ---- 请求 / 响应辅助 ----

pub fn post_json(uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("build request")
}

pub fn authed_get(token: &str, uri: &str) -> Request<Body> {
    Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("build request")
}

pub fn authed_post_json(token: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("build request")
}

pub fn authed_put_json(token: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(Method::PUT)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("build request")
}

pub fn authed_delete(token: &str, uri: &str) -> Request<Body> {
    Request::builder()
        .method(Method::DELETE)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("build request")
}

/// 用 `tower::ServiceExt::oneshot` 直接派发请求（不占端口）。
pub async fn call(app: &Router, req: Request<Body>) -> Response {
    app.clone().oneshot(req).await.expect("oneshot service")
}

/// 提取响应体为原始 JSON，并返回状态码。
pub async fn body_json(resp: Response) -> (axum::http::StatusCode, Value) {
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
        .await
        .expect("read body");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

/// 提取响应体为强类型，并返回状态码。空响应体按 `T: Default` 处理。
pub async fn body_typed<T: DeserializeOwned + Default>(
    resp: Response,
) -> (axum::http::StatusCode, T) {
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
        .await
        .expect("read body");
    let value = if bytes.is_empty() {
        T::default()
    } else {
        serde_json::from_slice(&bytes).expect("deserialize body")
    };
    (status, value)
}

// ---- 轮询/查询 ----

/// 某生已入库的成绩条数（用于确认事件已被消费者处理完毕）。
pub async fn score_count(store: &SharedStore, sid: &str, subject: &str) -> usize {
    let subj =
        hub_core::models::Subject::from_str(subject).unwrap_or(hub_core::models::Subject::Other);
    match store.get_profile(sid).await {
        Ok(Some(p)) => p.scores.get(&subj).map(|h| h.records.len()).unwrap_or(0),
        _ => 0,
    }
}

/// 当前库里 open 状态的预警数。
pub async fn open_warning_count(store: &SharedStore) -> usize {
    store
        .get_warnings(Some("Open"))
        .await
        .map(|w| w.len())
        .unwrap_or(0)
}
