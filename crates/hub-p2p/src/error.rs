//! 统一的错误类型（一致使用 `anyhow::Error`，便于在异步事件循环里 `?`）。

/// hub-p2p 的统一错误类型。
pub type Result<T> = anyhow::Result<T>;