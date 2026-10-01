//! # P2P 节点：TCP 扫描发现 + 按班级订阅 + 信任闸门
//!
//! 这一层很薄——重活（libp2p swarm、gossipsub、验签、幂等落库）全在复用来的 `hub-p2p`
//! 里。这里做五件 homework 特有的事：
//!
//! 1. **注入本机身份**：`./data/identity.key` 的长期密钥，重启后 PeerId 不变；
//! 2. **按班级订阅**：只订阅本机老师教的 `class-{班级key}`，别人的班一个不订；
//! 3. **信任闸门**：把 peers.json 的名单喂给 libp2p，名单外的 PeerId 连上即断
//!    （入站也拦，否则 TOFU 就是摆设）；
//! 4. **发现层**：学校拦 UDP/组播，mDNS 关掉，改用 [`crate::p2p::discovery`] 的
//!    TCP 扫描 + 应用层握手（握手服务 + 扫描循环都从 [`P2pNode::start`] 拉起）；
//! 5. **同事可见**：暴露当前连上几个同事，供状态栏显示。
//!
//! 端口约定：**4001** = 握手/发现（明文 JSON，只说"我是谁"），**4002** = libp2p
//! （Noise 加密，学生数据的真正通道）。两个都要能在学校防火墙里放行 TCP 单播。

use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use hub_core::store::SharedStore;
use hub_p2p::{
    EventPayload, HubNode, NodeParams, NodeReq, SignedEvent, TopicResolver, TransportMode,
    TrustedPeers, class_notes_topic, class_topic,
};
use libp2p::multiaddr::Protocol;
use std::str::FromStr;
use tokio::sync::mpsc;

use crate::p2p::identity::TeacherIdentity;
use crate::p2p::sync::{ClassKey, parse_wire_student_id};

/// 上线宣告主题（跨班公共，所有人订阅；只承载"谁在线"，不含学生数据）。
pub use hub_p2p::TOPIC_PRESENCE;

/// libp2p 数据通道的固定 TCP 端口（通过环境变量 `HUB_P2P_TCP_PORT` 生效）。
pub const LIBP2P_TCP_PORT: u16 = 4002;

/// 运行中的 P2P 节点句柄。
///
/// 班级列表放在 `RwLock` 里：老师随时会开班，订阅必须能跟着长。
/// 用 `std::sync::RwLock` 而不是 tokio 的——主题解析器（同步闭包）也要读它，
/// 而闭包里不能 await。
pub struct P2pNode {
    node: Arc<HubNode>,
    classes: Arc<RwLock<Vec<ClassKey>>>,
    /// 本机 libp2p 地址（字符串，供握手 ACK 告诉同事"来这连我"）。
    my_addrs: Arc<RwLock<Vec<String>>>,
    /// 信任闸门的共享名单（TOFU 确认后由 worker 动态放行）；None = 不设闸。
    trusted: Option<TrustedPeers>,
    peer_id: String,
}

impl P2pNode {
    /// 启动节点：注入身份、订阅本机班级主题、关 mDNS、上信任闸门，后台跑 swarm。
    ///
    /// `store` 是 **hub.db**（hub-core 的存储，独立于老师的 hw.db）：P2P 事件流水、
    /// 跨节点聚合档案与预警规则都落那里；hw.db 只存老师自己的教务数据。两库分离不共库。
    ///
    /// `trusted`：信任闸门的名单（peers.json 的快照，TOFU 确认后要动态更新）。
    pub async fn start(
        store: SharedStore,
        identity: &TeacherIdentity,
        classes: Vec<ClassKey>,
        // `Some` = 启用信任闸门（生产）；`None` = 不设闸（测试/联调直连）。
        trusted: Option<TrustedPeers>,
    ) -> Result<(Arc<Self>, mpsc::Receiver<SignedEvent>)> {
        let classes = Arc::new(RwLock::new(classes));

        // 主题解析器：离线补齐（周期重传）时把历史事件发回**它本该去的那个班**。
        // 若退回 hub-p2p 的默认实现（全局 schoolhub/grades），对端只订了班级主题，
        // 补齐会静默失效 —— 这正是"A 重启后 B 补不齐"的根因。
        let resolver: TopicResolver = {
            let classes = classes.clone();
            Arc::new(move |payload: &EventPayload| match payload {
                EventPayload::Grade { student_id, .. }
                | EventPayload::Missing { student_id, .. } => {
                    let known = known_keys(&classes);
                    match parse_wire_student_id(student_id, &known).map(|(k, _)| k) {
                        Some(k) => class_topic(&k).to_string(),
                        // 解析不出班级（旧格式事件）就走全局成绩主题，至少不丢。
                        None => hub_p2p::TOPIC_GRADES.to_string(),
                    }
                }
                EventPayload::Note { .. } => hub_p2p::TOPIC_NOTES.to_string(),
                EventPayload::Whiteboard { .. } => hub_p2p::TOPIC_WHITEBOARD.to_string(),
                EventPayload::Presence { .. } => TOPIC_PRESENCE.to_string(),
                // 预警确认：id 里带班级（p2p-{班级key}-…），送回对应班级主题；
                // 认不出班级的确认就不发（宁可不广播，也别撒到全局去）。
                EventPayload::AckWarning { warning_id, .. } => {
                    let known = known_keys(&classes);
                    parse_class_key_from_warning_id(warning_id, &known)
                        .map(|k| class_topic(&k).to_string())
                        // None 时返回空串，publish 侧遇到空主题直接跳过。
                        .unwrap_or_default()
                }
            })
        };

        // 学校拦 UDP/组播：mDNS 关掉；传输只走 TCP（Noise + Yamux）。
        let mode = if std::env::var("HUB_TRANSPORT").is_err() {
            std::env::set_var("HUB_TRANSPORT", "tcp");
            TransportMode::Tcp
        } else {
            TransportMode::from_env()
        };

        let initial_topics = topics_for(&classes.read().expect("class list lock"));
        let params = NodeParams {
            keypair: identity.keypair(),
            topics: initial_topics,
            resolver,
            // mDNS（UDP 5353 组播）在学校网络不可用：发现改走 TCP 扫描（discovery.rs）。
            use_mdns: false,
            trusted: trusted.clone(),
        };
        let (node, rx) = HubNode::spawn_with(store, mode, params)
            .await
            .context("启动 P2P 节点失败")?;

        let peer_id = node.peer_id().to_string();
        let my_addrs = Arc::new(RwLock::new(Vec::new()));
        let node = Arc::new(Self {
            node,
            classes,
            my_addrs,
            trusted,
            peer_id,
        });

        // 后台刷新"我的 libp2p 地址"（刚启动时可能还没就绪，握手 ACK 要用它）。
        {
            let weak = Arc::downgrade(&node);
            tokio::spawn(async move {
                loop {
                    if let Some(n) = weak.upgrade() {
                        let pid = match libp2p::PeerId::from_str(n.peer_id()) {
                            Ok(p) => p,
                            Err(_) => continue, // 理论上不会发生（PeerId 就是我们自己生成的）
                        };
                        let addrs: Vec<String> = n
                            .listen_addrs()
                            .await
                            .into_iter()
                            // 只保留 TCP 地址（学校场景 QUIC/UDP 连不上），并附上
                            // /p2p/<PeerId> 后缀——对方拨号时带身份，省一轮交换。
                            .filter(|a| {
                                a.iter().any(|p| matches!(p, Protocol::Tcp(_)))
                                    && !a.iter().any(|p| matches!(p, Protocol::P2p(_)))
                            })
                            .map(|a| a.with(Protocol::P2p(pid)).to_string())
                            .collect();
                        if !addrs.is_empty() {
                            if let Ok(mut guard) = n.my_addrs.write() {
                                *guard = addrs;
                            }
                        }
                    } else {
                        return; // 节点已释放，刷新任务退出
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            });
        }

        tracing::info!(
            peer = %node.peer_id,
            transport = ?mode,
            classes = %node.class_keys().join(","),
            "P2P 节点已启动（TCP 扫描发现，握手端口 {}）",
            crate::p2p::discovery::P2P_PORT
        );

        Ok((node, rx))
    }

    /// 本机 PeerId。
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// 已连上的同事数（状态栏）。
    pub async fn peer_count(&self) -> usize {
        self.node.peer_count().await
    }

    /// 已连上的同事 PeerId 列表。
    pub async fn connected_peers(&self) -> Vec<String> {
        self.node.connected_peers().await
    }

    /// 已订阅主题快照（排障：确认"我到底订了哪些班"）。
    pub async fn subscribed_topics(&self) -> Vec<String> {
        self.node.subscribed_topics().await
    }

    /// 监听地址（联调/排障；也用于"我的连接信息"展示）。
    pub async fn listen_addrs(&self) -> Vec<libp2p::Multiaddr> {
        self.node.listen_addrs().await
    }

    /// 本机 libp2p 地址快照（字符串，含 /p2p/<PeerId>），握手 ACK 与二维码用它。
    pub fn my_addrs(&self) -> Vec<String> {
        self.my_addrs.read().expect("my_addrs lock").clone()
    }

    /// 本机 libp2p 地址的共享句柄（握手服务实时读它，ACK 永远是最新的）。
    pub fn my_addrs_arc(&self) -> Arc<RwLock<Vec<String>>> {
        Arc::clone(&self.my_addrs)
    }

    /// 信任闸门句柄（TOFU 确认后往里加人，闸门立即放行）；未启用闸门时为 None。
    pub fn trusted_gate(&self) -> Option<TrustedPeers> {
        self.trusted.as_ref().map(Arc::clone)
    }

    /// 本机参与的班级。
    pub fn classes(&self) -> Vec<ClassKey> {
        self.classes.read().expect("class list lock").clone()
    }

    /// 本机班级同步键。
    pub fn class_keys(&self) -> Vec<String> {
        known_keys(&self.classes)
    }

    /// 本机 `class_id` → 班级同步键。
    pub fn key_of(&self, class_id: i32) -> Option<String> {
        self.classes
            .read()
            .expect("class list lock")
            .iter()
            .find(|c| c.class_id == class_id)
            .map(|c| c.key.clone())
    }

    /// 班级同步键 → 本机 `class_id`（收到远端事件时反查）。
    pub fn class_id_of_key(&self, key: &str) -> Option<i32> {
        self.classes
            .read()
            .expect("class list lock")
            .iter()
            .find(|c| c.key == key)
            .map(|c| c.class_id)
    }

    /// 用最新的班级列表替换本地视图，并为**新出现的班**补订阅。
    ///
    /// 返回新订阅的班级键（给日志/测试看）。老师开班后无需重启软件即可同步。
    pub fn refresh_classes(&self, latest: Vec<ClassKey>) -> Vec<String> {
        let mut added: Vec<String> = Vec::new();
        {
            let mut cur = self.classes.write().expect("class list lock");
            for c in &latest {
                if !cur.iter().any(|x| x.class_id == c.class_id) {
                    added.push(c.key.clone());
                }
            }
            *cur = latest;
        }
        for key in &added {
            for topic in [class_topic(key).to_string(), class_notes_topic(key).to_string()] {
                if let Err(e) = self.node.subscribe(&topic) {
                    tracing::warn!(topic, "补订阅班级主题失败：{e:#}");
                }
            }
            tracing::info!(class = %key, "发现新班级，已补订阅该班主题");
        }
        added
    }

    /// 发一条负载到某个**班级**主题（成绩/缺交走这里）。
    pub fn publish_class(&self, class_key: &str, payload: EventPayload) -> Result<()> {
        let topic = class_topic(class_key).to_string();
        self.node.publish(&topic, payload)?;
        Ok(())
    }

    /// 广播一条**调用方已签名**的事件到班级主题（离线事件包场景：
    /// 包里的事件与广播的事件必须是同一条，`event_id` 才能对上幂等表）。
    pub fn publish_class_signed(&self, class_key: &str, event: SignedEvent) -> Result<()> {
        let topic = class_topic(class_key).to_string();
        self.node.publish_signed(&topic, event)?;
        Ok(())
    }

    /// 发一条负载到指定主题（`topic` 为空则跳过，避免误发全局）。
    pub fn publish(&self, topic: &str, payload: EventPayload) -> Result<()> {
        if topic.is_empty() {
            return Ok(());
        }
        self.node.publish(topic, payload)?;
        Ok(())
    }

    /// 拨号一位同事（带身份后缀，libp2p 能直接认出对方是谁）。
    pub fn dial_peer(&self, addr: &str, node_id: &str) -> Result<()> {
        let mut ma: libp2p::Multiaddr = addr
            .parse()
            .with_context(|| format!("无法解析同事地址：{addr}"))?;
        let has_pid = ma.iter().any(|p| matches!(p, Protocol::P2p(_)));
        if !has_pid {
            let pid: libp2p::PeerId = node_id
                .parse()
                .with_context(|| format!("无法解析同事 PeerId：{node_id}"))?;
            ma = ma.with(Protocol::P2p(pid));
        }
        self.node.command(NodeReq::Dial(ma))?;
        Ok(())
    }

    /// 显式拨号一个 multiaddr（联调用）。
    pub fn dial(&self, addr: libp2p::Multiaddr) -> Result<()> {
        self.node.command(NodeReq::Dial(addr))?;
        Ok(())
    }
}

/// 从 `p2p-{班级key}-{学号}-{类型}` 形状的预警 id 里解析班级键（已知键做最长前缀匹配）。
///
/// 确认广播要送回正确的班级主题；认不出来就返回 None（调用方跳过广播）。
pub fn parse_class_key_from_warning_id(warning_id: &str, known: &[String]) -> Option<String> {
    let rest = warning_id.strip_prefix("p2p-")?;
    let mut best: Option<&String> = None;
    for k in known {
        if let Some(tail) = rest.strip_prefix(k.as_str()) {
            if tail.starts_with('-') && best.map(|b| b.len() < k.len()).unwrap_or(true) {
                best = Some(k);
            }
        }
    }
    best.cloned()
}

/// 初始订阅主题：每个班一条成绩/缺交主题 + 一条批注主题，外加公共的上线宣告主题。
fn topics_for(classes: &[ClassKey]) -> Vec<String> {
    let mut topics: Vec<String> = Vec::with_capacity(classes.len() * 2 + 1);
    for c in classes {
        topics.push(class_topic(&c.key).to_string());
        topics.push(class_notes_topic(&c.key).to_string());
    }
    topics.push(TOPIC_PRESENCE.to_string());
    topics
}

/// 取出班级键快照（读锁短持，不放引用出去）。
fn known_keys(classes: &Arc<RwLock<Vec<ClassKey>>>) -> Vec<String> {
    classes
        .read()
        .expect("class list lock")
        .iter()
        .map(|c| c.key.clone())
        .collect()
}
