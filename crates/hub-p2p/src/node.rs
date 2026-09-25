//! # 节点：libp2p + 本地 SQLite + 预警引擎
//!
//! `HubNode` 是每个老师电脑上运行的本机节点：
//! - 通过 gossipsub（跑在 QUIC/TCP 之上）广播本地事件；
//! - 收到远端事件后：验签 → 按 `event_id` 幂等去重 → 落库 → 交给 hub-core 事件总线，
//!   复用 `warning_model` 跑预警（含年级/学段/学科 + 回家作业一致性检测）；
//! - 周期性重传最近事件，覆盖**离线节点补齐**（关机/重启期间漏掉的事件）。
//!
//! ## 现实难点对策
//! 1. **离线补齐**：采用「周期性重传最近 N 条事件」。对端按 `event_id` 幂等去重，
//!    重传天然安全（重复收到被忽略）。局限：非精确增量，旧事件若超出重传窗口需后续
//!    网络再传播；UDP/QUIC 的 0-RTT 重连使补齐更早到达。见 [`Runner::periodic_resend`]。
//! 2. **去重可靠**：`signed_events.event_id` 为主键 + `INSERT ... ON CONFLICT DO NOTHING`，
//!    同一事件被多节点多次转发也只落库一次，绝不重复写入/重复预警。

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::StreamExt;
use libp2p::multiaddr::Protocol;
use libp2p::swarm::Swarm;
use libp2p::Multiaddr;
use tokio::sync::{RwLock, mpsc};
use tokio::time::{interval, MissedTickBehavior};

use hub_core::event_bus::EventBus;
use hub_core::models::{
    DomainEvent, DocId, SignedEventRecord, StudentId, Subject, TeacherNote, UserId, Visibility,
};
use hub_core::store::SharedStore;
use hub_core::trace::{CURRENT_TRACE, trace_from_event};
use hub_core::trace_span;
use hub_core::audit_log;
use tracing::Instrument;

use crate::behaviour::{
    HubBehaviour, HubBehaviourEvent, TOPIC_GRADES, TOPIC_NOTES, TOPIC_WHITEBOARD,
};
use crate::error::Result;
use crate::signed_event::{EventPayload, SignedEvent};
use crate::transport::{TransportMode, build_transport, listen_addrs};

/// 本机接口可发送的命令（成绩提交 / 广播 / 显式拨号 / 订阅班级主题）。交给后台 Runner 处理。
#[derive(Debug, Clone)]
pub enum NodeReq {
    /// 提交一次成绩（构造签名事件 → 存本地 → 广播）。
    SubmitGrade {
        student_id: String,
        subject: String,
        score: f32,
        max_score: f32,
        work_type: String,
    },
    /// 广播任意负载（`topic` 显式指定，调用方负责 topic 隔离）。
    Publish {
        topic: String,
        payload: EventPayload,
    },
    /// 广播一条**已签名**事件（离线事件包场景：调用方本地签名并导出离线包后，
    /// 把同一条事件交给 gossipsub——两个通道共用同一 `event_id`，幂等才不重复）。
    PublishSigned {
        topic: String,
        event: crate::SignedEvent,
    },
    /// 订阅一个主题（运行时按"本机老师教哪些班"动态订阅 `class-{key}`）。
    Subscribe(String),
    /// 退订一个主题（班级不再由本机负责时）。
    Unsubscribe(String),
    /// 显式拨号一个多地址（调试/跨网段直连）。
    Dial(Multiaddr),
}

/// 事件 → 主题解析器：离线补齐（周期重传）时，需要把历史事件重新发回**它原本该去的
/// 那个主题**。默认实现是 `topic_for`（全局 grades/whiteboard/notes）；接入方（如
/// homework 的班级隔离）可传入自己的实现，让成绩/缺交回到 `class-{key}`。
pub type TopicResolver = Arc<dyn Fn(&EventPayload) -> String + Send + Sync>;

/// 受信任的 PeerId 集合（**信任闸门**）。
///
/// `Some(set)` 时，任何建连（无论入站还是出站）只要对端 PeerId 不在集合里就**立即断开**
/// ——学校场景的同事名单由 homework 的 TOFU 信任列表（peers.json）维护，名单外的人
/// 连进来也不能进 gossipsub。`None` = 不设闸门（测试/默认行为，与历史一致）。
pub type TrustedPeers = Arc<std::sync::RwLock<std::collections::BTreeSet<String>>>;

/// [`HubNode::spawn_with`] 的参数包。
///
/// 拆成结构体是因为参数已经到 5 个了，而且后面大概率还会加（连接数上限、中继等）：
/// 位置参数加一个，所有调用方都要改；结构体加字段只影响用到的人。
#[derive(Clone)]
pub struct NodeParams {
    /// 本机长期身份（Ed25519）。重启后 PeerId 不变。
    pub keypair: libp2p_identity::Keypair,
    /// 初始订阅主题（班级隔离时传本机所教班级的 `class-{key}`）。
    pub topics: Vec<String>,
    /// 历史事件重传时的主题解析器。
    pub resolver: TopicResolver,
    /// 是否启用 mDNS 发现。学校网络拦 UDP/组播 → `false`，改用接入方自己的发现层。
    pub use_mdns: bool,
    /// 信任闸门：`Some` 时非名单内 PeerId 的连接会被立即断开。
    pub trusted: Option<TrustedPeers>,
}

impl NodeParams {
    /// 默认参数：随机身份 + 默认全局主题 + mDNS 开 + 无信任闸门（历史行为）。
    pub fn new(keypair: libp2p_identity::Keypair) -> Self {
        Self {
            keypair,
            topics: default_topics(),
            resolver: Arc::new(topic_for),
            use_mdns: true,
            trusted: None,
        }
    }
}

/// 对外可调用的节点句柄（`spawn` 后台运行 Runner 事件循环）。
#[derive(Clone)]
pub struct HubNode {
    req_tx: mpsc::Sender<NodeReq>,
    notify_tx: Arc<mpsc::Sender<SignedEvent>>,
    addrs: Arc<RwLock<Vec<Multiaddr>>>,
    /// 当前已建立连接的同事 PeerId 集合（状态栏"已连 N 位同事"用）。
    peers: Arc<RwLock<std::collections::BTreeSet<String>>>,
    /// 运行时已订阅的主题（幂等订阅、便于日志/断言）。
    topics: Arc<RwLock<std::collections::BTreeSet<String>>>,
    peer_id: String,
}

impl HubNode {
    /// 构建并后台启动节点；返回句柄 + 事件观察者 receiver。
    ///
    /// 身份取 `HUB_P2P_KEY_HEX`（有则用）否则随机生成，mDNS 开启、无信任闸门
    /// （历史行为）。需要**持久身份 + 班级主题隔离 + 自定义发现**的接入方用
    /// [`HubNode::spawn_with`]。
    pub async fn spawn(
        store: SharedStore,
        mode: TransportMode,
    ) -> Result<(Arc<HubNode>, mpsc::Receiver<SignedEvent>)> {
        let params = NodeParams::new(load_identity()?);
        Self::spawn_with(store, mode, params).await
    }

    /// 完整版 spawn：参数见 [`NodeParams`]。
    ///
    /// - `params.keypair`：通常是落盘在 `./data/identity.key` 的 long-term Ed25519 密钥，
    ///   重启后 PeerId 不变，离线补齐/事件归属才稳定；
    /// - `params.topics`：初始订阅列表（班级隔离时传本机所教班级的 `class-{key}`）；
    /// - `params.resolver`：历史事件重传时"该发回哪个主题"的解析函数；
    /// - `params.use_mdns`：学校网络拦 UDP/组播时传 `false`（发现层由接入方实现）；
    /// - `params.trusted`：信任闸门，名单外的 PeerId 连上即断。
    ///
    /// 初始订阅为空也合法：之后可用 [`HubNode::subscribe`] 动态加。
    pub async fn spawn_with(
        store: SharedStore,
        mode: TransportMode,
        params: NodeParams,
    ) -> Result<(Arc<HubNode>, mpsc::Receiver<SignedEvent>)> {
        let (req_tx, req_rx) = mpsc::channel(256);
        let (notify_tx, notify_rx) = mpsc::channel(256);

        // 事件总线消费者：hub-core 完成持久化 + 预警模型。
        let (events, bus_rx) = EventBus::new();
        {
            let store = store.clone();
            tokio::spawn(async move { EventBus::run(bus_rx, store).await });
        }

        let swarm = build_swarm(params.keypair.clone(), mode, &params.topics, params.use_mdns)?;
        let addrs = Arc::new(RwLock::new(Vec::new()));
        let peers = Arc::new(RwLock::new(std::collections::BTreeSet::new()));
        let sub_topics = Arc::new(RwLock::new(params.topics.iter().cloned().collect()));
        let peer_id = params.keypair.public().to_peer_id().to_string();

        let node = Arc::new(HubNode {
            req_tx: req_tx.clone(),
            notify_tx: Arc::new(notify_tx),
            addrs: addrs.clone(),
            peers: peers.clone(),
            topics: sub_topics.clone(),
            peer_id: peer_id.clone(),
        });

        let runner = Runner {
            swarm,
            store,
            events,
            keypair: params.keypair,
            mode,
            req_rx,
            notify_tx: node.notify_tx.clone(),
            addrs,
            peers,
            topics: sub_topics,
            resolver: params.resolver,
            trusted: params.trusted,
            peer_id,
        };
        let pid = runner.peer_id.clone();
        tokio::spawn(async move {
            if let Err(e) = runner.run().await {
                tracing::error!(peer = %pid, "p2p runner exited with error: {e:#}");
            }
        });
        Ok((node, notify_rx))
    }

    /// 本机接口：把命令交给节点事件循环（后台 Runner）处理。
    pub fn command(&self, req: NodeReq) -> Result<()> {
        Ok(self.req_tx.try_send(req)?)
    }

    /// 提交一次成绩，等价于 `NodeReq::SubmitGrade`。
    pub async fn submit_grade(
        &self,
        student_id: &str,
        subject: &str,
        score: f32,
        max_score: f32,
        work_type: &str,
    ) -> Result<()> {
        self.command(NodeReq::SubmitGrade {
            student_id: student_id.to_string(),
            subject: subject.to_string(),
            score,
            max_score,
            work_type: work_type.to_string(),
        })
    }

    /// 广播一条负载到 `topic`（构造签名事件 → 后台落库 → 广播）。
    pub fn publish(&self, topic: &str, payload: EventPayload) -> Result<()> {
        self.command(NodeReq::Publish {
            topic: topic.to_string(),
            payload,
        })
    }

    /// 广播一条**调用方已签名**的事件（落库 → 广播）。
    ///
    /// 为什么需要它：离线事件包（AP 隔离兜底）要求"包里的事件"与"gossipsub
    /// 广播的事件"是**同一条**（同一个 `event_id`），否则同一笔成绩会经两个
    /// 通道各算一次。调用方先在本地签名、导出离线包，再把同一条事件交到这里。
    pub fn publish_signed(&self, topic: &str, event: crate::SignedEvent) -> Result<()> {
        self.command(NodeReq::PublishSigned {
            topic: topic.to_string(),
            event,
        })
    }

    /// 订阅一个主题（幂等）：本机老师新教一个班时调一次即可。
    pub fn subscribe(&self, topic: &str) -> Result<()> {
        self.command(NodeReq::Subscribe(topic.to_string()))
    }

    /// 退订一个主题。
    pub fn unsubscribe(&self, topic: &str) -> Result<()> {
        self.command(NodeReq::Unsubscribe(topic.to_string()))
    }

    /// 本节点身份 PeerId。
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// 运行中已监听的地址快照（判断是否含 `quic-v1` 段）。
    pub async fn listen_addrs(&self) -> Vec<Multiaddr> {
        self.addrs.read().await.clone()
    }

    /// 已建立连接的同事 PeerId 列表（状态栏"已连 N 位同事"）。
    pub async fn connected_peers(&self) -> Vec<String> {
        self.peers.read().await.iter().cloned().collect()
    }

    /// 已建立连接的同事数量。
    pub async fn peer_count(&self) -> usize {
        self.peers.read().await.len()
    }

    /// 运行时已订阅的主题列表。
    pub async fn subscribed_topics(&self) -> Vec<String> {
        self.topics.read().await.iter().cloned().collect()
    }
}

/// 默认订阅主题（与历史行为一致：三类全局主题）。
fn default_topics() -> Vec<String> {
    vec![
        TOPIC_GRADES.to_string(),
        TOPIC_NOTES.to_string(),
        TOPIC_WHITEBOARD.to_string(),
    ]
}

/// 后台事件循环，独占 `Swarm`。
struct Runner {
    swarm: Swarm<HubBehaviour>,
    store: SharedStore,
    events: EventBus,
    keypair: libp2p_identity::Keypair,
    mode: TransportMode,
    req_rx: mpsc::Receiver<NodeReq>,
    notify_tx: Arc<mpsc::Sender<SignedEvent>>,
    addrs: Arc<RwLock<Vec<Multiaddr>>>,
    peers: Arc<RwLock<std::collections::BTreeSet<String>>>,
    topics: Arc<RwLock<std::collections::BTreeSet<String>>>,
    resolver: TopicResolver,
    /// 信任闸门：`Some` 时名单外的 PeerId 建连即断（入站/出站都拦）。
    trusted: Option<TrustedPeers>,
    peer_id: String,
}

impl Runner {
    pub async fn run(mut self) -> Result<()> {
        tracing::info!(peer = %self.peer_id, mode = ?self.mode, "hub-p2p runner starting");
        for addr in listen_addrs(self.mode) {
            match self.swarm.listen_on(addr) {
                Ok(_) => {}
                Err(e) => tracing::warn!("listen_on failed: {e}"),
            }
        }

        // 周期性重传（离线补齐，15s 一次，便于测试与快速收敛）。
        let mut resend = interval(Duration::from_secs(15));
        resend.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                Some(event) = self.swarm.next() => {
                    self.on_swarm_event(event).await;
                }
                Some(req) = self.req_rx.recv() => {
                    if let Err(e) = self.handle_req(req).await {
                        tracing::warn!("handle_req failed: {e:#}");
                    }
                }
                _ = resend.tick() => {
                    if let Err(e) = self.periodic_resend().await {
                        tracing::warn!("periodic_resend failed: {e:#}");
                    }
                }
            }
        }
    }

    async fn handle_req(&mut self, req: NodeReq) -> Result<()> {
        match req {
            NodeReq::SubmitGrade {
                student_id,
                subject,
                score,
                max_score,
                work_type,
            } => {
                let payload = EventPayload::Grade {
                    student_id,
                    assignment_id: String::new(),
                    score,
                    max_score,
                    subject,
                    work_type,
                };
                self.publish_payload(payload, TOPIC_GRADES).await
            }
            NodeReq::Publish { topic, payload } => {
                self.publish_payload(payload, &topic).await
            }
            NodeReq::PublishSigned { topic, event } => {
                self.broadcast_signed(event, &topic).await
            }
            NodeReq::Subscribe(topic) => {
                self.subscribe_topic(&topic);
                Ok(())
            }
            NodeReq::Unsubscribe(topic) => {
                self.unsubscribe_topic(&topic);
                Ok(())
            }
            NodeReq::Dial(addr) => match self.swarm.dial(addr.clone()) {
                Ok(_) => {
                    tracing::info!(%addr, "dialing");
                    Ok(())
                }
                Err(e) => {
                    tracing::warn!(%addr, err=%e, "dial failed");
                    Ok(())
                }
            },
        }
    }

    /// 运行时订阅一个主题（幂等）。班级隔离靠它：只订阅本机老师教的班。
    fn subscribe_topic(&mut self, topic: &str) {
        let t = libp2p::gossipsub::IdentTopic::new(topic);
        // 已订阅判定直接问 gossipsub 自己（避免在同步函数里读异步锁）。
        // `topics()` 给的是 mesh 的 key 集合；gossipsub 在 subscribe 时就为每个主题建了
        // mesh 条目（哪怕暂时没对端），所以"在 mesh 里"等价于"已订阅"。
        if self
            .swarm
            .behaviour()
            .gossipsub
            .topics()
            .any(|h| *h == t.hash())
        {
            tracing::debug!(topic, "已订阅，跳过");
            return;
        }
        match self.swarm.behaviour_mut().gossipsub.subscribe(&t) {
            Ok(_) => {
                if let Ok(mut set) = self.topics.try_write() {
                    set.insert(topic.to_string());
                }
                tracing::info!(topic, "subscribed (runtime)");
            }
            // 已订阅同主题时 libp2p 返回 SubscriptionExists，视为成功。
            Err(e) => tracing::debug!(topic, err=%e, "subscribe skipped"),
        }
    }

    /// 运行时退订一个主题。
    fn unsubscribe_topic(&mut self, topic: &str) {
        // `unsubscribe` 是泛型 `<H: Hasher>(&Topic<H>)`，直接喂 IdentTopic 即可。
        let t = libp2p::gossipsub::IdentTopic::new(topic);
        match self.swarm.behaviour_mut().gossipsub.unsubscribe(&t) {
            Ok(true) => {
                if let Ok(mut set) = self.topics.try_write() {
                    set.remove(topic);
                }
                tracing::info!(topic, "unsubscribed");
            }
            Ok(false) => tracing::debug!(topic, "未订阅，忽略退订"),
            Err(e) => tracing::debug!(topic, err=%e, "unsubscribe failed"),
        }
    }

    /// 构造签名事件 → 本地落库（含去重） → gossipsub 广播。只在首次写入时广播。
    ///
    /// 本机事件同样要**投递给本地事件总线**：否则本机的 hub-core 库只会攒下"别人发来的"
    /// 事件，本机老师自己录的成绩反而不在自己库里，预警与统计都会缺一块。远端与本地
    /// 走同一条 `dispatch_to_bus`，保证两侧一致。
    async fn publish_payload(&mut self, payload: EventPayload, topic: &str) -> Result<()> {
        let ev = SignedEvent::new(payload, &self.keypair)?;
        self.broadcast_signed(ev, topic).await
    }

    /// 落库（幂等）→ 事件总线 → gossipsub 广播。签名事件已由调用方构造好。
    async fn broadcast_signed(&mut self, ev: SignedEvent, topic: &str) -> Result<()> {
        let new = self.persist(&ev).await?;
        if !new {
            return Ok(());
        }
        self.dispatch_to_bus(&ev).await?;
        let tid = trace_from_event(if ev.trace_id.is_empty() { None } else { Some(&ev.trace_id) });
        let eid = ev.event_id.to_string();
        // 广播进入溯源 span：内部日志自动带 trace_id/event_id/peer_id。
        let span = trace_span!("event_broadcast", &tid, &eid, &self.peer_id);
        let _entered = span.enter();
        let topic = libp2p::gossipsub::IdentTopic::new(topic);
        let data = serde_json::to_vec(&ev)?;
        // 记录发往的 topic 与当前 mesh 内的对端数（gossipsub 广播不逐一列出 peer）。
        // mesh_peers 需要 &TopicHash，这儿从 topic.hash() 取，再在下方 publish 时移入 topic。
        let peers = self
            .swarm
            .behaviour()
            .gossipsub
            .mesh_peers(&topic.hash())
            .count();
        let topic_str = topic.to_string();
        tracing::info!(topic = %topic, sent_to_peers = peers, "gossipsub 广播事件");
        match self.swarm.behaviour_mut().gossipsub.publish(topic, data) {
            Ok(_) => {
                audit_log(
                    "event_broadcast",
                    &self.peer_id,
                    "p2p",
                    &format!("topic={topic_str}, event_id={eid}"),
                    Some(&ev.trace_id),
                );
                Ok(())
            }
            Err(e) => {
                tracing::warn!("gossipsub publish failed: {e}");
                Ok(())
            }
        }
    }

    /// 接收一条事件：验签 → 去重 → 落库 → 交给事件总线驱动预警 → 通知观察者。
    ///
    /// > **不得用于认定抄袭**：此处只把数据交给 hub-core 的 `warning_model`，
    /// > 预警判定与措辞完全复用已有实现（一致性预警严格中性、强制 Medium）。
    ///
    /// 注意取 `&mut self`：`Swarm` 内的 muxer 是 `Send` 但非 `Sync`，若用 `&self`
    /// 跨 `.await` 持有 `&Runner` 会让 `tokio::spawn` 拒绝（future 需 `Send`）。
    pub async fn handle_incoming_event(&mut self, ev: SignedEvent) -> Result<()> {
        // 跨节点溯源：继承来源节点事件里的 trace_id（空则新建），处理全程在溯源 span 内，
        // 并写入任务 local（CURRENT_TRACE），供审计日志等同步取用点取到同一 id。
        let tid = trace_from_event(if ev.trace_id.is_empty() { None } else { Some(&ev.trace_id) });
        let eid = ev.event_id.to_string();
        let span = trace_span!("event_received", &tid, &eid, &ev.author);
        let fut = async move { self.handle_incoming_verified(ev).await };
        CURRENT_TRACE.scope(tid, fut.instrument(span)).await
    }

    /// 验签 → 去重 → 落库 → 总线；已在 `event_received` 溯源 span 内执行。
    async fn handle_incoming_verified(&mut self, ev: SignedEvent) -> Result<()> {
        if !ev.verify() {
            tracing::warn!(event = %ev.event_id, author = %ev.author, "丢弃：事件签名校验失败");
            return Ok(());
        }
        if self.persist(&ev).await? {
            // 审计：收到远端事件（含来源 peer_id = 作者）。
            audit_log(
                "event_received",
                &ev.author,
                "p2p",
                &format!("event_id={}", ev.event_id),
                Some(&ev.trace_id),
            );
            self.dispatch_to_bus(&ev).await?;
            if let Err(e) = self.notify_tx.send(ev).await {
                tracing::debug!("notify channel closed: {e}");
            }
        } else {
            tracing::debug!(event = %ev.event_id, "重复事件，忽略（幂等去重）");
        }
        Ok(())
    }

    /// 幂等写入本地 `signed_events`；返回 `true` 表示首次写入。
    async fn persist(&mut self, ev: &SignedEvent) -> Result<bool> {
        let rec = SignedEventRecord {
            event_id: ev.event_id.to_string(),
            author: ev.author.clone(),
            timestamp: ev.timestamp.to_rfc3339(),
            trace_id: ev.trace_id.clone(), // 溯源链随事件持久化，离线补齐时原样透传
            public_key: hex::encode(&ev.public_key),
            payload: serde_json::to_string(&ev.payload)?,
            signature: hex::encode(&ev.signature),
        };
        Ok(self.store.upsert_signed_event(&rec).await?)
    }

    /// 把接受的事件转成 hub-core 领域事件/笔记，交给已有持久化 + 预警链路。
    async fn dispatch_to_bus(&mut self, ev: &SignedEvent) -> Result<()> {
        let event: DomainEvent = match &ev.payload {
            EventPayload::Grade {
                student_id,
                assignment_id,
                score,
                max_score,
                subject,
                work_type,
            } => DomainEvent::AssignmentGraded {
                student_id: StudentId(student_id.clone()),
                assignment_id: assignment_id.clone(),
                score: *score,
                max_score: *max_score,
                subject: parse_subject(subject),
                graded_at: None,
                work_type: Some(work_type.clone()),
            },
            EventPayload::Missing {
                student_id,
                assignment_id,
                subject,
                work_type,
            } => DomainEvent::AssignmentMissing {
                student_id: StudentId(student_id.clone()),
                assignment_id: assignment_id.clone(),
                subject: parse_subject(subject),
                work_type: work_type.clone(),
            },
            EventPayload::Whiteboard { doc_id, author, content } => DomainEvent::WhiteboardSaved {
                doc_id: DocId(doc_id.clone()),
                author: UserId(author.clone()),
                content: content.clone(),
            },
            EventPayload::Note {
                student_id,
                author,
                subject,
                content,
                visibility,
            } => {
                // 批注未接入事件总线，直接复用 store.add_note 写库。
                let note = TeacherNote {
                    id: hub_core::new_id("note"),
                    student_id: student_id.clone(),
                    author: UserId(author.clone()),
                    subject: parse_subject(subject),
                    timestamp: Utc::now().to_rfc3339(),
                    content: content.clone(),
                    visibility: parse_visibility(visibility),
                };
                self.store.add_note(&note).await?;
                return Ok(());
            }
            // 上线宣告/预警确认是元数据，不进领域模型；由接入方在自己的观察者里消费。
            EventPayload::Presence { .. } | EventPayload::AckWarning { .. } => return Ok(()),
        };
        // 其余全部走事件总线，连同溯源信息一起投递，消费端预警日志复用同一 trace/event id。
        self.events
            .publish_with_trace(event, &ev.trace_id, &ev.event_id.to_string())?;
        Ok(())
    }

    /// 处理 swarm 事件（连接/mDNS/gossipsub/identify + 传输协议日志）。
    async fn on_swarm_event(&mut self, ev: libp2p::swarm::SwarmEvent<HubBehaviourEvent>) {
        match ev {
            libp2p::swarm::SwarmEvent::NewListenAddr { address, .. } => {
                self.addrs.write().await.push(address.clone());
                tracing::info!(
                    peer = %self.peer_id,
                    %address,
                    "new listen addr (transport={})",
                    transport_label(&address)
                );
            }
            libp2p::swarm::SwarmEvent::ExpiredListenAddr { address, .. } => {
                tracing::info!(%address, "expired listen addr");
            }
            libp2p::swarm::SwarmEvent::ConnectionEstablished { peer_id, endpoint, .. } => {
                let transport = transport_label(endpoint.get_remote_address());
                self.peers.write().await.insert(peer_id.to_string());

                // ── 信任闸门：名单外的 PeerId 建连即断 ──
                // 无论入站还是出站：出站侧由接入方负责只拨可信地址，但入站没有任何门，
                // 不拦的话"TOFU 信任列表"就只是摆设（陌生人照样能连进来订阅 gossipsub）。
                if let Some(trusted) = &self.trusted {
                    let allowed = trusted
                        .read()
                        .map(|set| set.contains(&peer_id.to_string()))
                        .unwrap_or(false);
                    if !allowed {
                        tracing::warn!(
                            peer = %peer_id,
                            "拒绝未信任节点的连接（不在信任列表，已断开）"
                        );
                        self.peers.write().await.remove(&peer_id.to_string());
                        let _ = self.swarm.disconnect_peer_id(peer_id);
                        return;
                    }
                }
                // 传输降级/成功路径都要带上对端 peer_id 与当前溯源链 trace_id（无则 "unknown"）。
                // 溯源 id 取自 task-local：连接事件不在具体事件处理 span 内，这里显式取当前 trace。
                let tid = hub_core::current_trace_id();
                match transport {
                    // 双栈(both)配置却落到 TCP → 说明 QUIC(UDP) 建立失败，判定 UDP 被防火墙/网络拦截。
                    // 这是「自动化降级」的正常路径，但应显式记录，便于运维判断是否走成了备用链路。
                    "tcp" if self.mode == TransportMode::Both => {
                        tracing::warn!(
                            peer = %peer_id,
                            transport = "tcp",
                            trace_id = %tid,
                            reason = "quic_unavailable",
                            "QUIC(UDP) 不可用，已回退 TCP"
                        );
                    }
                    // QUIC 成功建立（确认真走了 UDP）。
                    "quic(udp)" => {
                        tracing::info!(
                            peer = %peer_id,
                            transport = "quic-v1",
                            trace_id = %tid,
                            "QUIC 连接建立"
                        );
                    }
                    // 纯 TCP 模式 / 其它：常规连接日志。
                    _ => {
                        tracing::info!(peer = %peer_id, transport = "tcp", trace_id = %tid, "connection established (tcp)");
                    }
                }
                // 审计：对端建立连接（含实际传输协议 quic/tcp，用于确认走没走 UDP）。
                audit_log(
                    "peer_connected",
                    &peer_id.to_string(),
                    "p2p",
                    &format!("transport={transport}"),
                    None,
                );
            }
            libp2p::swarm::SwarmEvent::ConnectionClosed { peer_id, .. } => {
                self.peers.write().await.remove(&peer_id.to_string());
                tracing::info!(%peer_id, "connection closed");
                audit_log(
                    "peer_disconnected",
                    &peer_id.to_string(),
                    "p2p",
                    "connection closed",
                    None,
                );
            }
            libp2p::swarm::SwarmEvent::OutgoingConnectionError { peer_id, error, .. } => {
                tracing::debug!(?peer_id, err=%error, "outgoing connection error");
            }
            libp2p::swarm::SwarmEvent::Behaviour(HubBehaviourEvent::Gossipsub(
                libp2p::gossipsub::Event::Message {
                    propagation_source,
                    message,
                    ..
                },
            )) => {
                tracing::debug!(src = %propagation_source, topic=%message.topic, "gossipsub message");
                // 应用层体积兜底：与 behaviour 的 max_transmit_size 同值。传输层已拦一道，
                // 这里再拦一道，确保任何路径（含未来换传输/被改配置）都不会把巨型消息读进内存。
                if message.data.len() > crate::behaviour::MAX_TRANSMIT_SIZE {
                    tracing::warn!(
                        src = %propagation_source,
                        bytes = message.data.len(),
                        limit = crate::behaviour::MAX_TRANSMIT_SIZE,
                        "丢弃：消息体积超限"
                    );
                    return;
                }
                match serde_json::from_slice::<SignedEvent>(&message.data) {
                    Ok(ev) => {
                        if let Err(e) = self.handle_incoming_event(ev).await {
                            tracing::warn!("incoming event failed: {e:#}");
                        }
                    }
                    Err(e) => {
                        tracing::warn!("无法解析 SignedEvent: {e}");
                    }
                }
            }
            libp2p::swarm::SwarmEvent::Behaviour(HubBehaviourEvent::Mdns(
                libp2p::mdns::Event::Discovered(peers),
            )) => {
                for (peer, addr) in peers {
                    let full = addr.clone().with(Protocol::P2p(peer));
                    tracing::info!(peer = %peer, %addr, "mDNS discovered, dialing");
                    if let Err(e) = self.swarm.dial(full) {
                        tracing::debug!(%peer, err=%e, "mDNS dial failed");
                    }
                }
            }
            libp2p::swarm::SwarmEvent::Behaviour(HubBehaviourEvent::Mdns(libp2p::mdns::Event::Expired(
                peers,
            ))) => {
                for (peer, _) in peers {
                    tracing::debug!(%peer, "mDNS peer expired");
                }
            }
            libp2p::swarm::SwarmEvent::Behaviour(HubBehaviourEvent::Identify(
                libp2p::identify::Event::Received { peer_id, info, .. },
            )) => {
                let protocols = info
                    .protocols
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                tracing::info!(%peer_id, protocols, "identify received");
            }
            other => {
                tracing::trace!("swarm event: {other:?}");
            }
        }
    }

    /// 离线补齐：周期性重传本地最近事件（对端按 `event_id` 幂等，重复无害）。
    ///
    /// 目标主题由 `resolver` 决定，而不是写死 `topic_for`：班级隔离时成绩/缺交必须
    /// 回到 `class-{key}`，否则重传会发到没人订阅的全局主题，补齐静默失效。
    async fn periodic_resend(&mut self) -> Result<()> {
        let recs = self.store.get_recent_signed_events(100).await?;
        if recs.is_empty() {
            return Ok(());
        }
        let mut n = 0usize;
        for rec in recs {
            if let Some(ev) = rebuild_signed_event(&rec) {
                let topic = libp2p::gossipsub::IdentTopic::new((self.resolver)(&ev.payload));
                let data = serde_json::to_vec(&ev)?;
                if self.swarm.behaviour_mut().gossipsub.publish(topic, data).is_ok() {
                    n += 1;
                }
            }
        }
        tracing::trace!(resent = n, "periodic event resend done");
        Ok(())
    }
}

/// 由持久化记录重建可重传的 `SignedEvent`（离线补齐用）。
fn rebuild_signed_event(rec: &SignedEventRecord) -> Option<SignedEvent> {
    let event_id = uuid::Uuid::parse_str(&rec.event_id).ok()?;
    let payload: EventPayload = serde_json::from_str(&rec.payload).ok()?;
    let signature = hex::decode(&rec.signature).ok()?;
    let public_key = hex::decode(&rec.public_key).ok()?;
    let timestamp = chrono::DateTime::parse_from_rfc3339(&rec.timestamp)
        .ok()?
        .with_timezone(&Utc);
    Some(SignedEvent {
        event_id,
        author: rec.author.clone(),
        timestamp,
        trace_id: rec.trace_id.clone(), // 补齐时透传同一溯源链，不因重传而断裂
        payload,
        public_key,
        signature,
    })
}

/// topic → 事件类别映射（gossipsub 数据隔离）。默认 `TopicResolver` 实现。
pub fn topic_for(payload: &EventPayload) -> String {
    match payload.category() {
        "grades" => TOPIC_GRADES.to_string(),
        "whiteboard" => TOPIC_WHITEBOARD.to_string(),
        "notes" => TOPIC_NOTES.to_string(),
        "presence" => crate::behaviour::TOPIC_PRESENCE.to_string(),
        "acks" => crate::behaviour::TOPIC_ACKS.to_string(),
        _ => TOPIC_GRADES.to_string(),
    }
}

/// 从 multiaddr 判断实际传输协议（判断是否真走 UDP）。
fn transport_label(addr: &Multiaddr) -> &'static str {
    if addr.iter().any(|p| matches!(p, Protocol::QuicV1)) {
        "quic(udp)"
    } else {
        "tcp"
    }
}

/// 解析学科字符串（hub-core `Subject` 的容错解析）。
fn parse_subject(s: &str) -> Subject {
    s.parse().unwrap_or(Subject::Other)
}

/// 解析可见范围字符串。
fn parse_visibility(s: &str) -> Visibility {
    match s.to_ascii_lowercase().as_str() {
        "private" => Visibility::Private,
        "subjectgroup" => Visibility::SubjectGroup,
        "gradegroup" => Visibility::GradeGroup,
        "headteacher" => Visibility::HeadTeacher,
        _ => Visibility::Private,
    }
}

/// 身份密钥：优先 `HUB_P2P_KEY_HEX`（Ed25519 protobuf 编码的 hex），否则随机生成。
fn load_identity() -> Result<libp2p_identity::Keypair> {
    if let Ok(hex_key) = std::env::var("HUB_P2P_KEY_HEX") {
        let hex_key = hex_key.trim();
        if !hex_key.is_empty() {
            let bytes = hex::decode(hex_key)?;
            if let Ok(k) = libp2p_identity::Keypair::from_protobuf_encoding(&bytes) {
                tracing::info!(peer = %k.public().to_peer_id(), "loaded identity from env");
                return Ok(k);
            }
        }
    }
    let k = libp2p_identity::Keypair::generate_ed25519();
    tracing::info!(peer = %k.public().to_peer_id(), "generated fresh ed25519 identity");
    Ok(k)
}

/// 组装 swarm：传输 + 行为 + 订阅主题。
///
/// `topics` 为初始订阅列表；`use_mdns=false` 时不启用 mDNS 行为（学校网络拦 UDP/组播）。
fn build_swarm(
    keypair: libp2p_identity::Keypair,
    mode: TransportMode,
    topics: &[String],
    use_mdns: bool,
) -> Result<Swarm<HubBehaviour>> {
    let mut swarm = libp2p::SwarmBuilder::with_existing_identity(keypair.clone())
        .with_tokio()
        .with_other_transport(|kp| build_transport(kp, mode))?
        .with_behaviour(|kp| HubBehaviour::new(kp, use_mdns).map(|(behaviour, _)| behaviour))?
        .build();

    // 订阅主题（topic 隔离数据）。
    for t in topics {
        let topic = libp2p::gossipsub::IdentTopic::new(t);
        match swarm.behaviour_mut().gossipsub.subscribe(&topic) {
            Ok(_) => tracing::debug!(topic = %topic, "subscribed"),
            Err(e) => tracing::warn!(topic = %topic, err=%e, "subscribe failed"),
        }
    }
    Ok(swarm)
}
