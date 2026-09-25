//! # hub-core
//!
//! 校本教学套件的**数据核心**，提供跨组件共享的：
//! - 领域数据模型（`models`）
//! - 异步事件总线（`event_bus`）
//! - 数据库存储层（`store`，基于 SQLite）
//! - 动态预警规则引擎（`rules`）
//! - JWT 鉴权与密码哈希（`auth`）
//! - 统一错误类型（`error`）
pub mod auth;
pub mod error;
pub mod event_bus;
pub mod logging;
pub mod models;
pub mod rules;
pub mod store;
pub mod trace;
pub mod warning_model;

pub use auth::{
    UserClaims, claims_from_token_unverified, create_token, hash_password, jwt_secret,
    verify_and_extract_claims, verify_password, verify_token,
};
pub use error::{HubError, Result};
pub use event_bus::EventBus;
pub use logging::{audit_log, init_logging, shutdown_logging, spawn_log_maintenance};
pub use models::*;
pub use rules::{Logic, RuleCondition, WarningRule};
pub use store::{SharedStore, SqliteStore, Store};
pub use trace::{TraceId, current_trace_id, trace_from_event};

/// 数据库迁移器（嵌入 `migrations/` 下的 SQL，编译期生效）。
pub fn migrator() -> sqlx::migrate::Migrator {
    sqlx::migrate!("./migrations")
}

/// 生成简单时间戳序号 id（跨模块复用）。
pub fn new_id(prefix: &str) -> String {
    self::rules::gen_id(prefix)
}