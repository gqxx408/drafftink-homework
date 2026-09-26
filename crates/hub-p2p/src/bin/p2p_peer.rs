//! # p2p_peer：headless peer（无 UI 节点，同机双进程 e2e 测试入口）
//!
//! 桌面端是 egui GUI，headless 场景（CI/容器/无显示器）跑不了。本 bin 复用
//! `hub-p2p` + `hub-core` + 本地 SQLite（hub.db），**完全不启动 egui**：
//! 同一台机器起两个进程即模拟两台老师电脑，秒级验证 P2P 双通道
//! （通道 A：TCP 范围扫描发现 + gossipsub 在线同步；通道 B：离线事件包目录交换）。
//!
//! ## 启动后做四件事
//! 1. 初始化 `DATA_DIR`（hub.db、identity.key、peers.json、pending_peers.json、
//!    config.json、**ctrl_port**——控制 API 实际端口写在这里，测试脚本读取它，不写死）；
//! 2. 起 libp2p node：**纯 TCP**（Noise + Yamux，端口随机），mDNS（UDP 组播）彻底关闭；
//!    发现层为自研 **TCP 范围扫描握手**（[`P2P_PORT_RANGE`]，`bind_first_available`
//!    挑第一个可用端口——同机多实例不冲突），全程 TCP 单播；
//! 3. 按 `CLASS_TOPICS`（如 `class-3`，逗号分隔）订阅对应 gossipsub 班级主题；
//! 4. 暴露控制 HTTP API（[`CTRL_PORT_RANGE`] 自选端口，**测试专用**，生产不启用）。
//!
//! ## 环境变量
//! | 变量 | 说明 |
//! |------|------|
//! | `PEER_NAME` | 显示名（张老师/李老师） |
//! | `CLASS_TOPICS` | 订阅的班级键（逗号分隔） |
//! | `DATA_DIR` | 数据目录（测试用 tempdir） |
//! | `SYNC_FOLDER` | 通道 B 共享目录（不设则通道 B 关闭） |
//! | `P2P_DISABLE_TCP` | `=1` 时禁用 TCP 发现/连接，强制走通道 B（场景 7 用） |
//! | `RUST_LOG` | 日志级别（测试时 `info`） |
//!
//! ## 控制 API（测试专用）
//! | 方法 | 路径 | 作用 |
//! |------|------|------|
//! | GET  | `/health` | 存活探针（返回本机身份，测试轮询它判断就绪并互相 /trust） |
//! | POST | `/inject` | 构造并双通道广播 SignedEvent（复合键 + exam_type） |
//! | POST | `/inject_forged` | 构造"伪造签名 / 陌生作者"事件包，只走通道 B（拜占庭场景） |
//! | GET  | `/peers` | 已发现/已连接 peer 列表 |
//! | GET  | `/events` | 本地已应用事件列表（含 event_id，幂等表快照） |
//! | GET  | `/warnings` | 本地 hub-core（warning_model）算出的预警 |
//! | POST | `/trust` | 把 node_id+pubkey 写入信任列表（跳过 TOFU 弹窗，仅测试用） |
//! | POST | `/subscribe` | 运行时补订阅一个班级键（测试班级隔离用） |
//! | POST | `/sync_now` | 立即执行一次通道 B（导出 outbox → 共享 inbox + 导入 inbox） |
//!
//! ## 与桌面端的复用约束（不得违反）
//! - 学生标识：一律 `hw-{班级键}-{学号}` 复合键（与桌面端 `wire_student_id` 同格式），**禁止裸学号**；
//! - 预警判定：全部走 `hub-core` 事件总线 → `warning_model`，**没有第二套阈值**；
//! - 事件必须带 `exam_type`（wire 上是 `work_type` 字段，同一信息的传输名）；
//! - 传输加密：libp2p **Noise**（TCP），不引入 SSH；
//! - 与桌面端共用同一套 `SignedEvent` 格式、`event_id` 主键幂等闸门（hub.db 的
//!   `signed_events` 表，与桌面 hw.db 的 `p2p_seen_events` 语义一致：主键去重 +
//!   INSERT OR NOTHING）、peers.json 信任列表格式（`last_addr` 记录**实际端口**，
//!   重启后直连仍有效）。
//!
//! ## 为什么不用桌面端的 `p2p::discovery`
//! 桌面端一台机器只跑一个实例，固定握手端口 4001 即可；headless 同机要起**多个
//! 实例**，固定端口必然冲突——所以这里用端口**范围**（[`P2P_PORT_RANGE`]）。
//! 握手协议（HELLO/HELLO_ACK JSON 行、proto 版本、公钥自洽校验）与桌面端一致。

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use futures::StreamExt;
use hub_core::store::{SharedStore, SqliteStore};
use hub_p2p::{
    EventPayload, HubNode, NodeParams, NodeReq, SignedEvent, TopicResolver, TransportMode,
    TOPIC_ACKS, TOPIC_GRADES, TOPIC_NOTES, TOPIC_PRESENCE, TOPIC_WHITEBOARD, TrustedPeers,
    class_topic,
};
use libp2p::multiaddr::Protocol;
use libp2p::Multiaddr;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio::time::timeout;

fn main() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async_main())
}

async fn async_main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // ── 环境变量 ──
    let display_name = env_or("PEER_NAME", "老师");
    let data_dir = PathBuf::from(env_or("DATA_DIR", "./data"));
    let sync_folder = env_opt("SYNC_FOLDER");
    let disable_tcp = env_or("P2P_DISABLE_TCP", "0").trim() == "1";
    let class_keys: Vec<String> = env_or("CLASS_TOPICS", "")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("建数据目录失败：{}", data_dir.display()))?;

    // ── 1. 身份：DATA_DIR/identity.key（与桌面端同一格式：protobuf Ed25519 的 hex）──
    let keypair = load_or_create_identity(&data_dir)?;
    let peer_id = keypair.public().to_peer_id().to_string();
    let pubkey_hex = hex::encode(keypair.public().encode_protobuf());
    tracing::info!(peer = %peer_id, name = %display_name, "headless peer 身份就绪");

    // ── 2. 本地 SQLite：DATA_DIR/hub.db（hub-core 迁移自动跑）──
    let db_path = data_dir.join("hub.db");
    let db_url = format!("sqlite://{}", db_path.to_string_lossy().replace('\\', "/"));
    let store: SharedStore = Arc::new(SqliteStore::connect(&format!("{db_url}?mode=rwc")).await?);

    // ── 3. 信任列表（peers.json，与桌面端同一格式）+ 信任闸门 ──
    let roster = Arc::new(PeerRoster::open(&data_dir));
    let gate: TrustedPeers = Arc::new(RwLock::new(roster.trusted_peer_ids()));

    // ── 4. libp2p node：纯 TCP（Noise），mDNS 关闭，按班级订阅 ──
    let known_keys = Arc::new(RwLock::new(class_keys.iter().cloned().collect::<BTreeSet<String>>()));
    let topics: Vec<String> = class_keys.iter().map(|k| class_topic(k).to_string()).collect();
    let resolver: TopicResolver = {
        let known = Arc::clone(&known_keys);
        Arc::new(move |payload: &EventPayload| {
            let known = known.read().map(|s| s.clone()).unwrap_or_default();
            topic_for_payload(payload, &known)
        })
    };
    let (node, _rx) = hub_p2p::HubNode::spawn_with(
        store.clone(),
        TransportMode::Tcp,
        NodeParams {
            keypair: keypair.clone(),
            topics,
            resolver,
            use_mdns: false, // 学校网络拦 UDP/组播：发现改走 TCP 扫描，mDNS 一个包都不发
            trusted: Some(Arc::clone(&gate)),
        },
    )
    .await
    .context("启动 P2P 节点失败")?;
    // spawn_with 返回的就是 Arc<HubNode>。

    // 本机 libp2p 地址快照（握手 ACK 里告诉同事"来这连我"）。
    // 0.0.0.0 监听地址对对端不可拨：发给对端前会用"扫描命中的那个 IP"重写（见 fix_addr）。
    let my_addrs: Arc<RwLock<Vec<String>>> = Arc::new(RwLock::new(Vec::new()));
    {
        let node = Arc::clone(&node);
        let my_addrs = Arc::clone(&my_addrs);
        tokio::spawn(async move {
            loop {
                let addrs: Vec<String> = node
                    .listen_addrs()
                    .await
                    .into_iter()
                    .filter(|a| a.iter().any(|p| matches!(p, Protocol::Tcp(_))))
                    .map(|a| a.to_string())
                    .collect();
                if !addrs.is_empty() {
                    if let Ok(mut guard) = my_addrs.write() {
                        *guard = addrs;
                    }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    // ── 5. 发现层（TCP 范围扫描 + 握手服务，全程 TCP 单播；P2P_DISABLE_TCP=1 时关闭）──
    // 握手端口在范围内挑第一个可 bind 的——同机多实例不冲突。
    let (handshake_listener, discovery_port) = if disable_tcp {
        (None, 0)
    } else {
        let (l, port) = bind_first_available().context("发现端口范围内全部被占")?;
        (Some(l), port)
    };
    let discovery = Arc::new(Discovery {
        my_peer_id: peer_id.clone(),
        pubkey_hex: pubkey_hex.clone(),
        display_name: display_name.clone(),
        known_keys: Arc::clone(&known_keys),
        my_addrs: Arc::clone(&my_addrs),
        roster: Arc::clone(&roster),
        node: Arc::clone(&node),
        port: discovery_port,
        disable_tcp,
        discovered: Mutex::new(HashMap::new()),
    });
    if let Some(l) = handshake_listener {
        tokio::spawn(run_discovery(Arc::clone(&discovery), l));
        // 启动直连：peers.json 里的 last_addr（含实际端口）毫秒级恢复，不等扫描。
        for rec in roster.trusted() {
            if rec.last_addr.is_empty() {
                continue;
            }
            tracing::info!(teacher = %rec.display_name, addr = %rec.last_addr, "尝试直连已知同事");
            dial(&discovery, &rec.last_addr, &rec.node_id);
        }
    } else {
        tracing::info!("P2P_DISABLE_TCP=1：TCP 发现/连接已禁用，仅走通道 B（离线事件包）");
    }

    // ── 6. 通道 B：离线事件包导入循环（扫 SYNC_FOLDER/inbox）──
    if let Some(folder) = sync_folder.clone() {
        let node = Arc::clone(&node);
        let store = Arc::clone(&store);
        let roster = Arc::clone(&roster);
        let known = Arc::clone(&known_keys);
        let my = peer_id.clone();
        tokio::spawn(async move {
            run_import_loop(PathBuf::from(folder), node, store, roster, known, my).await;
        });
    }

    // ── 7. 控制 HTTP API（测试专用）：CTRL_PORT_RANGE 自选端口，实际端口写 ctrl_port ──
    let (ctrl_listener, ctrl_port) = bind_first_in(&CTRL_PORT_RANGE).context("控制端口范围内全部被占")?;
    write_data_files(&data_dir, &display_name, &class_keys, ctrl_port, discovery_port, disable_tcp)?;

    let state = Arc::new(AppState {
        node,
        store,
        keypair,
        peer_id,
        pubkey_hex,
        display_name,
        roster,
        gate,
        known_keys,
        discovery,
        data_dir,
        sync_folder,
    });
    let app = axum::Router::new()
        .route("/health", get(health))
        .route("/peers", get(peers))
        .route("/warnings", get(warnings))
        .route("/events", get(events))
        .route("/inject", post(inject))
        .route("/inject_forged", post(inject_forged))
        .route("/trust", post(trust))
        .route("/subscribe", post(subscribe))
        .route("/sync_now", post(sync_now))
        .with_state(state);
    ctrl_listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(ctrl_listener)?;
    tracing::info!(port = ctrl_port, "控制 API 已就绪（测试专用）");
    axum::serve(listener, app).await.context("控制 API 退出")?;
    Ok(())
}

/// 把"本实例元信息"落盘：ctrl_port（测试脚本读它拿实际端口）+ config.json（排障用）。
fn write_data_files(
    data_dir: &Path,
    name: &str,
    classes: &[String],
    ctrl_port: u16,
    discovery_port: u16,
    disable_tcp: bool,
) -> Result<()> {
    std::fs::write(data_dir.join("ctrl_port"), ctrl_port.to_string())
        .with_context(|| format!("写 ctrl_port 失败：{}", data_dir.display()))?;
    let config = json!({
        "name": name,
        "classes": classes,
        "ctrl_port": ctrl_port,
        "discovery_port": discovery_port,
        "disable_tcp": disable_tcp,
    });
    std::fs::write(data_dir.join("config.json"), serde_json::to_vec_pretty(&config)?)?;
    Ok(())
}

// ===================== 环境变量小工具 =====================

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_opt(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|s| !s.trim().is_empty())
}

// ===================== 身份（identity.key） =====================

/// 读取 `dir/identity.key`；不存在/损坏则生成一份并落盘。
/// 与桌面端同一格式：protobuf 编码 Ed25519 keypair 的 hex——重启后 PeerId 不变，
/// 离线补齐与信任列表才认得"这是同一台电脑"。
fn load_or_create_identity(dir: &Path) -> Result<libp2p_identity::Keypair> {
    let path = dir.join("identity.key");
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(bytes) = hex::decode(raw.trim()) {
            if let Ok(kp) = libp2p_identity::Keypair::from_protobuf_encoding(&bytes) {
                tracing::info!(peer = %kp.public().to_peer_id(), "已加载本机 P2P 身份");
                return Ok(kp);
            }
        }
        tracing::warn!(path = %path.display(), "identity.key 损坏，重新生成");
    }
    let kp = libp2p_identity::Keypair::generate_ed25519();
    std::fs::write(&path, hex::encode(kp.to_protobuf_encoding()?))
        .with_context(|| format!("写入身份密钥失败：{}", path.display()))?;
    tracing::info!(peer = %kp.public().to_peer_id(), "首次启动：已生成 P2P 身份");
    Ok(kp)
}

// ===================== 信任列表（peers.json / pending_peers.json） =====================

/// 一条同事记录——与桌面端 `p2p::peers::PeerRecord` **同一 JSON 格式**。
/// `last_addr` 记录对端 libp2p **实际端口**的 multiaddr：重启后直连仍有效。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerRecord {
    pub node_id: String,
    /// Ed25519 公钥（protobuf 编码 hex）。
    #[serde(default)]
    pub pubkey: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub last_addr: String,
    #[serde(default)]
    pub last_seen: String,
    #[serde(default)]
    pub class_keys: Vec<String>,
}

/// 同事名册：peers.json（信任）+ pending_peers.json（TOFU 待确认）。
/// 写操作读全量 → 改 → 原子替换（临时文件 + rename），断电不留半份 JSON。
struct PeerRoster {
    trusted_path: PathBuf,
    pending_path: PathBuf,
}

impl PeerRoster {
    fn open(dir: &Path) -> Self {
        Self {
            trusted_path: dir.join("peers.json"),
            pending_path: dir.join("pending_peers.json"),
        }
    }

    fn read_list(path: &Path) -> Vec<PeerRecord> {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write_list(path: &Path, list: &[PeerRecord]) -> Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(list)?)?;
        std::fs::rename(&tmp, path).with_context(|| format!("替换 {} 失败", path.display()))?;
        Ok(())
    }

    fn trusted(&self) -> Vec<PeerRecord> {
        Self::read_list(&self.trusted_path)
    }

    fn is_trusted(&self, node_id: &str) -> bool {
        self.trusted().iter().any(|p| p.node_id == node_id)
    }

    fn trusted_peer_ids(&self) -> BTreeSet<String> {
        self.trusted().into_iter().map(|p| p.node_id).collect()
    }

    /// 信任一位同事（幂等）：写 trusted、清 pending。
    fn trust(&self, rec: &PeerRecord) -> Result<()> {
        let mut pending = Self::read_list(&self.pending_path);
        pending.retain(|p| p.node_id != rec.node_id);
        Self::write_list(&self.pending_path, &pending)?;

        let mut trusted = self.trusted();
        trusted.retain(|p| p.node_id != rec.node_id);
        trusted.push(rec.clone());
        Self::write_list(&self.trusted_path, &trusted)
    }

    /// 把陌生同事记入待确认名单（TOFU 第一步：只登记，不同步）。
    fn record_pending(&self, rec: &PeerRecord) -> Result<()> {
        let mut pending = Self::read_list(&self.pending_path);
        if let Some(p) = pending.iter_mut().find(|p| p.node_id == rec.node_id) {
            p.last_seen = rec.last_seen.clone();
            p.display_name = rec.display_name.clone();
            if !rec.last_addr.is_empty() {
                p.last_addr = rec.last_addr.clone();
            }
        } else {
            pending.push(rec.clone());
        }
        Self::write_list(&self.pending_path, &pending)
    }

    /// 刷新一位已信任同事的"最后一次见到"（地址变了跟着更新）。
    fn touch_trusted(&self, rec: &PeerRecord) -> Result<()> {
        let mut trusted = self.trusted();
        match trusted.iter_mut().find(|p| p.node_id == rec.node_id) {
            Some(p) => {
                p.last_seen = rec.last_seen.clone();
                p.display_name = rec.display_name.clone();
                if !rec.last_addr.is_empty() {
                    p.last_addr = rec.last_addr.clone();
                }
            }
            None => trusted.push(rec.clone()),
        }
        Self::write_list(&self.trusted_path, &trusted)
    }
}

// ===================== 端口范围绑定（同机多实例的关键） =====================

/// 握手/发现端口范围（含端点）。同机起多个 headless peer 时，各实例在范围内
/// 挑第一个可 bind 的端口——固定单端口在双进程模式下必然冲突。
pub const P2P_PORT_RANGE: RangeInclusive<u16> = 4001..=4030;

/// 控制 API 端口范围（含端点）。实际端口写入 `DATA_DIR/ctrl_port`，测试脚本读取。
pub const CTRL_PORT_RANGE: RangeInclusive<u16> = 9100..=9130;

/// 在 [`P2P_PORT_RANGE`] 内挑第一个可 bind 的端口（同机多实例不冲突）。
pub fn bind_first_available() -> std::io::Result<(TcpListener, u16)> {
    bind_first_in(&P2P_PORT_RANGE)
}

/// 在给定范围内挑第一个可 bind 的端口。
///
/// 逐个尝试 `bind(("0.0.0.0", port))`：被占（同机其他实例/其它软件）立即换下一个；
/// 全占则返回最后一个错误。libp2p 数据端口不走这里（内核随机分配即可，
/// 实际端口会随握手 ACK 广播给对端并记入 peers.json 的 last_addr）。
fn bind_first_in(range: &RangeInclusive<u16>) -> std::io::Result<(TcpListener, u16)> {
    let mut last_err = None;
    for port in range.clone() {
        match TcpListener::bind(("0.0.0.0", port)) {
            Ok(l) => return Ok((l, port)),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "空端口范围")
    }))
}

// ===================== 发现层：TCP 范围扫描 + 握手（全程 TCP 单播） =====================

/// 握手协议版本（与桌面端 `p2p::discovery` 一致）。
const PROTO_VERSION: u16 = 1;
/// 单地址连接超时：同机回环 <1ms、局域网 RTT <1ms，150ms 已足够宽容；
/// 范围扫描的探测数 = 主机数 × 端口数，超时必须收紧才能力保一轮在数秒内。
const CONNECT_TIMEOUT: Duration = Duration::from_millis(150);
/// 握手读/写超时。
const HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(800);
/// 扫描并发上限（/24 × 30 端口 ≈ 7.6k 探测，256 并发 + 150ms 超时 ≈ 5s 一轮）。
const MAX_CONCURRENT: usize = 256;
/// 重扫间隔：e2e 场景要快速收敛，比桌面端 5 分钟更激进。
const RESCAN_INTERVAL: Duration = Duration::from_secs(3);
/// 握手消息上限（防对端灌垃圾）。
const MAX_HELLO_BYTES: usize = 16 * 1024;

/// 握手消息（HELLO 与 HELLO_ACK 同构，靠方向区分）——与桌面端同一 JSON 结构。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Hello {
    proto: u16,
    node_id: String,
    pubkey: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    class_keys: Vec<String>,
    /// 发送方 libp2p 监听地址（multiaddr 字符串，可能是 0.0.0.0——拨号前要重写 IP）。
    #[serde(default)]
    libp2p_addrs: Vec<String>,
    #[serde(default)]
    sent_at: String,
}

impl Hello {
    fn make(discovery: &Discovery, addrs: Vec<String>) -> Self {
        Self {
            proto: PROTO_VERSION,
            node_id: discovery.my_peer_id.clone(),
            pubkey: discovery.pubkey_hex.clone(),
            display_name: discovery.display_name.clone(),
            class_keys: discovery.class_keys(),
            libp2p_addrs: addrs,
            sent_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// 校验自洽：版本对、公钥能解析、公钥导出的 PeerId 与 node_id 一致。
    /// node_id 由公钥唯一决定，假冒他人会在这里现形。
    fn validate(&self) -> Result<()> {
        if self.proto != PROTO_VERSION {
            bail!("握手协议版本不符：本机 v{PROTO_VERSION}，对方 v{}", self.proto);
        }
        let bytes = hex::decode(&self.pubkey).context("对方 pubkey 不是合法 hex")?;
        let key = libp2p_identity::PublicKey::try_decode_protobuf(&bytes)
            .context("对方 pubkey 无法解析")?;
        let derived = key.to_peer_id().to_string();
        if derived != self.node_id {
            bail!("对方身份不自洽：node_id={} 但公钥导出 {derived}", self.node_id);
        }
        Ok(())
    }
}

/// 一次成功握手的产物。
#[derive(Debug, Clone)]
struct DiscoveredPeer {
    node_id: String,
    pubkey: String,
    display_name: String,
    ip: IpAddr,
    class_keys: Vec<String>,
    /// 对端 libp2p multiaddr（0.0.0.0 已被重写为发现 IP，可直接拨）。
    libp2p_addrs: Vec<String>,
}

/// 发现层共享上下文。
struct Discovery {
    my_peer_id: String,
    pubkey_hex: String,
    display_name: String,
    known_keys: Arc<RwLock<BTreeSet<String>>>,
    my_addrs: Arc<RwLock<Vec<String>>>,
    roster: Arc<PeerRoster>,
    node: Arc<HubNode>,
    /// 实际绑定的握手端口（`bind_first_available` 挑出来的；P2P_DISABLE_TCP 时为 0）。
    port: u16,
    /// `P2P_DISABLE_TCP=1`：禁用 TCP 发现/连接，强制走通道 B。
    disable_tcp: bool,
    /// 本轮运行中发现过的同事（node_id → 信息），/peers 展示用。
    discovered: Mutex<HashMap<String, DiscoveredPeer>>,
}

impl Discovery {
    fn class_keys(&self) -> Vec<String> {
        self.known_keys
            .read()
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn my_addrs_snapshot(&self) -> Vec<String> {
        self.my_addrs.read().map(|a| a.clone()).unwrap_or_default()
    }
}

/// 把对端自报的 multiaddr 变成"可拨"地址：0.0.0.0 换成发现 IP，并补 /p2p/<PeerId>。
fn fix_addr(addr: &str, ip: IpAddr, node_id: &str) -> Option<String> {
    let parsed: Multiaddr = addr.parse().ok()?;
    let mut ma: Multiaddr = parsed.clone();
    if let Some(Protocol::Ip4(v4)) = ma.iter().next() {
        if v4 == Ipv4Addr::UNSPECIFIED {
            ma = Multiaddr::empty();
            let ip_proto = match ip {
                IpAddr::V4(v4) => Protocol::Ip4(v4),
                IpAddr::V6(v6) => Protocol::Ip6(v6),
            };
            ma.push(ip_proto);
            for p in parsed.iter().skip(1) {
                ma.push(p);
            }
        }
    }
    if !ma.iter().any(|p| matches!(p, Protocol::P2p(_))) {
        let pid = libp2p::PeerId::from_str(node_id).ok()?;
        ma = ma.with(Protocol::P2p(pid));
    }
    Some(ma.to_string())
}

/// 发现层主循环：握手服务（被扫端，绑定时挑好的 listener）+ 定时扫描（扫端）并行。
async fn run_discovery(discovery: Arc<Discovery>, handshake_listener: TcpListener) {
    // ── 扫描循环：主动找同事（等本机 libp2p 地址就绪后开始）──
    tokio::spawn(run_scan_loop(Arc::clone(&discovery)));
    // ── 握手服务：等同事扫我们（双向发现）；失败只降级不致命 ──
    if let Err(e) = serve_handshake(discovery, handshake_listener).await {
        tracing::warn!("握手服务启动失败（{e:#}）：别人扫不到本机，本机仍可扫描别人");
    }
}

/// 握手服务：accept → 读 HELLO → 校验 → 回 HELLO_ACK → 记录发现。
async fn serve_handshake(discovery: Arc<Discovery>, listener: TcpListener) -> Result<()> {
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    tracing::info!(port = discovery.port, "发现层握手服务已启动（等待同事扫描）");
    loop {
        let Ok((mut stream, peer)) = listener.accept().await else {
            tracing::warn!("握手服务 accept 失败，退出");
            return Ok(());
        };
        let discovery = Arc::clone(&discovery);
        tokio::spawn(async move {
            // 读对方 HELLO → 校验 → 回自己的 ACK → 双向发现（对方来扫过我们，我们也认识了它）。
            // 校验失败 = 端口扫描器/扫错的人，静默忽略。
            if let Ok(hello) = serve_one(&mut stream, &discovery).await {
                handle_discovered(&discovery, hello, peer.ip()).await;
            }
        });
    }
}

/// 处理一次入站握手：读 HELLO → 校验 → 回 ACK；返回对方 HELLO。
async fn serve_one(stream: &mut tokio::net::TcpStream, discovery: &Discovery) -> Result<Hello> {
    let hello = timeout(HANDSHAKE_TIMEOUT, read_hello_line(stream))
        .await
        .context("读 HELLO 超时")??;
    hello.validate()?;

    let ack = Hello::make(discovery, discovery.my_addrs_snapshot());
    let mut line = serde_json::to_vec(&ack)?;
    line.push(b'\n');
    timeout(HANDSHAKE_TIMEOUT, stream.write_all(&line))
        .await
        .context("写 HELLO_ACK 超时")??;
    Ok(hello)
}

/// 读一行 JSON（换行分隔，最多 16KiB）。
async fn read_hello_line(stream: &mut tokio::net::TcpStream) -> Result<Hello> {
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        let n = stream.read(&mut byte).await.context("读握手数据失败")?;
        if n == 0 {
            bail!("对端提前关闭连接");
        }
        if byte[0] == b'\n' {
            break;
        }
        buf.push(byte[0]);
        if buf.len() > MAX_HELLO_BYTES {
            bail!("握手消息超长");
        }
    }
    Ok(serde_json::from_slice(&buf)?)
}

/// 扫描循环：定时扫一遍 回环 + 本机所在 /24 的 [P2P_PORT_RANGE] 全部端口。
async fn run_scan_loop(discovery: Arc<Discovery>) {
    let mut tick = tokio::time::interval(RESCAN_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        // 等本机 libp2p 地址就绪再扫（否则 ACK 里是空地址，对端没法回拨）。
        if discovery.my_addrs_snapshot().is_empty() {
            continue;
        }
        scan_once(&discovery).await;
    }
}

/// 跑一轮范围扫描并处理结果（结果边完成边处理：回环命中最先到，不用等整轮）。
async fn scan_once(discovery: &Discovery) {
    let targets = scan_targets();
    if targets.is_empty() {
        return;
    }
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT));
    let hello = Hello::make(discovery, discovery.my_addrs_snapshot());
    let mut tasks = futures::stream::FuturesUnordered::new();
    for (ip, port) in targets {
        let permit = Arc::clone(&sem);
        let hello = hello.clone();
        let my = discovery.my_peer_id.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = permit.acquire_owned().await.ok()?;
            probe_once(SocketAddr::new(ip, port), &hello, &my).await
        }));
    }
    let mut found = 0usize;
    while let Some(res) = tasks.next().await {
        if let Ok(Some((hello, ip))) = res {
            found += 1;
            handle_discovered(discovery, hello, ip).await;
        }
    }
    tracing::trace!(found, "网段扫描完成");
}

/// 扫描目标：回环 + 本机所有非回环 IPv4 所在 /24，× [P2P_PORT_RANGE] 全部端口。
/// 回环是同机多实例的最短路径（一跳即中）；/24 覆盖真实局域网部署。
fn scan_targets() -> Vec<(IpAddr, u16)> {
    let ports: Vec<u16> = P2P_PORT_RANGE.clone().collect();
    let mut targets: Vec<(IpAddr, u16)> = Vec::with_capacity(ports.len() * 8);
    for p in &ports {
        targets.push((IpAddr::V4(Ipv4Addr::LOCALHOST), *p));
    }
    for host in lan_hosts() {
        for p in &ports {
            targets.push((IpAddr::V4(host), *p));
        }
    }
    targets
}

/// 本机所有非回环 IPv4 所在 /24 的主机列表（剔除本机、网络/广播地址）。
/// 与桌面端同一策略：掩码小于 /24 的一律收敛到本机所在 /24，不扫 65k。
fn lan_hosts() -> Vec<Ipv4Addr> {
    let mut seen = BTreeSet::new();
    let mut hosts = Vec::new();
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        tracing::warn!("枚举网卡失败（本轮跳过局域网扫描）");
        return hosts;
    };
    for iface in ifaces {
        let if_addrs::IfAddr::V4(v4) = iface.addr else { continue };
        if v4.ip.is_loopback() || v4.ip.is_unspecified() {
            continue;
        }
        let prefix = v4.prefixlen.clamp(24, 30);
        let mask = u32::MAX << (32 - prefix);
        let network = u32::from(v4.ip) & mask;
        let broadcast = network | !mask;
        let total = (broadcast - network).saturating_sub(1);
        for i in 1..=total.min(254) {
            let host = Ipv4Addr::from(network + i);
            if host != v4.ip && seen.insert(host) {
                hosts.push(host);
            }
        }
    }
    hosts
}

/// 对单个地址做一次"连接 + 握手"；失败返回 None（那只是"这里没有同事"）。
async fn probe_once(addr: SocketAddr, hello: &Hello, my_peer_id: &str) -> Option<(Hello, IpAddr)> {
    let mut stream = timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr))
        .await
        .ok()?
        .ok()?;
    let mut line = serde_json::to_vec(hello).ok()?;
    line.push(b'\n');
    timeout(HANDSHAKE_TIMEOUT, stream.write_all(&line)).await.ok()?.ok()?;
    let ack = timeout(HANDSHAKE_TIMEOUT, read_hello_line(&mut stream))
        .await
        .ok()?
        .ok()?;
    ack.validate().ok()?;
    if ack.node_id == my_peer_id {
        return None; // 扫到了自己
    }
    Some((ack, addr.ip()))
}

/// 处理一位新发现的同事：信任 → 更新名册 + 拨号同步；陌生 → TOFU 待确认。
async fn handle_discovered(discovery: &Discovery, hello: Hello, ip: IpAddr) {
    if hello.node_id == discovery.my_peer_id {
        return;
    }
    // 对端自报地址里的 0.0.0.0 用"发现 IP"重写，否则同机场景会拨到自己。
    let addrs: Vec<String> = hello
        .libp2p_addrs
        .iter()
        .filter_map(|a| fix_addr(a, ip, &hello.node_id))
        .collect();
    let peer = DiscoveredPeer {
        node_id: hello.node_id.clone(),
        pubkey: hello.pubkey.clone(),
        display_name: hello.display_name.clone(),
        ip,
        class_keys: hello.class_keys.clone(),
        libp2p_addrs: addrs.clone(),
    };
    tracing::info!(
        node_id = %peer.node_id,
        teacher = %peer.display_name,
        %ip,
        "扫描发现同事"
    );
    if let Ok(mut map) = discovery.discovered.lock() {
        map.insert(peer.node_id.clone(), peer.clone());
    }

    let rec = PeerRecord {
        node_id: peer.node_id.clone(),
        pubkey: peer.pubkey.clone(),
        display_name: peer.display_name.clone(),
        last_addr: peer.libp2p_addrs.first().cloned().unwrap_or_default(),
        last_seen: chrono::Utc::now().to_rfc3339(),
        class_keys: peer.class_keys.clone(),
    };
    if discovery.roster.is_trusted(&peer.node_id) {
        if let Err(e) = discovery.roster.touch_trusted(&rec) {
            tracing::warn!(node_id = %peer.node_id, "更新同事记录失败：{e:#}");
        }
        if let Some(addr) = addrs.first() {
            dial(discovery, addr, &peer.node_id);
        }
        return;
    }
    // 陌生同事：TOFU——只登记，不连接、不同步，等（测试里的）/trust 或老师确认。
    match discovery.roster.record_pending(&rec) {
        Ok(_) => tracing::info!(node_id = %peer.node_id, "发现新同事（待信任确认后才会同步）"),
        Err(e) => tracing::warn!("记录待确认同事失败：{e:#}"),
    }
}

/// 拨号一位同事（带身份后缀，libp2p 能直接认出对方是谁）。
/// `P2P_DISABLE_TCP=1` 时禁用（场景 7 强制走通道 B）。
fn dial(discovery: &Discovery, addr: &str, node_id: &str) {
    if discovery.disable_tcp {
        tracing::debug!(node_id, "P2P_DISABLE_TCP=1，跳过拨号");
        return;
    }
    let ma: Multiaddr = match addr.parse() {
        Ok(ma) => ma,
        Err(e) => {
            tracing::debug!(%addr, "无法解析同事地址：{e}");
            return;
        }
    };
    if let Err(e) = discovery.node.command(NodeReq::Dial(ma)) {
        tracing::debug!(node_id, "拨号同事入队失败：{e:#}");
    }
}

// ===================== 班级键 / 主题路由 =====================

/// 从复合学号 `hw-{班级键}-{学号}` 解析班级键（已知键最长前缀匹配）。
/// 与桌面端 `parse_wire_student_id` 同一算法。
fn parse_class_key(student_id: &str, known: &BTreeSet<String>) -> Option<String> {
    let rest = student_id.strip_prefix("hw-")?;
    let mut best: Option<&String> = None;
    for k in known {
        if let Some(tail) = rest.strip_prefix(k.as_str()) {
            if tail.starts_with('-') && best.map(|b| b.len() < k.len()).unwrap_or(true) {
                best = Some(k);
            }
        }
    }
    let key = best?;
    let number = rest.strip_prefix(key.as_str())?.strip_prefix('-')?;
    if number.is_empty() {
        return None;
    }
    Some(key.clone())
}

/// 事件 → 应发布的主题（历史重传 resolver 与通道 B 导入共用同一实现）。
/// 成绩/缺交回 `class-{班级键}`（班级隔离），其余按全局分类主题路由。
fn topic_for_payload(payload: &EventPayload, known: &BTreeSet<String>) -> String {
    match payload {
        EventPayload::Grade { student_id, .. } | EventPayload::Missing { student_id, .. } => {
            parse_class_key(student_id, known)
                .map(|k| class_topic(&k).to_string())
                // 解析不出班级（旧格式事件）就走全局成绩主题，至少不丢。
                .unwrap_or_else(|| TOPIC_GRADES.to_string())
        }
        EventPayload::Whiteboard { .. } => TOPIC_WHITEBOARD.to_string(),
        EventPayload::Note { .. } => TOPIC_NOTES.to_string(),
        EventPayload::Presence { .. } => TOPIC_PRESENCE.to_string(),
        EventPayload::AckWarning { .. } => TOPIC_ACKS.to_string(),
    }
}

// 事件负载里的班级键解析由 parse_class_key 直接承担。

// ===================== 通道 B：离线事件包（outbox / inbox） =====================

/// 包格式版本（结构不兼容时递增；导入端拒绝更高版本）。
const PACKAGE_FORMAT: u32 = 1;

/// 一份离线事件包——与桌面端 `p2p::outbox::OutboxPackage` **同一 JSON 格式**。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct OutboxPackage {
    format: u32,
    display_name: String,
    event: SignedEvent,
}

/// 导出一条已签名事件：本地留档 `DATA_DIR/outbox/` + 共享目录 `SYNC_FOLDER/inbox/`。
fn export_package(
    data_dir: &Path,
    sync_folder: Option<&str>,
    ev: &SignedEvent,
    display_name: &str,
) -> Result<usize> {
    let pkg = OutboxPackage {
        format: PACKAGE_FORMAT,
        display_name: display_name.to_string(),
        event: ev.clone(),
    };
    let body = serde_json::to_vec_pretty(&pkg)?;
    let file_name = format!("{}.json", ev.event_id);
    let mut written = 0usize;

    let local = data_dir.join("outbox");
    std::fs::create_dir_all(&local)?;
    std::fs::write(local.join(&file_name), &body)?;
    written += 1;

    if let Some(folder) = sync_folder.map(str::trim).filter(|s| !s.is_empty()) {
        let inbox = Path::new(folder).join("inbox");
        if std::fs::create_dir_all(&inbox).is_ok() {
            if std::fs::write(inbox.join(&file_name), &body).is_ok() {
                written += 1;
            } else {
                tracing::warn!("写共享目录失败，事件仅在本机 outbox 留档");
            }
        }
    }
    Ok(written)
}

/// 把共享目录 inbox 里的一个文件移到子目录（imported / rejected / skipped）。
/// 同一目录树内 rename，不会跨盘失败。
fn archive(sync_folder: &Path, sub: &str, path: &Path) {
    let dir = sync_folder.join(sub);
    if std::fs::create_dir_all(&dir).is_ok() {
        if let Some(name) = path.file_name() {
            let _ = std::fs::rename(path, dir.join(name));
        }
    }
}

/// 一次导入的统计（/sync_now 的返回值，状态栏式汇报）。
#[derive(Debug, Default, Clone, Copy, Serialize)]
struct ImportStats {
    /// 新应用的事件数。
    imported: usize,
    /// 幂等跳过的事件数（event_id 已在本地，绝不重复应用）。
    duplicates: usize,
    /// 被拒绝的事件数（验签失败 / 陌生作者 / 格式坏），包移入 rejected/ 留证据。
    rejected: usize,
    /// 不属于本机班级而被跳过的事件数（班级隔离），包移入 skipped/。
    skipped: usize,
}

/// 通道 B 导入：扫一遍 `SYNC_FOLDER/inbox/*.json`，处理一个文件。
///
/// 流程与桌面端 `p2p::outbox::import_from_folder` 一致：
/// 解析 → 版本 → **验签** → **信任（TOFU）** → **班级隔离过滤** → 幂等应用 → 归档。
/// 应用复用 gossipsub 同一条路径（`publish_signed`：persist 幂等 → 首次才进事件
/// 总线驱动预警 + 广播），两条通道共用同一 `event_id`，绝不重复计数。
/// 拒绝的包移入 `rejected/`（留证据、不静默丢），不属于本机班级的移入 `skipped/`。
async fn import_pass(
    sync_folder: &Path,
    node: &Arc<HubNode>,
    store: &SharedStore,
    roster: &PeerRoster,
    known_keys: &Arc<RwLock<BTreeSet<String>>>,
    my_peer_id: &str,
) -> ImportStats {
    let mut stats = ImportStats::default();
    let inbox = sync_folder.join("inbox");
    let Ok(entries) = std::fs::read_dir(&inbox) else {
        return stats; // 共享目录不可达 = 通道 B 暂不可用，静默降级
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        // ── 1. 解析 ──
        let pkg = match std::fs::read(&path)
            .map_err(|e| anyhow!("读包失败：{e}"))
            .and_then(|b| {
                serde_json::from_slice::<OutboxPackage>(&b).map_err(|e| anyhow!("包不是合法 JSON：{e}"))
            }) {
            Ok(p) => p,
            Err(_) => {
                tracing::warn!(file = %name, "离线包解析失败，移入 rejected/ 待人工排查");
                archive(sync_folder, "rejected", &path);
                stats.rejected += 1;
                continue;
            }
        };
        let ev = pkg.event;

        // ── 2. 自己发的包：跳过不归档（共享 inbox 是给同事看的，别自己抢走）──
        if ev.author == my_peer_id {
            continue;
        }

        // ── 3. 版本 ──
        if pkg.format > PACKAGE_FORMAT {
            tracing::warn!(file = %name, version = pkg.format, "离线包版本更新，拒绝导入");
            archive(sync_folder, "rejected", &path);
            stats.rejected += 1;
            continue;
        }

        // ── 4. 验签（篡改/伪造在这里现形）──
        if !ev.verify() {
            tracing::warn!(file = %name, author = %ev.author, event = %ev.event_id, "离线包验签失败，疑似篡改或伪造，已拒绝");
            archive(sync_folder, "rejected", &path);
            stats.rejected += 1;
            continue;
        }

        // ── 5. 信任（TOFU：只认老师确认过的同事）──
        if !roster.is_trusted(&ev.author) {
            tracing::warn!(file = %name, author = %ev.author, event = %ev.event_id, "离线包作者不在信任名单，已拒绝");
            archive(sync_folder, "rejected", &path);
            stats.rejected += 1;
            continue;
        }

        // ── 6. 班级隔离：Grade/Missing 解析不出**本机班级键**（或不在本机班级）
        //        = 不是发给本机的事件，跳过 ──
        let known = known_keys.read().map(|s| s.clone()).unwrap_or_default();
        if let EventPayload::Grade { student_id, .. } | EventPayload::Missing { student_id, .. } =
            &ev.payload
        {
            let mine = parse_class_key(student_id, &known).is_some_and(|k| known.contains(&k));
            if !mine {
                tracing::debug!(file = %name, student = %student_id, "事件不属于本机班级，跳过（班级隔离）");
                archive(sync_folder, "skipped", &path);
                stats.skipped += 1;
                continue;
            }
        }

        // ── 7. 幂等应用：event_id 已在本地 → duplicates（不重复应用）；
        //        首次 → publish_signed（persist + 进事件总线 + 广播）──
        let event_id = ev.event_id.to_string();
        if store.get_signed_event(&event_id).await.ok().flatten().is_some() {
            tracing::debug!(event = %event_id, "离线包重复导入，幂等跳过");
            archive(sync_folder, "imported", &path);
            stats.duplicates += 1;
            continue;
        }
        let topic = topic_for_payload(&ev.payload, &known);
        match node.publish_signed(&topic, ev) {
            Ok(()) => stats.imported += 1,
            Err(e) => {
                tracing::warn!(file = %name, "离线包应用失败：{e:#}");
                continue; // 留在原地，下轮重试
            }
        }
        archive(sync_folder, "imported", &path);
    }
    stats
}

/// 通道 B 导出：把本机 outbox 里未投递的包补写到共享 inbox（已投递的移入 sent/）。
/// `/sync_now` 的导出半边——写包失败（共享盘掉线）时事件仍在 outbox 留档，可重试。
fn export_pass(data_dir: &Path, sync_folder: &str) -> Result<usize> {
    let outbox = data_dir.join("outbox");
    let inbox = Path::new(sync_folder).join("inbox");
    let sent = outbox.join("sent");
    std::fs::create_dir_all(&inbox)?;
    std::fs::create_dir_all(&sent)?;
    let mut exported = 0usize;
    for entry in std::fs::read_dir(&outbox)?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let dest = inbox.join(&name);
        if !dest.exists() {
            std::fs::copy(&path, &dest)
                .with_context(|| format!("补投离线包失败：{name}"))?;
            exported += 1;
        }
        // 已出现在共享 inbox（无论这次补投还是之前 inject 写的）→ 标记已投递。
        let _ = std::fs::rename(&path, sent.join(&name));
    }
    Ok(exported)
}

/// 通道 B 后台导入循环：每秒执行一次 [`import_pass`]。
async fn run_import_loop(
    sync_folder: PathBuf,
    node: Arc<HubNode>,
    store: SharedStore,
    roster: Arc<PeerRoster>,
    known_keys: Arc<RwLock<BTreeSet<String>>>,
    my_peer_id: String,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        import_pass(&sync_folder, &node, &store, &roster, &known_keys, &my_peer_id).await;
    }
}

// ===================== 控制 HTTP API（测试专用） =====================

/// axum 共享状态。
struct AppState {
    node: Arc<HubNode>,
    store: SharedStore,
    keypair: libp2p_identity::Keypair,
    peer_id: String,
    pubkey_hex: String,
    display_name: String,
    roster: Arc<PeerRoster>,
    gate: TrustedPeers,
    known_keys: Arc<RwLock<BTreeSet<String>>>,
    discovery: Arc<Discovery>,
    data_dir: PathBuf,
    sync_folder: Option<String>,
}

/// handler 错误：anyhow → 500 + 文本（排障信息完整透传）。
fn app_err(e: anyhow::Error) -> (StatusCode, String) {
    tracing::warn!("控制 API 出错：{e:#}");
    (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
}

/// POST /inject 请求体。
#[derive(Debug, Deserialize)]
struct InjectReq {
    /// "grade"（批改）或 "missing"（缺交）。
    kind: String,
    /// 复合键里的班级键；缺省用本机第一个班级。
    #[serde(default)]
    class_key: Option<String>,
    /// 学号（**裸学号只在这里出现，发到线上前会包进复合键**）。
    student_number: String,
    #[serde(default)]
    assignment_id: Option<String>,
    #[serde(default)]
    score: f32,
    #[serde(default)]
    max_score: f32,
    #[serde(default)]
    subject: Option<String>,
    /// exam_type 的 wire 名（homework/quiz/regular/mock/final/competition）。
    #[serde(default)]
    work_type: Option<String>,
    /// 指定 event_id（幂等场景复用同一 id）。
    #[serde(default)]
    event_id: Option<String>,
}

impl InjectReq {
    fn class_key(&self, known: &BTreeSet<String>) -> String {
        self.class_key
            .clone()
            .or_else(|| known.iter().next().cloned())
            .unwrap_or_else(|| "class-1".to_string())
    }

    fn subject(&self) -> String {
        self.subject.clone().unwrap_or_else(|| "Math".to_string())
    }

    fn work_type(&self) -> String {
        self.work_type.clone().unwrap_or_else(|| "regular".to_string())
    }

    fn payload(&self, class_key: &str) -> EventPayload {
        // 复合键（防跨班串档）：hw-{班级键}-{学号}，与桌面端 wire_student_id 同格式。
        let student_id = format!("hw-{class_key}-{}", self.student_number);
        let assignment_id = self
            .assignment_id
            .clone()
            .unwrap_or_else(|| format!("hw-{class_key}-assn"));
        match self.kind.as_str() {
            "missing" => EventPayload::Missing {
                student_id,
                assignment_id,
                subject: self.subject(),
                work_type: Some(self.work_type()),
            },
            _ => EventPayload::Grade {
                student_id,
                assignment_id,
                score: self.score,
                max_score: if self.max_score > 0.0 { self.max_score } else { 100.0 },
                subject: self.subject(),
                work_type: self.work_type(),
            },
        }
    }

    fn event(&self, payload: EventPayload, keypair: &libp2p_identity::Keypair) -> Result<SignedEvent> {
        match &self.event_id {
            Some(id) => {
                let uuid = uuid::Uuid::parse_str(id).context("event_id 不是合法 UUID")?;
                Ok(SignedEvent::new_with_id(uuid, payload, keypair)?)
            }
            None => Ok(SignedEvent::new(payload, keypair)?),
        }
    }
}

/// POST /inject：构造 → 双通道发布（通道 A gossipsub + 通道 B 离线包）。
async fn inject(
    State(st): State<Arc<AppState>>,
    Json(req): Json<InjectReq>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    do_inject(&st, &req, false).map(Json).map_err(app_err)
}

/// POST /inject_forged：构造一条**故意有问题**的事件包，只写通道 B（不广播），
/// 验证对端会拒绝——伪造签名（验签失败）或陌生作者（不在信任名单）。
async fn inject_forged(
    State(st): State<Arc<AppState>>,
    Json(req): Json<InjectReq>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    do_inject(&st, &req, true).map(Json).map_err(app_err)
}

fn do_inject(st: &AppState, req: &InjectReq, forged: bool) -> Result<Value> {
    let known = st.known_keys.read().map(|s| s.clone()).unwrap_or_default();
    let class_key = req.class_key(&known);
    if !known.contains(&class_key) {
        tracing::info!(class = %class_key, "注入请求的班级不在本机列表，先补订阅");
        if let Ok(mut set) = st.known_keys.write() {
            set.insert(class_key.clone());
        }
        st.node.subscribe(&class_topic(&class_key).to_string())?;
    }

    let ev = match req.kind.as_str() {
        // 陌生作者：用一次性密钥签名（自洽但不在任何人信任名单）。
        _ if forged && req.kind == "stranger" => {
            let stranger = libp2p_identity::Keypair::generate_ed25519();
            req.event(req.payload(&class_key), &stranger)?
        }
        // 伪造签名：正常签名后篡改一个字节（任何事实数据改动都会验签失败）。
        _ if forged && req.kind == "tampered" => {
            let mut ev = req.event(req.payload(&class_key), &st.keypair)?;
            if let Some(b) = ev.signature.first_mut() {
                *b ^= 0xFF;
            }
            ev
        }
        // 正常注入。
        _ => req.event(req.payload(&class_key), &st.keypair)?,
    };
    let event_id = ev.event_id.to_string();
    let topic = class_topic(&class_key).to_string();

    if forged {
        // 拜占庭场景：只写共享 inbox，不广播、不落库。
        let Some(folder) = st.sync_folder.as_deref() else {
            bail!("SYNC_FOLDER 未配置，无法投放伪造包");
        };
        let inbox = Path::new(folder).join("inbox");
        std::fs::create_dir_all(&inbox)?;
        let pkg = OutboxPackage {
            format: PACKAGE_FORMAT,
            display_name: format!("伪造者({})", req.kind),
            event: ev,
        };
        std::fs::write(inbox.join(format!("{event_id}.json")), serde_json::to_vec_pretty(&pkg)?)?;
        tracing::warn!(event = %event_id, kind = %req.kind, "已投放伪造事件包到共享 inbox（等待对端拒绝）");
        return Ok(json!({ "event_id": event_id, "forged": true, "kind": req.kind }));
    }

    // 通道 B 先落离线包（广播失败时数据也已经"寄出"），再走 gossipsub（同一 event_id）。
    export_package(&st.data_dir, st.sync_folder.as_deref(), &ev, &st.display_name)?;
    st.node.publish_signed(&topic, ev)?;
    tracing::info!(event = %event_id, %topic, "已注入事件（双通道发布）");
    Ok(json!({ "event_id": event_id, "topic": topic, "class_key": class_key }))
}

/// POST /trust 请求体。
#[derive(Debug, Deserialize)]
struct TrustReq {
    node_id: String,
    #[serde(default)]
    pubkey: String,
    #[serde(default)]
    display_name: String,
}

/// POST /trust：把 node_id+pubkey 直接写入信任列表（跳过 TOFU 弹窗，仅测试用），
/// 放行信任闸门，并立刻拨号（若已知对方 libp2p 地址；P2P_DISABLE_TCP 时不拨）。
async fn trust(
    State(st): State<Arc<AppState>>,
    Json(req): Json<TrustReq>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    do_trust(&st, &req).map(Json).map_err(app_err)
}

fn do_trust(st: &AppState, req: &TrustReq) -> Result<Value> {
    let last_addr = st
        .discovery
        .discovered
        .lock()
        .map_err(|_| anyhow!("discovered 锁中毒"))?
        .get(&req.node_id)
        .and_then(|p| p.libp2p_addrs.first().cloned());
    st.roster.trust(&PeerRecord {
        node_id: req.node_id.clone(),
        pubkey: req.pubkey.clone(),
        display_name: req.display_name.clone(),
        last_addr: last_addr.clone().unwrap_or_default(),
        last_seen: chrono::Utc::now().to_rfc3339(),
        class_keys: Vec::new(),
    })?;
    // 闸门立即放行（入站连接不再被断）。
    st.gate
        .write()
        .map_err(|_| anyhow!("gate 锁中毒"))?
        .insert(req.node_id.clone());
    if let Some(addr) = last_addr {
        dial(&st.discovery, &addr, &req.node_id);
    }
    tracing::info!(node_id = %req.node_id, "已信任同事并放行闸门");
    Ok(json!({ "trusted": req.node_id }))
}

/// POST /subscribe 请求体。
#[derive(Debug, Deserialize)]
struct SubscribeReq {
    class_key: String,
}

/// POST /subscribe：运行时补订阅一个班级键（测试班级隔离用）。
async fn subscribe(
    State(st): State<Arc<AppState>>,
    Json(req): Json<SubscribeReq>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    let topic = class_topic(&req.class_key).to_string();
    st.node
        .subscribe(&topic)
        .map_err(|e| app_err(anyhow!("订阅失败：{e:#}")))?;
    if let Ok(mut set) = st.known_keys.write() {
        set.insert(req.class_key.clone());
    }
    Ok(Json(json!({ "subscribed": req.class_key, "topic": topic })))
}

/// POST /sync_now：立即执行一次通道 B——先导出（outbox → 共享 inbox），再导入
/// （共享 inbox → 本地，验签/信任/班级隔离/幂等全链路与后台循环同一实现）。
async fn sync_now(
    State(st): State<Arc<AppState>>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    let Some(folder) = st.sync_folder.clone() else {
        return Err(app_err(anyhow!("SYNC_FOLDER 未配置，通道 B 关闭")));
    };
    let folder = PathBuf::from(folder);
    let exported = export_pass(&st.data_dir, folder.to_str().unwrap_or_default())
        .map_err(|e| app_err(anyhow!("导出 outbox 失败：{e:#}")))?;
    let stats = import_pass(&folder, &st.node, &st.store, &st.roster, &st.known_keys, &st.peer_id).await;
    tracing::info!(?stats, exported, "手动执行了一次通道 B 同步");
    Ok(Json(json!({ "exported": exported, "import": stats })))
}

/// GET /health：存活探针 + 本机身份（测试用它互相 /trust）。
async fn health(State(st): State<Arc<AppState>>) -> Json<Value> {
    let connected = st.node.connected_peers().await.len();
    Json(json!({
        "status": "ok",
        "node_id": st.peer_id,
        "pubkey": st.pubkey_hex,
        "display_name": st.display_name,
        "classes": st.discovery.class_keys(),
        "connected": connected,
        "discovery_port": st.discovery.port,
        "disable_tcp": st.discovery.disable_tcp,
    }))
}

/// GET /peers：已发现/已连接的同事列表。
async fn peers(State(st): State<Arc<AppState>>) -> Json<Value> {
    let connected: BTreeSet<String> = st.node.connected_peers().await.into_iter().collect();
    let discovered = st
        .discovery
        .discovered
        .lock()
        .map(|m| m.clone())
        .unwrap_or_default();
    let trusted = st.roster.trusted();
    let pending = PeerRoster::read_list(&st.roster.pending_path);

    let mut list: Vec<Value> = Vec::new();
    let mut seen = BTreeSet::new();
    for (rec, is_trusted) in trusted
        .into_iter()
        .map(|r| (r, true))
        .chain(pending.into_iter().map(|r| (r, false)))
    {
        seen.insert(rec.node_id.clone());
        let disc = discovered.get(&rec.node_id);
        list.push(json!({
            "node_id": rec.node_id,
            "display_name": rec.display_name,
            "ip": disc.map(|d| d.ip.to_string()),
            "trusted": is_trusted,
            "connected": connected.contains(&rec.node_id),
            "last_addr": rec.last_addr,
            "class_keys": rec.class_keys,
        }));
    }
    for (node_id, d) in &discovered {
        if !seen.contains(node_id) {
            list.push(json!({
                "node_id": node_id,
                "display_name": d.display_name,
                "ip": d.ip.to_string(),
                "trusted": false,
                "connected": connected.contains(node_id),
                "last_addr": d.libp2p_addrs.first().cloned().unwrap_or_default(),
                "class_keys": d.class_keys,
            }));
        }
    }
    Json(json!({ "peers": list }))
}

/// GET /warnings：本地 hub-core 算出的预警（warning_model 是唯一判定来源）。
async fn warnings(
    State(st): State<Arc<AppState>>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    let list = st
        .store
        .get_warnings(None)
        .await
        .map_err(|e| app_err(anyhow!("读预警失败：{e:#}")))?;
    Ok(Json(json!({ "warnings": list })))
}

/// GET /events：本地已应用的事件（含 event_id）——幂等表快照。
async fn events(
    State(st): State<Arc<AppState>>,
) -> std::result::Result<Json<Value>, (StatusCode, String)> {
    let recs = st
        .store
        .get_recent_signed_events(1000)
        .await
        .map_err(|e| app_err(anyhow!("读事件失败：{e:#}")))?;
    let list: Vec<Value> = recs
        .iter()
        .map(|r| {
            json!({
                "event_id": r.event_id,
                "author": r.author,
                "timestamp": r.timestamp,
                "trace_id": r.trace_id,
                "payload": serde_json::from_str::<Value>(&r.payload).unwrap_or(Value::Null),
            })
        })
        .collect();
    Ok(Json(json!({ "events": list, "count": list.len() })))
}
