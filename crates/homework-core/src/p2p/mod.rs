//! # P2P 同步层（无集中服务器场景的主线）
//!
//! 三件套：
//! - [`identity`]：本机长期 Ed25519 身份（`data/identity.key`），事件签名/验签；
//! - [`node`]：libp2p 节点（复用 hub-p2p），mDNS 局域网自动发现 + 按班级订阅；
//! - [`sync`]：事件构造/发送/接收、复合学号、幂等闸门、远端事件投影；
//! - [`outbox`]：通道 B——离线事件包（AP 隔离/断网兜底，经共享文件夹交换）。
//!
//! 复用的是 `drafftink-hub/school-hub/crates/hub-p2p` 那套资产：libp2p swarm、
//! gossipsub、Ed25519 签名事件、拜占庭测试。这里只补 homework 特有的部分——
//! **班级隔离**（`class-{班级key}` 主题）与**跨机器稳定的班级标识**。

pub mod discovery;
pub mod identity;
pub mod node;
pub mod outbox;
pub mod peers;
pub mod sync;
pub mod sync_source;

pub use discovery::{
    DiscoveryConfig, P2P_PORT, RESCAN_INTERVAL, run_discovery, probe_peer,
};
pub use identity::{TeacherIdentity, ensure_hub_secret};
pub use node::P2pNode;
pub use peers::PeerStore;
pub use sync::{
    ClassKey, P2pSync, class_key_of, grade_from_class_name, hub_student_id, load_class_keys,
    normalize_class_key, parse_wire_student_id, run_p2p_sync, wire_student_id,
};
pub use sync_source::DesktopEventSource;
