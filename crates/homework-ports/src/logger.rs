//! 日志端口。
//!
//! 提示词 §6 的脱敏红线在这里落成类型：日志入口只接受**已脱敏**的结构化字段，
//! 想要打「原始值」必须先显式调 [`Redacted::expose`]，那个调用点会被 review 看见。
//!
//! 另外 §6 要求「初始化失败不阻启动」——所以 `Logger` 的任何方法都返回 `()`，
//! 绝不返回 `Result`：一个日志后端挂了不该让业务跟着失败。

use std::sync::Arc;

/// 日志级别。与 `tracing` 的级别语义对齐，但端口层不依赖 `tracing`
/// （移动端接 `hilog` / `android_logger`，桌面接 `tracing-subscriber`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    /// 稳定字面量（双端日志聚合按这个分组）。
    pub fn as_str(&self) -> &'static str {
        match self {
            LogLevel::Trace => "TRACE",
            LogLevel::Debug => "DEBUG",
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

/// 需要脱敏的值。
///
/// §6：「DB 绑定值、token、手机号、P2P 信令进 DEBUG 层」——
/// 但 DEBUG 日志常被上传到崩溃平台，所以即使是 DEBUG 级，
/// 这几类值也不该以明文出现。包一层，`Debug` 永远吐掩码。
#[derive(Clone, PartialEq, Eq)]
pub struct Redacted<T> {
    value: T,
    /// 掩码里保留的尾部字符数（便于对账「是不是同一个 key」而不泄露全文）。
    keep_tail: usize,
}

impl<T> Redacted<T> {
    pub fn new(value: T) -> Self {
        Self { value, keep_tail: 0 }
    }
    /// 保留尾部 n 个字符（其余打星号）。用于 peer id 这类「需要能对上号」的值。
    pub fn keep_tail(value: T, keep_tail: usize) -> Self {
        Self { value, keep_tail }
    }
    /// 显式取明文。**每个调用点都该被 review 盯住。**
    pub fn expose(&self) -> &T {
        &self.value
    }
}

impl<T: AsRef<str>> std::fmt::Display for Redacted<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.value.as_ref();
        let chars: Vec<char> = s.chars().collect();
        if self.keep_tail == 0 || chars.len() <= self.keep_tail {
            return f.write_str("***");
        }
        for _ in 0..(chars.len() - self.keep_tail) {
            f.write_str("*")?;
        }
        f.write_str(&chars[chars.len() - self.keep_tail..].iter().collect::<String>())
    }
}

impl<T> std::fmt::Debug for Redacted<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Redacted(***)")
    }
}

/// 一条结构化日志。
#[derive(Debug, Clone, PartialEq)]
pub struct LogRecord {
    pub level: LogLevel,
    /// 领域标签，如 `"warning"` / `"storage"` / `"p2p"`。
    pub domain: &'static str,
    pub message: String,
    /// 任务 id（异步操作的可追踪性），无则 `None`。
    pub job_id: Option<String>,
}

pub type SharedLogger = Arc<dyn Logger>;

/// 日志端口。**所有方法返回 `()`**：日志后端失败不得影响业务（§6）。
pub trait Logger: Send + Sync {
    fn log(&self, rec: LogRecord);
    /// 是否启用该级别。用于避免为一条会被丢弃的日志做昂贵的字符串格式化。
    fn enabled(&self, level: LogLevel) -> bool {
        let _ = level;
        true
    }
}

/// 丢弃全部日志（测试与未初始化时用）。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopLogger;

impl Logger for NoopLogger {
    fn log(&self, _rec: LogRecord) {}
}

/// 收集到内存里的日志，供测试断言「该脱敏的确实脱敏了」。
#[derive(Debug, Default)]
pub struct CapturingLogger {
    pub records: std::sync::Mutex<Vec<LogRecord>>,
}

impl Logger for CapturingLogger {
    fn log(&self, rec: LogRecord) {
        if let Ok(mut g) = self.records.lock() {
            g.push(rec);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_hides_everything_by_default() {
        let r = Redacted::new("0123456789abcdef".to_string());
        assert_eq!(format!("{r}"), "***");
        assert_eq!(format!("{r:?}"), "Redacted(***)");
        // 明文确实还在，能显式取到（签名等场景要真值）
        assert_eq!(r.expose(), "0123456789abcdef");
    }

    #[test]
    fn keep_tail_allows_correlation_without_leak() {
        let r = Redacted::keep_tail("12D3K4peerXYZ".to_string(), 7);
        let s = format!("{r}");
        // 保留尾部 7 字符 = "peerXYZ"，头部 6 字符被打码
        assert!(s.ends_with("peerXYZ"), "尾部应保留便于对账：{s}");
        assert!(s.starts_with("******"), "头部必须打码：{s}");
        assert!(!s.contains("12D3K4"), "头部明文不得出现：{s}");
    }

    #[test]
    fn keep_tail_longer_than_value_falls_back_to_full_mask() {
        let r = Redacted::keep_tail("abc".to_string(), 10);
        assert_eq!(format!("{r}"), "***");
    }

    #[test]
    fn levels_are_ordered_for_threshold_filtering() {
        assert!(LogLevel::Error > LogLevel::Warn);
        assert!(LogLevel::Trace < LogLevel::Debug);
        assert_eq!(LogLevel::Info.as_str(), "INFO");
    }

    #[test]
    fn capturing_logger_records() {
        let l = CapturingLogger::default();
        l.log(LogRecord {
            level: LogLevel::Warn,
            domain: "warning",
            message: "缺交阈值命中".into(),
            job_id: Some("job-1".into()),
        });
        let g = l.records.lock().unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].domain, "warning");
        assert_eq!(g[0].job_id.as_deref(), Some("job-1"));
    }
}
