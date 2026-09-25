//! # 发现层：自研 TCP 扫描（替代 mDNS）
//!
//! ## 为什么不用 mDNS
//! mDNS 走 **UDP 5353 组播**，学校的防火墙普遍拦 UDP/组播（实测 ping / TCP 可达）。
//! 所以发现改成"扫 TCP 端口 + 应用层握手"，全程 **TCP 单播**，不依赖任何组播。
//!
//! ## 工作方式
//! ```text
//!  每台老师电脑：
//!   - libp2p 监听 TCP 4002（HUB_P2P_TCP_PORT 固定，事件同步的真正通道，Noise 加密）
//!   - 握手服务监听 TCP 4001（P2P_PORT，只说"我是谁"）
//!
//!  扫描端                                被扫端 (ip:4001)
//!    │── TCP connect ──────────────────────►│
//!    │── HELLO {node_id, pubkey, 昵称, 班级, 我的libp2p地址} ──►│
//!    │◄─ HELLO_ACK {同结构} ────────────────│
//!    │  校验：proto / pubkey→node_id 自洽     │
//!    ▼                                        ▼
//!  得到 PeerAddr（含对方 libp2p 地址）    也记下扫描端（双向发现）
//! ```
//! 拿到 PeerAddr 之后：
//! - 已信任（在 peers.json）→ 更新 last_seen/last_addr → `swarm.dial(对方的 libp2p 地址)`；
//! - 陌生 → 记入 `pending_peers.json`（TOFU），状态栏提示老师确认，**不自动同步**。
//!
//! ## 安全边界
//! 握手是**明文 JSON**：只交换身份元数据，不承载学生数据；数据通道由 libp2p Noise
//! 加密、事件由 Ed25519 签名。`node_id` 是公钥自认证导出的 PeerId，握手时校验二者
//! 自洽，假冒他人会在这里现形；TOFU 首次钉住密钥，之后冒名会表现为"陌生 peer"。
//!
//! ## 为什么不扫 65k 地址
//! 网段掩码小于 /24 时（如 /16），扫描量会爆炸；家里/学校常见就是 /24，
//! 所以**一律收敛到本机所在 /24**（254 个地址），配合 300ms 连接超时 + 64 并发，
//! 一轮全扫 1~3 秒内完成。

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};
use tokio::time::timeout;

use crate::p2p::identity::TeacherIdentity;
use crate::p2p::peers::PeerStore;

/// 握手/发现端口（对端在这里等 HELLO）。
pub const P2P_PORT: u16 = 4001;
/// 握手协议版本（不兼容时抬版本号，双方各自拒绝旧版）。
pub const PROTO_VERSION: u16 = 1;
/// 单个地址的 TCP 连接超时：局域网内 RTT <1ms，300ms 足够宽容且不拖慢整轮扫描。
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
/// 握手读/写超时：连上之后对方必须在 800ms 内回应。
const HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(800);
/// 并发连接上限：/24 = 254 个地址，64 并发一轮 1~2 秒，也不会把学校交换机打挂。
const MAX_CONCURRENT: usize = 64;
/// 定时重扫间隔（适应 DHCP 换 IP、同事开关机）。
pub const RESCAN_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// 一个网段最多扫多少个地址（/24 = 254；防御性上限，防止异常掩码把扫描放大）。
const MAX_SCAN_HOSTS: usize = 254;

/// 握手消息（HELLO 与 HELLO_ACK 同构，靠方向区分）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// 协议版本。
    pub proto: u16,
    /// 发送方 PeerId（由 pubkey 自认证导出）。
    pub node_id: String,
    /// 发送方 Ed25519 公钥（protobuf 编码 hex）。
    pub pubkey: String,
    /// 老师昵称。
    #[serde(default)]
    pub display_name: String,
    /// 教哪些班（班级同步键）。
    #[serde(default)]
    pub class_keys: Vec<String>,
    /// 发送方 libp2p 监听地址（multiaddr 字符串），扫描端据此真正拨号同步。
    #[serde(default)]
    pub libp2p_addrs: Vec<String>,
    /// 发送时间（RFC3339，排障用）。
    #[serde(default)]
    pub sent_at: String,
}

impl Hello {
    /// 用本机身份构造 HELLO/HELLO_ACK。
    pub fn from_identity(
        identity: &TeacherIdentity,
        display_name: &str,
        class_keys: &[String],
        libp2p_addrs: Vec<String>,
    ) -> Self {
        Self {
            proto: PROTO_VERSION,
            node_id: identity.peer_id().to_string(),
            pubkey: hex::encode(identity.pub_key()),
            display_name: display_name.to_string(),
            class_keys: class_keys.to_vec(),
            libp2p_addrs,
            sent_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// 校验消息自洽：版本对、公钥能解析、公钥导出的 PeerId 与声明的 node_id 一致。
    ///
    /// 这一步是"假冒他人现形"的关键：node_id 不是随便填的名字，它由公钥唯一决定。
    pub fn validate(&self) -> Result<()> {
        if self.proto != PROTO_VERSION {
            anyhow::bail!("握手协议版本不符：本机 v{PROTO_VERSION}，对方 v{}", self.proto);
        }
        let bytes = hex::decode(&self.pubkey).context("对方 pubkey 不是合法 hex")?;
        let key = libp2p_identity::PublicKey::try_decode_protobuf(&bytes)
            .context("对方 pubkey 无法解析")?;
        let derived = key.to_peer_id().to_string();
        if derived != self.node_id {
            anyhow::bail!(
                "对方身份不自洽：node_id={} 但公钥导出 {derived}",
                self.node_id
            );
        }
        Ok(())
    }
}

/// 一次成功握手的产物：一位"可能存在"的同事。
#[derive(Debug, Clone, PartialEq)]
pub struct PeerAddr {
    pub node_id: String,
    pub pubkey: String,
    pub display_name: String,
    pub class_keys: Vec<String>,
    /// 对方的 libp2p multiaddr（同步数据真正拨的地址）。
    pub libp2p_addrs: Vec<String>,
    /// 发现通道的来源（ip:4001），排障与展示用。
    pub ip: IpAddr,
    pub port: u16,
    pub last_seen: String,
}

impl PeerAddr {
    fn from_hello(hello: Hello, ip: IpAddr, port: u16) -> Self {
        Self {
            node_id: hello.node_id,
            pubkey: hello.pubkey,
            display_name: hello.display_name,
            class_keys: hello.class_keys,
            libp2p_addrs: hello.libp2p_addrs,
            ip,
            port,
            last_seen: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// 转成名册记录。
    pub fn to_record(&self) -> crate::p2p::peers::PeerRecord {
        crate::p2p::peers::PeerRecord {
            node_id: self.node_id.clone(),
            pubkey: self.pubkey.clone(),
            display_name: self.display_name.clone(),
            last_addr: self.libp2p_addrs.first().cloned().unwrap_or_default(),
            last_seen: self.last_seen.clone(),
            class_keys: self.class_keys.clone(),
        }
    }

    /// 自己是不是这条记录的主人（跳过本机）。
    pub fn is_self(&self, my_peer_id: &str) -> bool {
        self.node_id == my_peer_id
    }
}

// ===================== 本机网段枚举 =====================

/// 本机所有**非回环 IPv4** 的 `(地址, 掩码前缀长度)`。
///
/// 用 `if-addrs` 枚举网卡（Windows/macOS/Linux 通吃，且带掩码）。
pub fn local_ipv4s() -> Vec<(Ipv4Addr, u8)> {
    let mut out = Vec::new();
    match if_addrs::get_if_addrs() {
        Ok(ifaces) => {
            for iface in ifaces {
                if let if_addrs::IfAddr::V4(v4) = iface.addr {
                    if v4.ip.is_loopback() || v4.ip.is_unspecified() {
                        continue;
                    }
                    out.push((v4.ip, v4.prefixlen));
                }
            }
        }
        Err(e) => tracing::warn!("枚举网卡失败：{e}（本次跳过扫描）"),
    }
    out
}

/// 由 `(地址, 前缀)` 算出要扫描的主机地址列表。
///
/// - 前缀 < 24 时收敛到本机所在的 /24（防止 /8、/16 把扫描放大成几万个地址）；
/// - 前缀 > 24（如 /30 点对点链路）按实际可用主机数扫；
/// - 始终剔除本机地址与网络/广播地址。
pub fn hosts_in_subnet(ip: Ipv4Addr, prefix: u8) -> Vec<Ipv4Addr> {
    let prefix = prefix.min(32);
    // 小于 /24 的一律按 /24 扫（以本机所在 /24 为准）。
    let effective = prefix.clamp(24, 30);
    // effective ∈ [24, 30]，移位量 ∈ [2, 8]，不会溢出。
    let mask = u32::MAX << (32 - effective);
    let ip_int = u32::from(ip);
    let network = ip_int & mask;
    let broadcast = network | !mask;
    let total = (broadcast - network).saturating_sub(1) as usize; // 去掉网络/广播
    let count = total.min(MAX_SCAN_HOSTS);

    let mut hosts = Vec::with_capacity(count);
    for i in 1..=count as u32 {
        let candidate = Ipv4Addr::from(network + i);
        if candidate != ip {
            hosts.push(candidate);
        }
    }
    hosts
}

// ===================== 扫描（客户端） =====================

/// 扫一遍本机所在网段，找出所有开着发现端口的同事。
///
/// - 每个地址：TCP connect（300ms 超时）→ 握手（800ms 超时）→ 校验；
/// - 连不上/握手失败/校验不过 → **静默跳过**（那只是"这里没有同事"）；
/// - `my_peer_id`：跳过本机；
/// - `port_override`：`Some(p)` 时只扫这个端口（单测用 127.0.0.1 随机端口），
///   `None` 时扫 [`P2P_PORT`]，且只扫每张网卡的 /24。
pub async fn scan_lan_peers(
    my_peer_id: &str,
    identity: &TeacherIdentity,
    display_name: &str,
    class_keys: &[String],
    my_addrs: Vec<String>,
    port_override: Option<u16>,
) -> Vec<PeerAddr> {
    // 1) 目标地址集合。
    let mut targets: Vec<(IpAddr, u16)> = Vec::new();
    match port_override {
        Some(p) => {
            // 单测/手动模式：只打本机回环，便于确定性测试。
            targets.push((IpAddr::V4(Ipv4Addr::LOCALHOST), p));
        }
        None => {
            let mut seen = BTreeSet::new();
            for (ip, prefix) in local_ipv4s() {
                for host in hosts_in_subnet(ip, prefix) {
                    if seen.insert(host) {
                        targets.push((IpAddr::V4(host), P2P_PORT));
                    }
                }
            }
            tracing::info!(targets = targets.len(), "开始扫描网段内的同事节点");
        }
    }
    if targets.is_empty() {
        return Vec::new();
    }

    // 2) 并发探测（Semaphore 限流）。
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT));
    let hello = Hello::from_identity(identity, display_name, class_keys, my_addrs);
    let mut tasks = Vec::with_capacity(targets.len());
    for (ip, port) in targets {
        let permit = Arc::clone(&sem);
        let hello = hello.clone();
        let my = my_peer_id.to_string();
        tasks.push(tokio::spawn(async move {
            let _permit = permit.acquire_owned().await.ok()?;
            probe_once(SocketAddr::new(ip, port), &hello, &my).await
        }));
    }

    // 3) 收集结果。
    let mut found = Vec::new();
    for t in tasks {
        if let Ok(Some(peer)) = t.await {
            tracing::info!(
                node_id = %peer.node_id,
                teacher = %peer.display_name,
                ip = %peer.ip,
                "扫描发现同事"
            );
            found.push(peer);
        }
    }
    found
}

/// 与对端做一次 HELLO / HELLO_ACK 握手（换行分隔 JSON）。
async fn handshake(
    stream: &mut tokio::net::TcpStream,
    hello: &Hello,
) -> Result<Hello> {
    let mut line = serde_json::to_vec(hello).context("序列化 HELLO 失败")?;
    line.push(b'\n');
    timeout(HANDSHAKE_TIMEOUT, stream.write_all(&line))
        .await
        .context("发送 HELLO 超时")?
        .context("发送 HELLO 失败")?;

    let ack = timeout(HANDSHAKE_TIMEOUT, read_hello_line(stream))
        .await
        .context("等待 HELLO_ACK 超时")??;
    ack.validate().context("HELLO_ACK 校验失败")?;
    Ok(ack)
}

/// 从流里读一行 JSON 并解析（最多 16KiB，防对端灌垃圾）。
async fn read_hello_line(stream: &mut tokio::net::TcpStream) -> Result<Hello> {
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        let n = stream.read(&mut byte).await.context("读取握手数据失败")?;
        if n == 0 {
            anyhow::bail!("对端提前关闭连接");
        }
        if byte[0] == b'\n' {
            break;
        }
        buf.push(byte[0]);
        if buf.len() > 16 * 1024 {
            anyhow::bail!("握手消息超长");
        }
    }
    serde_json::from_slice(&buf).context("HELLO 不是合法 JSON")
}

/// 对单个地址做一次"连接 + 握手"；失败返回 None（那只是"这里没有同事"）。
async fn probe_once(addr: SocketAddr, hello: &Hello, my_peer_id: &str) -> Option<PeerAddr> {
    let mut stream = timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr))
        .await
        .ok()?
        .ok()?;
    match handshake(&mut stream, hello).await {
        Ok(ack) => {
            if ack.node_id == my_peer_id {
                return None; // 扫到了自己（比如本机另一块网卡的地址）
            }
            Some(PeerAddr::from_hello(ack, addr.ip(), addr.port()))
        }
        Err(e) => {
            // 单个 IP 失败是常态（那是一台普通电脑/打印机），不报错。
            tracing::debug!(%addr, err = %e, "握手未成功，跳过");
            None
        }
    }
}

/// 直接连某台机器做握手（"手动添加同事"入口用）。
///
/// 与扫描的唯一区别：失败要**报出来**——老师亲手填的地址，连不上必须给个说法。
pub async fn probe_peer(
    addr: SocketAddr,
    identity: &TeacherIdentity,
    display_name: &str,
    class_keys: &[String],
    my_addrs: Vec<String>,
) -> Result<PeerAddr> {
    let hello = Hello::from_identity(identity, display_name, class_keys, my_addrs);
    let mut stream = timeout(CONNECT_TIMEOUT * 3, tokio::net::TcpStream::connect(addr))
        .await
        .context("连接超时（对方不在线？端口没放行？）")?
        .context("连接失败")?;
    let ack = handshake(&mut stream, &hello)
        .await
        .context("握手失败（对方不是本系统的节点？）")?;
    Ok(PeerAddr::from_hello(ack, addr.ip(), addr.port()))
}

// ===================== 握手服务（被扫端） =====================

/// 握手服务的事件：对端来打过招呼了（由消费方决定记 pending 还是直接 dial）。
pub type Discovered = PeerAddr;

/// 启动握手服务，返回 `Discovered` 事件的接收端。
///
/// - `bind_port`：通常 [`P2P_PORT`]；测试/端口被占时传 0（随机，地址从返回值拿）；
/// - `my_addrs`：本机 libp2p 监听地址（HELLO_ACK 里告诉对方来哪同步）；
/// - 服务启动失败（端口被占等）**不算致命**：返回 Err，由调用方降级
///   （别人扫不到我们，但我们还能扫别人 + 主动连 last_addr）。
pub async fn serve_handshake(
    identity: Arc<TeacherIdentity>,
    display_name: String,
    class_keys: Vec<String>,
    my_addrs: Arc<std::sync::RwLock<Vec<String>>>,
    bind_port: u16,
) -> Result<(SocketAddr, mpsc::Receiver<Discovered>)> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", bind_port))
        .await
        .with_context(|| format!("握手端口 {bind_port} 绑定失败"))?;
    let local = listener.local_addr().context("获取握手端口失败")?;
    tracing::info!(addr = %local, "发现层握手服务已启动（等待同事扫描）");

    let (tx, rx) = mpsc::channel::<Discovered>(64);
    tokio::spawn(async move {
        loop {
            let Ok((stream, peer_ip)) = listener.accept().await else {
                tracing::warn!("握手服务 accept 失败，退出");
                return;
            };
            let identity = Arc::clone(&identity);
            let name = display_name.clone();
            let keys = class_keys.clone();
            let addrs = Arc::clone(&my_addrs);
            let tx = tx.clone();
            tokio::spawn(async move {
                if let Some(hello) =
                    serve_one(stream, peer_ip.ip(), &identity, &name, &keys, &addrs).await
                {
                    // 双向发现：对方扫到了我们，我们也就知道了对方。
                    let _ = tx
                        .send(PeerAddr::from_hello(hello, peer_ip.ip(), peer_ip.port()))
                        .await;
                }
            });
        }
    });
    Ok((local, rx))
}

/// 处理一次入站握手：读对方 HELLO → 校验 → 回自己的 HELLO_ACK。
///
/// 返回 `Some(对方HELLO)` = 握手成功（双向发现）；
/// `None` = 连接是端口扫描器/扫错的人，静默忽略（不打日志级别、不报错）。
async fn serve_one(
    mut stream: tokio::net::TcpStream,
    peer_ip: IpAddr,
    identity: &TeacherIdentity,
    display_name: &str,
    class_keys: &[String],
    my_addrs: &Arc<std::sync::RwLock<Vec<String>>>,
) -> Option<Hello> {
    let _ = peer_ip; // 日志由调用方带
    let hello = timeout(HANDSHAKE_TIMEOUT, read_hello_line(&mut stream))
        .await
        .ok()?
        .ok()?;
    hello.validate().ok()?;

    // 回 ACK 前重新拿一次监听地址（刚启动时可能还没就绪）。
    let addrs = my_addrs.read().map(|a| a.clone()).unwrap_or_default();
    let ack = Hello::from_identity(identity, display_name, class_keys, addrs);
    let mut line = serde_json::to_vec(&ack).ok()?;
    line.push(b'\n');
    timeout(HANDSHAKE_TIMEOUT, stream.write_all(&line))
        .await
        .ok()?
        .ok()?;

    Some(hello)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn identity_in(dir: &Path) -> TeacherIdentity {
        TeacherIdentity::load_or_create(dir).expect("identity")
    }

    #[test]
    fn test_hosts_in_subnet_caps_and_excludes_self() {
        // 常规 /24：253 个（去掉自己），不含网络/广播地址。
        let hosts = hosts_in_subnet(Ipv4Addr::new(192, 168, 1, 105), 24);
        assert_eq!(hosts.len(), 253);
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 105)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 0)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 255)));

        // 掩码比 /24 还大（/16）：收敛到本机所在 /24，不扫 65k。
        let hosts16 = hosts_in_subnet(Ipv4Addr::new(10, 1, 2, 3), 16);
        assert!(hosts16.len() <= 254);
        assert!(hosts16.contains(&Ipv4Addr::new(10, 1, 2, 1)));

        // /30 点对点：只有 2 个可用地址，去掉自己剩 1。
        let hosts30 = hosts_in_subnet(Ipv4Addr::new(192, 168, 1, 1), 30);
        assert_eq!(hosts30, vec![Ipv4Addr::new(192, 168, 1, 2)]);
    }

    #[test]
    fn test_hello_validate_rejects_impersonation() {
        let dir = tempfile::tempdir().unwrap();
        let alice = identity_in(dir.path());
        let ok = Hello::from_identity(&alice, "张老师", &["五(3)".to_string()], vec![]);
        assert!(ok.validate().is_ok(), "自洽的 HELLO 必须通过");

        // 冒充：换成别人的 node_id（node_id 由公钥决定，必然对不上）。
        let mut fake = ok.clone();
        fake.node_id = "12D3KooWImpostor".to_string();
        assert!(fake.validate().is_err(), "node_id 与公钥不一致必须被拒");

        // 版本不符。
        let mut old = ok.clone();
        old.proto = 99;
        assert!(old.validate().is_err());

        // 坏公钥。
        let mut bad = ok;
        bad.pubkey = "zz".to_string();
        assert!(bad.validate().is_err());
    }

    /// 端到端：扫描端 → 服务端（127.0.0.1 随机端口）握手往返。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_scan_finds_peer_on_localhost() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let alice = Arc::new(identity_in(dir_a.path()));
        let bob = Arc::new(identity_in(dir_b.path()));

        // B 起握手服务（随机端口，端口从返回值拿），声明自己的 libp2p 地址。
        let b_addrs = Arc::new(std::sync::RwLock::new(vec![
            "/ip4/192.168.1.50/tcp/4002".to_string(),
        ]));
        let (b_addr, mut rx) = serve_handshake(
            Arc::clone(&bob),
            "李老师".to_string(),
            vec!["四(2)".to_string()],
            Arc::clone(&b_addrs),
            0, // 随机端口
        )
        .await
        .expect("B 起握手服务");
        let b_port = b_addr.port();

        // A 扫 127.0.0.1 的那个端口。
        let found = scan_lan_peers(
            alice.peer_id(),
            &alice,
            "张老师",
            &["五(3)".to_string()],
            vec!["/ip4/192.168.1.10/tcp/4002".to_string()],
            Some(b_port),
        )
        .await;
        assert_eq!(found.len(), 1, "应扫到 B");
        let peer = &found[0];
        assert_eq!(peer.node_id, bob.peer_id(), "扫到的必须是 B");
        assert_eq!(peer.display_name, "李老师");
        assert_eq!(peer.class_keys, vec!["四(2)"]);
        assert!(
            peer.libp2p_addrs.contains(&"/ip4/192.168.1.50/tcp/4002".to_string()),
            "ACK 里要带 B 的 libp2p 地址：{:?}",
            peer.libp2p_addrs
        );

        // 双向发现：B 的服务端也收到了 A 的 HELLO。
        let seen = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("B 应收到 A 的握手");
        assert_eq!(seen.unwrap().node_id, alice.peer_id());
    }

    /// 对端不说话（比如是台打印机）→ 握手超时，扫描端静默跳过，不 panic。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_scan_skips_silent_host() {
        let dir = tempfile::tempdir().unwrap();
        let alice = identity_in(dir.path());
        // 起一个"收了连接但一言不发"的假服务。
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                if let Ok((s, _)) = listener.accept().await {
                    // 故意不读不写，握着连接晾着对方。
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    drop(s);
                }
            }
        });

        let found = scan_lan_peers(
            alice.peer_id(),
            &alice,
            "张老师",
            &[],
            vec![],
            Some(port),
        )
        .await;
        assert!(found.is_empty(), "哑主机必须被静默跳过");
    }
}

// ===================== 发现循环（服务 + 扫描 + 信任） =====================

/// 发现层运行配置（测试可以换端口/关全网扫描）。
#[derive(Debug, Clone, Copy)]
pub struct DiscoveryConfig {
    /// 握手服务端口；`0` = 随机（测试用）。
    pub port: u16,
    /// 是否做定时全网扫描。测试传 `false`（单测里没有真实局域网）。
    pub scan_enabled: bool,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            port: P2P_PORT,
            scan_enabled: true,
        }
    }
}

/// 把发现层完整跑起来（启动后由 `main::start_p2p` 调一次）：
///
/// 1. **握手服务**：等同事扫我们（双向发现）；
/// 2. **启动直连**：peers.json 里的 `last_addr` 立刻拨一遍（毫秒级，比扫描快）；
/// 3. **扫描循环**：启动后异步扫一轮 + 每 [`RESCAN_INTERVAL`] 重扫一次 +
///    `rescan.notify_one()` 手动触发（适应 DHCP 换 IP / 新同事上线）；
/// 4. **信任分流**：已信任 → 更新 last_seen/last_addr 并拨号同步；
///    陌生 → 记入待确认名单（TOFU），老师确认前**不**同步。
///
/// 任何一步失败都只降级、不致命：握手端口被占 → 别人扫不到我们但我们还能扫别人；
/// 网卡枚举失败 → 本轮跳过；没有发现任何同事 → 纯本地模式照常。
pub async fn run_discovery(
    node: Arc<crate::p2p::node::P2pNode>,
    identity: Arc<TeacherIdentity>,
    store: Arc<PeerStore>,
    display_name: String,
    rescan: Arc<tokio::sync::Notify>,
    cfg: DiscoveryConfig,
) {
    // ── 1. 握手服务（被扫端）──
    let (inbound_tx, mut inbound_rx) = mpsc::channel::<Discovered>(64);
    match serve_handshake(
        Arc::clone(&identity),
        display_name.clone(),
        node.class_keys(),
        node.my_addrs_arc(),
        cfg.port,
    )
    .await
    {
        Ok((addr, mut server_rx)) => {
            tracing::info!(addr = %addr, "同事可以通过 TCP 扫描发现本机");
            // 把服务端发现的事件并进同一条消费通道。
            tokio::spawn(async move {
                while let Some(peer) = server_rx.recv().await {
                    if inbound_tx.send(peer).await.is_err() {
                        return;
                    }
                }
            });
        }
        Err(e) => {
            // 不是致命错误：我们还能扫别人、还能直连 last_addr。
            tracing::warn!("握手服务启动失败（{e:#}）：别人扫不到本机，但本机仍可扫描/直连同事");
        }
    }

    // ── 2. 启动直连：last_addr 毫秒级恢复，不等扫描 ──
    for rec in store.trusted() {
        if rec.last_addr.is_empty() {
            continue;
        }
        tracing::info!(teacher = %rec.display_name, addr = %rec.last_addr, "尝试直连已知同事");
        if let Err(e) = node.dial_peer(&rec.last_addr, &rec.node_id) {
            tracing::debug!(node_id = %rec.node_id, "直连已知同事入队失败：{e:#}");
        }
    }

    // ── 3. 扫描循环 + 事件消费 ──
    let mut tick = tokio::time::interval(RESCAN_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // 启动后先扫一轮（interval 的首跳立即触发）；任务内部会等 libp2p 地址就绪。
    let mut startup_scan = tokio::time::interval(Duration::from_secs(5));
    startup_scan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut scanned_once = !cfg.scan_enabled;

    loop {
        tokio::select! {
            peer = inbound_rx.recv() => {
                let Some(peer) = peer else {
                    tracing::info!("发现事件通道关闭，发现层退出");
                    return;
                };
                handle_discovered(&node, &store, peer).await;
            }
            _ = rescan.notified() => {
                if cfg.scan_enabled {
                    scan_and_handle(&node, &identity, &store, &display_name).await;
                }
            }
            _ = startup_scan.tick(), if !scanned_once => {
                scanned_once = true;
                if cfg.scan_enabled {
                    // 启动后的第一轮全网扫描：补齐新同事、适应 DHCP 换 IP。
                    tokio::spawn({
                        let node = Arc::clone(&node);
                        let identity = Arc::clone(&identity);
                        let store = Arc::clone(&store);
                        let display_name = display_name.clone();
                        async move {
                            // 等"我的 libp2p 地址"就绪（最多 ~10s），否则对方拿到空地址。
                            for _ in 0..20 {
                                if !node.my_addrs().is_empty() {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(500)).await;
                            }
                            scan_and_handle(&node, &identity, &store, &display_name).await;
                        }
                    });
                }
            }
            _ = tick.tick() => {
                // 定时轻量重扫（同事开关机/DHCP 换 IP）。
                if cfg.scan_enabled {
                    scan_and_handle(&node, &identity, &store, &display_name).await;
                }
                // 顺手归档长期未见的同事。
                match store.prune() {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(archived = n, "已归档长期未见的同事"),
                    Err(e) => tracing::warn!("归档同事失败：{e:#}"),
                }
            }
        }
    }
}

/// 处理一位新发现的同事：信任 → 直连同步；陌生 → TOFU 待确认。
async fn handle_discovered(
    node: &Arc<crate::p2p::node::P2pNode>,
    store: &Arc<PeerStore>,
    peer: Discovered,
) {
    if peer.is_self(node.peer_id()) {
        return; // 自己
    }
    let rec = peer.to_record();
    if store.is_trusted(&peer.node_id) {
        if let Err(e) = store.touch_trusted(&rec) {
            tracing::warn!(node_id = %peer.node_id, "更新同事记录失败：{e:#}");
        }
        if rec.last_addr.is_empty() {
            tracing::debug!(node_id = %rec.node_id, "同事未提供 libp2p 地址，跳过拨号");
        } else if let Err(e) = node.dial_peer(&rec.last_addr, &rec.node_id) {
            tracing::debug!(node_id = %rec.node_id, "拨号同事失败：{e:#}");
        }
        return;
    }

    // 陌生同事：TOFU——只登记，不连接、不同步，等老师确认。
    match store.record_pending(&rec) {
        Ok(true) => tracing::info!(
            node_id = %peer.node_id,
            teacher = %peer.display_name,
            "发现新同事（待老师确认后才会同步）"
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!("记录待确认同事失败：{e:#}"),
    }
}

/// 跑一轮全网扫描并处理结果。
async fn scan_and_handle(
    node: &Arc<crate::p2p::node::P2pNode>,
    identity: &Arc<TeacherIdentity>,
    store: &Arc<PeerStore>,
    display_name: &str,
) {
    let started = std::time::Instant::now();
    let found = scan_lan_peers(
        node.peer_id(),
        identity,
        display_name,
        &node.class_keys(),
        node.my_addrs(),
        None,
    )
    .await;
    tracing::info!(found = found.len(), elapsed_ms = started.elapsed().as_millis() as u64, "网段扫描完成");
    for peer in found {
        handle_discovered(node, store, peer).await;
    }
}
