//! 统一错误类型 HubError（基于 thiserror），供 hub-core 各模块及 hub-api 映射 HTTP 状态码使用。

/// hub-core 的统一错误类型。
#[derive(Debug, thiserror::Error)]
pub enum HubError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),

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