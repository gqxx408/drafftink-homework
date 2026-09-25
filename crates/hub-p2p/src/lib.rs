//! # hub-p2p：校本教学套件的 P2P 同步层
//!
//! 把 school-hub 从中心化 C/S 改造为基于 libp2p 的 P2P 架构。学校没有集中服务器，
//! 每台老师电脑是一个节点，事件（成绩/缺交/白板）按 **append-only** 在节点间同步。
//!
//! ## 传输
//! `UDP/QUIC 优先 + TCP 回退` 双栈，环境变量 `HUB_TRANSPORT` 切换
//! (`quic`/`tcp`/`both`，默认 `both`)；TCP/QUIC 监听端口可用 `HUB_P2P_TCP_PORT` /
//! `HUB_P2P_QUIC_PORT` 固定（默认随机）。详见 [`transport`]。
//!
//! ## 发现层
//! mDNS（UDP 5353 组播）在不少校园网会被防火墙拦截，因此 mDNS 做成 `Toggle`
//! 可运行时关闭；学校场景（homework）用自研 TCP 扫描发现（扫描 + 应用层握手 +
//! TOFU 信任列表），见 homework 侧 `p2p::discovery`。
//!
//! ## 事件签名（必须保留）
//! QUIC 自带加密、mDNS 基于 UDP，但 **链路加密 ≠ 身份认证**，事件端到端 Ed25519 签名
//! 不可省略。详见 [`signed_event`]。

pub mod behaviour;
pub mod error;
pub mod node;
pub mod signed_event;
pub mod transport;

pub use behaviour::{
    HubBehaviour, MAX_TRANSMIT_SIZE, TOPIC_ACKS, TOPIC_CLASS_PREFIX, TOPIC_GRADES, TOPIC_NOTES,
    TOPIC_PRESENCE, TOPIC_WHITEBOARD, class_notes_topic, class_topic,
};
pub use node::{HubNode, NodeParams, NodeReq, TopicResolver, TrustedPeers};
pub use signed_event::{EventPayload, SignedEvent};
pub use transport::{BoxedTransport, TransportMode, build_transport, listen_addrs};