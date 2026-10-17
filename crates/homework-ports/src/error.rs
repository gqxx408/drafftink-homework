//! 稳定错误类型：跨 FFI 的错误**枚举**，不是错误信息字符串。
//!
//! 提示词 §5 明确要求「E 稳定枚举，不暴露 `anyhow` 格式」。原因是：
//! `anyhow::Error` 的 `Display` 是人读的散文（`"no such column: foo"`），
//! 把它塞进 Kotlin 的 `Exception` 或 ArkTS 的 `Error` 后，调用方只能整串匹配，
//! 英文原文一改就静默失效。所以这里用固定 tag + 可选人读说明：
//! - [`CoreError::code`] 是**稳定机器码**，双端各写 switch/case，可测试；
//! - [`CoreError::message`] 只给人看，**禁止**被程序逻辑依赖。

use std::fmt;

/// 跨 FFI 的稳定错误枚举。
///
/// ⚠️ 变体**只增不改**：删一个变体或改一个 `code()` 的字符串，
/// 等于让已发版的 Kotlin/ArkTS 侧 switch 落到 `unknown` 分支。
/// 新增语义请新增变体（`#[non_exhaustive]` 已开，两端必须带 default 分支）。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    /// 底层存储（SQLite）失败：建库、迁移、读写、事务。
    #[error("storage error: {0}")]
    Storage(String),

    /// 传输层失败：连不上、超时、对端断开、relay 不可达。
    #[error("transport error: {0}")]
    Transport(String),

    /// 实体不存在：班级/学生/作业/预警按 id 查不到。
    #[error("not found: {0}")]
    NotFound(String),

    /// 越权：`teacher_id` 与资源归属不符。
    ///
    /// 提示词 §6 硬红线：`teacher_id` 绝不来自前端，只能由 App 登录态注入；
    /// 这里是最后一道闸，错误信息**不得**回显资源归属细节（会泄露其他老师的班）。
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// 入参非法：空字符串、超长、越界、枚举 tag 不认识。
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// 违反唯一约束或并发冲突（`UNIQUE` 撞了、事务忙）。
    #[error("conflict: {0}")]
    Conflict(String),

    /// 任务被显式取消（对应 `cancel(job_id)`）。
    ///
    /// 提示词 §4：取消**不自动传播**，必须显式调 `cancel`；本变体就是那条路径的落点。
    #[error("cancelled: {0}")]
    Cancelled(String),

    /// 依赖的外部能力缺失或初始化失败（FFI 初始化、TLS 栈、时钟不可用）。
    ///
    /// 提示词 §2.3/§6：这类失败**不允许阻断启动**——应记 warn 并降级，
    /// 而不是把整个 Core 拉不起来。
    #[error("capability unavailable: {0}")]
    Unavailable(String),

    /// 内部一致性错误：不该发生，发生了就是 bug。
    #[error("internal error: {0}")]
    Internal(String),
}

impl CoreError {
    /// 稳定机器码。**双端 switch 的依据，字符串不可变更。**
    ///
    /// 约定用大写下划线（与错误枚举同名），新增变体时同步加一行。
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::Storage(_) => "STORAGE",
            CoreError::Transport(_) => "TRANSPORT",
            CoreError::NotFound(_) => "NOT_FOUND",
            CoreError::Forbidden(_) => "FORBIDDEN",
            CoreError::InvalidInput(_) => "INVALID_INPUT",
            CoreError::Conflict(_) => "CONFLICT",
            CoreError::Cancelled(_) => "CANCELLED",
            CoreError::Unavailable(_) => "UNAVAILABLE",
            CoreError::Internal(_) => "INTERNAL",
        }
    }

    /// 是否值得让调用方重试。
    ///
    /// 只对**瞬时**故障为真：存储忙、网络抖动。`NOT_FOUND` / `INVALID_INPUT`
    /// 重试一万次也是一样的结果，返回 true 会让上层做无意义的退避重试。
    pub fn is_retryable(&self) -> bool {
        matches!(self, CoreError::Storage(_) | CoreError::Transport(_))
    }

    /// 人读说明。**程序逻辑不得依赖此字符串**（见模块文档）。
    ///
    /// ⚠️ 它是 `to_string()`，**含 thiserror 的类型前缀**
    /// （`storage error: xxx`）。要拿**纯消息**（不含前缀）用 [`Self::detail`]——
    /// FFI 桥接层需要它：那一层的错误码是 `STORAGE` 风格，
    /// 若把带前缀的串整个搬过去，显示会变成 `STORAGE: storage error: xxx`
    /// （双重前缀，2026-10-05 实测）。
    pub fn message(&self) -> String {
        self.to_string()
    }

    /// 纯消息（**不含** `"<type> error: "` 前缀）。
    ///
    /// 与 [`Self::message`] 的区别只有前缀，但足以让跨层搬运出错 ——
    /// 所以单独提供，别让调用方去 `strip_prefix`（前缀里有空格，
    /// 变体名又是 snake_case，容易拼错）。
    pub fn detail(&self) -> &str {
        match self {
            CoreError::Storage(s)
            | CoreError::Transport(s)
            | CoreError::NotFound(s)
            | CoreError::Forbidden(s)
            | CoreError::InvalidInput(s)
            | CoreError::Conflict(s)
            | CoreError::Cancelled(s)
            | CoreError::Unavailable(s)
            | CoreError::Internal(s) => s,
            // `#[non_exhaustive]`：新变体落到这里，语义仍是「未知」。
            #[allow(unreachable_patterns)]
            _ => "未知错误",
        }
    }
}

/// 本 crate 的惯用返回类型。
pub type CoreResult<T> = Result<T, CoreError>;

/// 把「日志脱敏」这条红线落到类型上：给 `Display` 用的包装，
/// 密钥类字段用 `Secret<T>` 包起来，`Debug`/`Display` 只吐 `***`。
///
/// 提示词 §6：「密钥不进日志、错误、崩溃报告、`CoreError` 的 display」。
/// 靠 code review 守不住，所以做成一个**必须显式解包才能拿到明文**的类型。
#[derive(Clone, PartialEq, Eq)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(v: T) -> Self {
        Secret(v)
    }
    /// 显式解包。调用点应当极少，且必须在真正要用的地方（如签名）才调。
    pub fn expose(&self) -> &T {
        &self.0
    }
}

/// 无论里面是什么，`Debug`/`Display` 永远只给 `***`。
impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}
impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_stable() {
        // 双端 switch 靠 code()，重复即歧义。这组断言把「加变体忘加 code」变红。
        let all = [
            CoreError::Storage(String::new()),
            CoreError::Transport(String::new()),
            CoreError::NotFound(String::new()),
            CoreError::Forbidden(String::new()),
            CoreError::InvalidInput(String::new()),
            CoreError::Conflict(String::new()),
            CoreError::Cancelled(String::new()),
            CoreError::Unavailable(String::new()),
            CoreError::Internal(String::new()),
        ];
        let mut codes: Vec<&str> = all.iter().map(|e| e.code()).collect();
        codes.sort_unstable();
        let n = codes.len();
        codes.dedup();
        assert_eq!(n, codes.len(), "错误码重复：{codes:?}");
    }

    #[test]
    fn retryable_only_for_transient() {
        assert!(CoreError::Storage("database is locked".into()).is_retryable());
        assert!(CoreError::Transport("timeout".into()).is_retryable());
        // 确定性失败重试无意义
        assert!(!CoreError::NotFound("class 9".into()).is_retryable());
        assert!(!CoreError::InvalidInput("empty title".into()).is_retryable());
        assert!(!CoreError::Forbidden("other teacher".into()).is_retryable());
    }

    #[test]
    fn secret_never_leaks_in_debug_or_display() {
        let s = Secret::new("hunter2-private-key".to_string());
        assert_eq!(format!("{s:?}"), "***");
        assert_eq!(format!("{s}"), "***");
        // 但确实能显式取到——否则没法拿去签名
        assert_eq!(s.expose(), "hunter2-private-key");
    }
}
