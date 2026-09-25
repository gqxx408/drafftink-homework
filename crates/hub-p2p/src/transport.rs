//! # 传输层：UDP/QUIC 优先 + TCP 回退 双栈
//!
//! 按环境变量 `HUB_TRANSPORT` 选择：
//! - `quic` → 纯 QUIC（纯 UDP 模式，用于验证 UDP 可用性）；
//! - `tcp` →   纯 TCP（防火墙封 UDP 时的降级模式）；
//! - `both` →  双栈 QUIC 优先、TCP 回退（**默认**）。
//!
//! ## 风险说明
//! 少数校园网会封掉 UDP。此时 `both` 模式 QUIC 连不上会**自动回退到 TCP**；
//! 若连 TCP 也不通（只留了 80/443），可用 `HUB_TRANSPORT=tcp` 显式降级。
//! 判断"到底走没走 UDP"：`NewListenAddr`/`ConnectionEstablished` 日志里看 multiaddr
//! 是否含 `quic-v1` 段。

use std::str::FromStr;
use std::time::Duration;

use libp2p::core::muxing::StreamMuxerBox;
use libp2p::core::transport::{Boxed, OrTransport};
use libp2p::core::upgrade::Version;
use libp2p::identity::Keypair;
use libp2p::{PeerId, Transport};

/// 统一输出的传输类型：`(PeerId, StreamMuxerBox)`。
pub type BoxedTransport = Boxed<(PeerId, StreamMuxerBox)>;

/// 传输栈构建错误。用 `Box<dyn Error + Send + Sync>` 而非 `anyhow::Error`，
/// 因为 `anyhow::Error` 故意不实现 `std::error::Error`，
/// 无法被 `SwarmBuilder::with_other_transport` 的 `TryIntoTransport` 接受。
pub type TransportResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// 传输模式：驱动 `build_transport` 与监听地址的选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMode {
    /// 纯 QUIC（UDP）。
    Quic,
    /// 纯 TCP（Noise + Yamux）。
    Tcp,
    /// 双栈：QUIC 优先，TCP 回退。
    Both,
}

impl TransportMode {
    /// 从环境变量 `HUB_TRANSPORT` 解析；缺省/未知值回退为 `Both`。
    pub fn from_env() -> Self {
        std::env::var("HUB_TRANSPORT")
            .map_err(|_| ())
            .and_then(|v| v.parse().map_err(|_| ()))
            .unwrap_or(TransportMode::Both)
    }
}

impl FromStr for TransportMode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "quic" => TransportMode::Quic,
            "tcp" => TransportMode::Tcp,
            _ => TransportMode::Both,
        })
    }
}

/// 构建单协议栈的 QUIC 传输（基于 UDP，自带 TLS1.3 + 多路复用，无需 upgrade）。
///
/// 注意：libp2p QUIC 要求身份密钥为 Ed25519（本项目身份即 Ed25519，满足）。
fn build_quic(keypair: &Keypair) -> TransportResult<BoxedTransport> {
    // libp2p-quic 的 `Config::new` 直接返回 Config（非常量构造，无 Err）。
    let config = libp2p::quic::Config::new(keypair);
    // QUIC 传输的产出是 `(PeerId, Connection)`，其 Connection 本身实现了
    // `StreamMuxer`，映射成统一的 `(PeerId, StreamMuxerBox)`。
    let transport = libp2p::quic::tokio::Transport::new(config)
        .map(|(peer, conn), _| (peer, StreamMuxerBox::new(conn)))
        .boxed();
    Ok(transport)
}

/// 构建 TCP 回退栈：TCP(nodelay) + Upgrade V1 + Noise 认证 + Yamux 多路复用 + 20s 超时。
fn build_tcp(keypair: &Keypair) -> TransportResult<BoxedTransport> {
    // Noise 的错误 `NoiseError` 实现 `std::error::Error`，可直接装箱。
    let noise = libp2p::noise::Config::new(keypair)
        .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
    let transport = libp2p::tcp::tokio::Transport::new(
        libp2p::tcp::Config::default().nodelay(true),
    )
    .upgrade(Version::V1)
    .authenticate(noise)
    .multiplex(libp2p::yamux::Config::default())
    // timeout 是 Transport trait 的扩展方法，须在 multiplex 组装出 Transmission 后调用。
    .timeout(Duration::from_secs(20))
    .map(|(peer, muxer), _| (peer, StreamMuxerBox::new(muxer)))
    .boxed();
    Ok(transport)
}

/// 组装传输栈：按模式组合 QUIC / TCP，输出统一为 `(PeerId, StreamMuxerBox)`。
pub fn build_transport(keypair: &Keypair, mode: TransportMode) -> TransportResult<BoxedTransport> {
    match mode {
        TransportMode::Quic => build_quic(keypair),
        TransportMode::Tcp => build_tcp(keypair),
        TransportMode::Both => {
            // QUIC 放前面 → OrTransport 优先尝试（优先 UDP）。
            let quic = build_quic(keypair)?;
            let tcp = build_tcp(keypair)?;
            // OrTransport 产出 `futures::future::Either<(..),(..)>`，两侧类型相同，
            // 手动 match 折叠回统一的 `(PeerId, StreamMuxerBox)`。
            let t = OrTransport::new(quic, tcp)
                .map(|out, _| match out {
                    futures::future::Either::Left((peer, mux)) => (peer, mux),
                    futures::future::Either::Right((peer, mux)) => (peer, mux),
                })
                .boxed();
            Ok(t)
        }
    }
}

/// 各模式对应的监听地址列表。
///
/// - QUIC：`/ip4/0.0.0.0/udp/{quic_port}/quic-v1`（端口 0 = 随机）
/// - TCP：`/ip4/0.0.0.0/tcp/{tcp_port}`
/// - 双栈：两者都监听。
///
/// ## 固定端口（TCP 扫描发现的前提）
/// 端口默认 0（由操作系统随机分配）。学校场景（homework）把发现从 mDNS 换成了自研
/// TCP 扫描：扫描只扫**发现端口**（4001，应用层握手），对端的 libp2p 端口从握手响应里
/// 学来并存进 peers.json。若 libp2p 端口每次重启都随机，`last_addr` 就是一次性的。
/// 因此支持 `HUB_P2P_TCP_PORT`（如 4002）固定 TCP 监听端口，重启后地址不变、秒级直连；
/// `HUB_P2P_QUIC_PORT` 同理（学校拦 UDP 时用不到）。
pub fn listen_addrs(mode: TransportMode) -> Vec<libp2p::Multiaddr> {
    // 环境变量优先；解析失败按 0（随机）处理，不 panic。
    let tcp_port: u16 = std::env::var("HUB_P2P_TCP_PORT")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    let quic_port: u16 = std::env::var("HUB_P2P_QUIC_PORT")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);

    let mut addrs = Vec::with_capacity(2);
    match mode {
        TransportMode::Quic => addrs.push(quic_addr(quic_port)),
        TransportMode::Tcp => addrs.push(tcp_addr(tcp_port)),
        TransportMode::Both => {
            addrs.push(quic_addr(quic_port));
            addrs.push(tcp_addr(tcp_port));
        }
    }
    addrs
}

/// `/ip4/0.0.0.0/tcp/{port}`。
fn tcp_addr(port: u16) -> libp2p::Multiaddr {
    format!("/ip4/0.0.0.0/tcp/{port}")
        .parse()
        .expect("静态 multiaddr")
}

/// `/ip4/0.0.0.0/udp/{port}/quic-v1`。
fn quic_addr(port: u16) -> libp2p::Multiaddr {
    format!("/ip4/0.0.0.0/udp/{port}/quic-v1")
        .parse()
        .expect("静态 multiaddr")
}

impl TransportMode {
    /// 是否使用 QUIC（判断某监听地址是否走 UDP 时辅助用）。
    pub fn uses_quic(&self) -> bool {
        matches!(self, TransportMode::Quic | TransportMode::Both)
    }

    /// 是否使用 TCP。
    pub fn uses_tcp(&self) -> bool {
        matches!(self, TransportMode::Tcp | TransportMode::Both)
    }
}