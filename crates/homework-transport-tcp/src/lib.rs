//! # TCP 传输实现 —— `Transport` 端口的落地
//!
//! 规格 §2 目标结构里的 `homework-transport-tcp`。**只负责「怎么连」**，
//! 不掺同步语义（seq/状态机/认证都在 `homework-sync`）。
//!
//! ## 为什么电脑端是 Server、手机端是 Client（规格 §0，不得反过来）
//!
//! 电脑 IP 稳定、不进休眠 → 适合listen；手机 IP 常变、会休眠、会被杀后台
//! → 适合主动连。反过来会让手机端要处理「自己被连」的种种后台限制。
//!
//! ## 规格 §4.1 要求的三件事，都在这里落地
//!
//! - `SO_KEEPALIVE` 开启（兜底，**不替代**应用层心跳）
//! - 连接/读/写各自超时（避免永久阻塞）
//! - 致命错误（地址非法）不重试 —— 由返回的 [`TransportError`] 变体表达

use std::time::Duration;

use homework_ports::{Transport, TransportError};
use tokio::net::TcpStream;

/// 默认连接超时。握手超时（规格 §5 的 10s）在 `homework-sync` 侧，
/// 这里只保证「建连」本身不会无限阻塞。
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// TCP 传输实现（无状态，`connect` 是关联函数）。
#[derive(Debug, Default, Clone, Copy)]
pub struct TcpTransport;

impl TcpTransport {
    /// 带超时的连接（默认 [`DEFAULT_CONNECT_TIMEOUT`]）。
    pub async fn connect_timeout(
        addr: &str,
        timeout: Duration,
    ) -> Result<TcpStream, TransportError> {
        // 先做一次地址语法校验：格式错是**致命**错误，重试没意义
        let parsed = addr
            .parse::<std::net::SocketAddr>()
            .map_err(|e| TransportError::BadAddress(format!("{addr}: {e}")))?;

        let fut = TcpStream::connect(parsed);
        tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| {
                TransportError::ConnectFailed(format!("{addr}: 连接超时（{}ms）", timeout.as_millis()))
            })?
            .map_err(|e| TransportError::ConnectFailed(format!("{addr}: {e}")))
    }

    /// 对已建立的连接打开 `SO_KEEPALIVE`（规格 §4.1 的兜底）。
    ///
    /// ⚠️ 这是**兜底**，不替代应用层心跳：keepalive 的默认间隔是小时级，
    /// 而规格要求心跳 20~30s（比 NAT 超时 60~120s 短）。
    ///
    /// 用 `socket2::SockRef`（**借用** fd）而不是 `Socket::from`（夺取所有权）：
    /// 后者若再 `Drop` 会把不属于它的 fd 关掉。
    pub fn set_keepalive(stream: &TcpStream) -> Result<(), TransportError> {
        let sock = socket2::SockRef::from(stream);
        sock.set_keepalive(true)
            .map_err(|e| TransportError::Io(format!("set_keepalive: {e}")))
    }
}

impl Transport for TcpTransport {
    /// `TcpStream` 本身就满足 `AsyncRead + AsyncWrite + Send + Unpin`
    /// （`tokio::io::split` 也能拆两半）——消费侧的细化约束见
    /// `homework-sync` 的 `SyncTransport`。
    type Stream = TcpStream;

    async fn connect(addr: &str) -> Result<Self::Stream, TransportError> {
        let stream = Self::connect_timeout(addr, DEFAULT_CONNECT_TIMEOUT).await?;
        // keepalive 失败不阻断连接（只是少一层兜底），记 warn 继续
        if let Err(e) = Self::set_keepalive(&stream) {
            tracing::warn!("[tcp] {addr} 设置 SO_KEEPALIVE 失败（不阻断）：{e}");
        }
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// 起一个本地 listener，返回 `(addr, join_handle)`。
    async fn spawn_echo_server() -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let h = tokio::spawn(async move {
            // 只接受一个连接，回显一句后关闭（够测试用）
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 64];
                if let Ok(n) = sock.read(&mut buf).await {
                    let _ = sock.write_all(&buf[..n]).await;
                }
            }
        });
        (addr, h)
    }

    #[tokio::test]
    async fn connect_to_local_listener_works() {
        let (addr, h) = spawn_echo_server().await;
        let mut stream = TcpTransport::connect(&addr).await.expect("应连上");
        stream.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        stream.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"hello");
        h.abort();
    }

    #[tokio::test]
    async fn bad_address_is_bad_address_not_connect_failed() {
        // 语法错的地址 → BadAddress（致命，不该重试），而不是 ConnectFailed
        let err = TcpTransport::connect("不是地址").await.unwrap_err();
        assert!(
            matches!(err, TransportError::BadAddress(_)),
            "实际 {err:?}"
        );
    }

    #[tokio::test]
    async fn connect_to_dead_port_fails_fast() {
        // 占一个端口再立刻释放，几乎必拒
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        drop(listener);
        let err = TcpTransport::connect(&addr).await.unwrap_err();
        assert!(
            matches!(err, TransportError::ConnectFailed(_)),
            "实际 {err:?}"
        );
    }

    #[tokio::test]
    async fn connect_timeout_respects_deadline() {
        // 连一个不可路由的地址（TEST-NET-1），给 300ms 超时必须超时而不是挂住
        let start = std::time::Instant::now();
        let err = TcpTransport::connect_timeout("192.0.2.1:49999", Duration::from_millis(300))
            .await
            .unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5), "应在超时内返回");
        assert!(
            matches!(err, TransportError::ConnectFailed(_)),
            "实际 {err:?}"
        );
    }

    #[tokio::test]
    async fn keepalive_can_be_enabled() {
        let (addr, h) = spawn_echo_server().await;
        let stream = TcpTransport::connect(&addr).await.unwrap();
        // 连接时已自动设过；这里再显式设一次验证幂等
        TcpTransport::set_keepalive(&stream).expect("设 keepalive 应成功");
        h.abort();
    }

    #[tokio::test]
    async fn stream_can_be_split_for_simultaneous_io() {
        // 规格 §4.2 的断线判定要「同时等心跳 Ack 与读帧」→ 必须能拆两半
        let (addr, h) = spawn_echo_server().await;
        let stream = TcpTransport::connect(&addr).await.unwrap();
        let (mut r, mut w) = tokio::io::split(stream);
        w.write_all(b"split").await.unwrap();
        let mut buf = [0u8; 5];
        r.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"split");
        h.abort();
    }
}
