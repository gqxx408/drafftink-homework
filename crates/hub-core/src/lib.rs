//! # hub-core
//!
//! 校本教学套件的**数据核心**，提供跨组件共享的：
//! - 领域数据模型（`models`）
//! - 异步事件总线（`event_bus`）
//! - 数据库存储层（`store`，基于 SQLite，**需 `sqlx` feature**）
//! - 动态预警规则引擎（`rules`）
//! - JWT 鉴权与密码哈希（`auth`）
//! - 统一错误类型（`error`）
//! - 预警数学（`warning_model`，**唯一判定源**）
//!
//! ## 为什么 `store` 是 feature（2026-10-03，提示词跨平台 FFI 改造）
//!
//! `warning_model` 是全项目**唯一**的预警判定源，它**完全不需要数据库**。
//! 但若sqlx 是硬依赖，它会把 SQLite 拖进移动端——而移动端用 rusqlite，
//! 两个 `libsqlite3-sys` 都要链接符号 `sqlite3`，同一二进制不能共存。
//! 结果就是「移动端拿不到这份判定，只能抄一份」= 双判定源。
//!
//! 所以把 sqlx 收到 `sqlx` feature 后面：
//! - 桌面 / hub-api / hub-p2p：默认开默认feature，要中枢库；
//! - `homework-domain`（移动端判定）：`default-features = false`，只拿纯数学。
pub mod auth;
pub mod error;
pub mod event_bus;
pub mod logging;
pub mod models;
pub mod rules;
pub mod trace;
pub mod warning_model;

/// 存储抽象 trait（**零 sqlx 依赖**，移动端也可用）。
pub mod store;

/// SQLite 中枢存储实现（`SqliteStore`）。关掉 `sqlx` feature 时本模块不存在。
#[cfg(feature = "sqlx")]
pub mod sqlite_store;

pub use auth::{UserClaims, hash_password, jwt_secret, verify_password};
#[cfg(feature = "jwt")]
pub use auth::{
    claims_from_token_unverified, create_token, verify_and_extract_claims, verify_token,
};
pub use error::{HubError, Result};
pub use event_bus::EventBus;
pub use logging::{audit_log, init_logging, shutdown_logging, spawn_log_maintenance};
pub use models::*;
pub use rules::{Logic, RuleCondition, WarningRule};
pub use trace::{TraceId, current_trace_id, trace_from_event};

pub use store::Store;
#[cfg(feature = "sqlx")]
pub use store::SharedStore;

#[cfg(feature = "sqlx")]
pub use sqlite_store::SqliteStore;

/// 数据库迁移器（嵌入 `migrations/` 下的 SQL，编译期生效）。
#[cfg(feature = "sqlx")]
pub fn migrator() -> sqlx::migrate::Migrator {
    sqlx::migrate!("./migrations")
}

/// 生成简单时间戳序号 id（跨模块复用）。
pub fn new_id(prefix: &str) -> String {
    self::rules::gen_id(prefix)
}