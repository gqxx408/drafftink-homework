//! # Transport 端口 —— 同步链路的抽象
//!
//! 规格（`TCP同步协议实施提示词.md` §2）要求的分层红线：
//! `homework-sync` **不依赖**具体传输实现（TCP/WebSocket/…），只依赖这个端口。
//! 桌面端复用同一份 `homework-sync`，Android/鸿蒙通过 FFI 调用。
//!
//! ## ⚠️ 本 crate **不引 tokio**（故意的）
//!
//! `homework-ports` 是 FFI 边界 crate，被 Android（uniffi）与鸿蒙（napi）共用。
//! 在这里挂 `tokio` 会把它胖进每一端的 `.so`，且违背本 crate 的红线
//! 「不得做 I/O」。所以端口签名只用 `std`：
//! - 异步用 `std::future::Future`（rustc ≥1.75 的 RPITIT，工具链是 1.99）
//! - **不给** `Stream` 绑 `AsyncRead`/`AsyncWrite`/`split` —— 那些是消费侧的
//!   需求，由 `homework-sync` 在自己的 `where` 子句里加（见其文档）。
//!   这样端口保持零框架依赖，换传输层时也不用改 ports。
//!
//! ## S1 范围说明
//!
//! 本阶段「不写网络代码」，这个端口**尚未被 `homework-sync` 使用**；
//! 它先落在这里占位，S2 接 TCP 实现时连同约束一起补全。

use std::future::Future;

/// 传输层端口：把「怎么连」与「同步什么」分开。
///
/// 实现方负责：建连、读写帧、超时、关闭。`homework-sync` 只负责
/// 消息语义、seq 幂等、重连状态机。
pub trait Transport {
    /// 建连后得到的流。
    ///
    /// 只约束 `Send`（要跨 task/线程用）。可读可写、能否拆两半
    /// （规格 §4.2 的「同时等心跳 Ack 与读帧」需要拆）由**实现方**保证，
    /// 消费侧按需加 `where` 约束。
    type Stream: Send;

    /// 连接到 `addr`（如 `"192.168.1.5:49152"`）。
    ///
    /// 失败不 panic：返回 `Err` 让上层走重连状态机。
    ///
    /// 返回 `impl Future + Send`：**建连 future 必须可跨线程**（S4 的
    /// `SyncManager` 要把 `client.run()` spawn 到多线 tokio runtime 上跑，
    /// 否则 future 不 Send 编译不过）。具体实现（`TcpTransport`）的 future 本就是 Send。
    fn connect(addr: &str) -> impl Future<Output = Result<Self::Stream, TransportError>> + Send;
}

/// 传输层错误。
///
/// 刻意与 [`crate::error::CoreError`] 分开：这一层只表达「连不上/读写失败」，
/// 由 `homework-sync` 决定它是致命（不重试）还是可重试。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    /// 地址无法解析（格式错、DNS 失败）。
    #[error("invalid address: {0}")]
    BadAddress(String),

    /// 主动连接失败（对端不在、拒绝、超时）。
    #[error("connect failed: {0}")]
    ConnectFailed(String),

    /// 连接后读写失败（对端崩溃、网络切换）。
    #[error("io error: {0}")]
    Io(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::{Context, Poll};

    /// 迷你 executor：只为「不引 tokio 也能测端口」。
    ///
    /// 被测 future 不碰真实 I/O（立即 Ready），所以 yield 循环不会空转。
    fn block_on<F: Future>(fut: F) -> F::Output {
        // `Waker::noop()` 是标准库自带的（rustc ≥1.85，工具链 1.99）——
        // 别自己 impl Wake，clippy 的 manual_noop_waker 会拦。
        let mut cx = Context::from_waker(std::task::Waker::noop());
        let mut fut = Box::pin(fut);
        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(v) => return v,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    /// 端口可被实现，且签名不依赖任何具体运行时（编译期即验证）。
    struct DummyTransport;

    impl Transport for DummyTransport {
        type Stream = Vec<u8>;

        async fn connect(_addr: &str) -> Result<Self::Stream, TransportError> {
            Ok(vec![1, 2, 3])
        }
    }

    #[test]
    fn port_is_implementable_without_tokio() {
        let s = block_on(DummyTransport::connect("127.0.0.1:1")).unwrap();
        assert_eq!(s, vec![1, 2, 3]);
    }

    #[test]
    fn transport_error_display_is_stable() {
        assert_eq!(
            TransportError::BadAddress("x".into()).to_string(),
            "invalid address: x"
        );
        assert_eq!(
            TransportError::ConnectFailed("refused".into()).to_string(),
            "connect failed: refused"
        );
    }
}
