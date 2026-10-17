//! 统一错误类型 HubError（基于 thiserror），供 hub-core 各模块及 hub-api 映射 HTTP 状态码使用。

/// hub-core 的统一错误类型。
#[derive(Debug, thiserror::Error)]
pub enum HubError {
    /// 数据库错误。**只在 `sqlx` feature 下存在**——
    /// 关掉它时本 crate 无 sqlx 依赖（见 lib.rs 的 feature 说明）。
    #[cfg(feature = "sqlx")]
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),

    /// 数据库错误的字符串形态：让**不链 sqlx** 的消费方（如移动端判定层）
    /// 也能把 DB 错误传上来，而不必在错误类型里嵌一个 sqlx 依赖。
    #[cfg(not(feature = "sqlx"))]
    #[error("database error: {0}")]
    Db(String),

    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("resource not found: {0}")]
    NotFound(String),

    #[error("permission denied")]
    PermissionDenied,

    #[error("authentication failed")]
    Unauthorized,

    #[error("{0}")]
    Auth(String),

    #[error("{0}")]
    Msg(String),
}

impl HubError {
    /// 便捷构造“无效输入”错误。
    pub fn invalid(msg: impl Into<String>) -> Self {
        HubError::InvalidInput(msg.into())
    }
}

/// 便捷 Result 别名。
pub type Result<T, E = HubError> = std::result::Result<T, E>;