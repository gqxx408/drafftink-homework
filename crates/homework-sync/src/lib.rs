//! # homework-sync —— 手机端 ↔ 电脑端 TCP 同步（S1+S2+S3+S4）
//!
//! 规格：`TCP同步协议实施提示词.md`。本 crate 已完成：
//!
//! - **S1** 协议层：`protocol` + 帧编解码 + `seq` 幂等 + `state_machine` 重连状态机
//! - **S2** 真 TCP 网络层：`server` + `client` + `auth`（Ed25519 签名挑战）+ `outbox`
//! - **S3** 服务发现：`discovery`（mDNS / 扫码 / 手动 三层兜底，统一到 `DiscoveryToken`）
//! - **S4** 移动端集成门面：`ffi`（`SyncManager` + `SyncStatus` + `SyncStatusCallback`，FFI 友好、零 uniffi/napi 依赖）
//!
//! ## 分层红线（规格 §2）
//!
//! - 只依赖 [`homework_ports::Transport`] **端口**，不依赖具体传输实现
//!   （TCP/WebSocket 可替换，业务代码一行不动——规格 §0 的演进路径）
//! - 事件体复用 [`hub_p2p_types::SignedEvent`]（轻量、零 sqlx/零 libp2p），**不新造一套**
//! - 预警判定唯一源不变：仍只走 `hub_core::warning_model`；本 crate 只传事件，
//!   **绝不自己算阈值**
//!
//! ## 模块
//!
//! | 模块 | 职责 |
//! |---|---|
//! | [`protocol`] | 消息枚举 + 帧编解码（4MB 上限、防粘包/半包）|
//! | [`seq`] | 单调 seq + 幂等判重 + 乱序缓冲 |
//! | [`state_machine`] | 客户端重连状态机 + 指数退避（不用 `is_connected()`）|
//! | [`auth`] | Ed25519 签名挑战 + nonce 一次性 + 配对表 |
//! | [`outbox`] | 写本地优先 + 按 id 重放 + 失败保留 |
//! | [`server`] | 电脑端 accept 循环 + 连接数上限 + 按 `teacher_id` 隔离推送 |
//! | [`client`] | 手机端 `SyncClient` 主循环：握手 → outbox 重放 → SyncReq → 心跳判活 |
//! | [`discovery`] | 服务发现（mDNS / 扫码 / 手动，三层兜底统一到 `DiscoveryToken`）|
//! | [`ffi`] | 移动端门面 `SyncManager` + `SyncStatus` + `SyncStatusCallback`（规格 §9）|

pub mod auth;
pub mod client;
pub mod discovery;
pub mod ffi;
pub mod outbox;
pub mod server;
pub mod protocol;
pub mod seq;
pub mod state_machine;

pub use auth::{
    ClientAuthenticator, HandshakeOutcome, ServerAuthenticator, AuthError, HANDSHAKE_TIMEOUT,
    NONCE_LEN,
};
pub use discovery::{
    DiscoveryError, DiscoveryMethod, DiscoveryToken, DiscoveredServer, MdnsTransport,
    NullMdnsTransport, SERVICE_TYPE, DISCOVERY_TOKEN_VERSION,
};
pub use client::{LocalSink, SyncClient};
pub use ffi::{SyncManager, SyncStatus, SyncStatusCallback};
pub use outbox::{EventSink, Outbox, OutboxItem, OutboxStore, ReplayReport, SyncError};
pub use server::{EventSource, SyncServer, DEFAULT_MAX_CONNECTIONS, HANDSHAKE_DEADLINE};
pub use protocol::{
    decode_msg, encode_msg, CodecError, EventPayload, FrameCodec, Msg, SyncEvent, MAX_FRAME,
    PROTOCOL_VERSION,
};
pub use seq::{OfferResult, SeqTracker};
pub use auth::PairingStore;
pub use state_machine::{
    apply_jitter, backoff, backoff_base, ClientStateMachine, ConnState, Ev, HEARTBEAT_ACK_TIMEOUT,
    HEARTBEAT_INTERVAL,
};
