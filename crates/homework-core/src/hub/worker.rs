//! # HubWorker：同步与预警的后台打工人
//!
//! 接住 UI 发来的 `HubCommand`，按当前模式干活，全程在 tokio 任务里，绝不阻塞界面：
//!   - **P2P 模式**：把成绩/缺交签名后广播到本班主题（`p2p::sync`），
//!     本机预警则由 `LocalWarningEngine`（hub 侧同一套模型）算；
//!   - **Standalone**：不组网，成绩本来就落在本机库里，直接算预警。
//!
//! ## 「连不上」和「收不到」是同一条降级分支
//! 旧版有这个问题：远程发不出去时静默 `continue`，老师在界面上**看不出任何异常**，
//! 以为预警在实时同步，其实早就断了（P0-1 静默失败）。
//! 现在统一成一条：**同步通道不可用**（没同事在线 / 广播发不出去）→
//! 状态栏图标变 ⚠️ 并说明"预警按本机数据计算"，同时照常出预警（离线自治，不是故障）。
//!
//! UI 契约不变：`HubCommand` 的变体一个没改，`WarningsUpdated` 依旧是画圆点的唯一来源。

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use sqlx::SqlitePool;

use std::sync::Arc;
use tokio::sync::mpsc;

use hub_p2p::TrustedPeers;
use tokio::time::{MissedTickBehavior, interval};

use crate::commands::{HubCommand, HubEvent};
use crate::db::worker::{get_warnings_by_class, set_warning_status};
use crate::hub::local_engine::LocalWarningEngine;
use crate::p2p::outbox::ImportReport;
use crate::p2p::sync::P2pSync;

/// 心跳间隔：查同事数、必要时宣告在线。
const HEARTBEAT: Duration = Duration::from_secs(5);
/// 每多少次心跳宣告一次"我在线"（60 秒一次）。
const ANNOUNCE_EVERY: u32 = 12;
/// 每多少次心跳扫一轮共享目录的离线事件包（通道 B，60 秒一次）。
const FILE_SYNC_EVERY: u32 = 12;

/// P2P 相关的上下文。
///
/// 打包传给后台循环，避免函数参数继续膨胀。
pub struct PeerCtx {
    /// 同步运行时（单机模式为 None）。
    pub sync: Option<P2pSync>,
    /// 同事名册（TOFU 信任列表）。
    pub store: Option<Arc<crate::p2p::peers::PeerStore>>,
    /// 信任闸门（libp2p 层，TOFU 确认后动态放行）。
    pub gate: Option<TrustedPeers>,
    /// 手动触发扫描的通知。
    pub rescan: Option<Arc<tokio::sync::Notify>>,
}

/// 启动同步后台任务，返回任务句柄（UI 侧监测它是否意外退出——
/// 这个 worker 一死，预警/圆点就永远不更新且毫无声息，必须让老师看得见）。
///
/// - `engine`：本地预警引擎（本机数据 + 同事同步来的数据一起算）；
/// - `peers`：`None` = 单机模式（不组网）；
/// - `subject`：事件里带的学科（沿用 HUB_SUBJECT 约定）。
pub fn spawn_hub_worker(
    mut rx: mpsc::Receiver<HubCommand>,
    events: mpsc::Sender<HubEvent>,
    pool: SqlitePool,
    engine: LocalWarningEngine,
    peers: Option<PeerCtx>,
    subject: String,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        // 作业 id → 班级 id 的缓存：UI 只给作业 id（保持 HubSyncItem 不变），
        // 班级由这里反查，免得每次同步都查库。
        let mut class_of_assignment: HashMap<String, i32> = HashMap::new();
        // 广播是否刚失败过：与"没同事在线"合并成同一条降级信号。
        let mut publish_failed = false;
        // 把 PeerCtx 拆开：后续逻辑都按"有没有 P2P"分支。
        let p2p: Option<P2pSync> = peers.as_ref().and_then(|c| c.sync.clone());
        let peers_store: Option<Arc<crate::p2p::peers::PeerStore>> =
            peers.as_ref().and_then(|c| c.store.clone());
        let gate: Option<TrustedPeers> = peers.as_ref().and_then(|c| c.gate.clone());
        let rescan: Option<Arc<tokio::sync::Notify>> =
            peers.as_ref().and_then(|c| c.rescan.clone());
        // 上一次报给 UI 的状态缓存（只在变化时发事件）。
        let mut slots = HealthSlots::default();
        // 去抖的预警刷新：保存是**批量异步落库**的（db worker 逐条写），
        // 收到 RefreshWarnings 就立刻算会与写入赛跑，读到的还是旧数据 →
        // 圆点全灰、统计 0。推迟一小段等落库完成后一次刷。
        let mut deferred_refresh: Option<(i32, tokio::time::Instant)> = None;

        let mut tick = interval(HEARTBEAT);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut beats: u32 = 0;

        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    let Some(cmd) = cmd else {
                        tracing::info!("UI 命令通道关闭，同步后台退出");
                        break;
                    };
                    match cmd {
                        HubCommand::SyncBatch { items } => {
                            publish_failed |= handle_sync_batch(
                                items, &p2p, &pool, &engine, &events, &subject,
                                &mut class_of_assignment,
                            )
                            .await;
                            // 立刻回一次状态，让"发不出去"当场可见，而不是等 5 秒心跳。
                            report_health(
                                &p2p, &events, publish_failed, &mut slots, &pool,
                                peers_store.as_deref(),
                            )
                            .await;
                        }
                        HubCommand::RefreshWarnings { class_id } => {
                            // 去抖：等 db worker 把批量保存落完库再算（REFRESH_DEBOUNCE）。
                            deferred_refresh =
                                Some((class_id, tokio::time::Instant::now() + REFRESH_DEBOUNCE));
                        }
                        HubCommand::AcknowledgeWarning { class_id, warning_id } => {
                            // P2P 没有中心权威，确认动作落在本机缓存，并广播给同事
                            // （同一份预警 id 跨机器稳定，同事那边同一条也该变绿）。
                            if let Err(e) =
                                set_warning_status(&pool, &warning_id, "Acknowledged").await
                            {
                                tracing::warn!("更新本地预警状态失败：{e}");
                                let _ = events
                                    .send(HubEvent::AcknowledgeFailed {
                                        message: format!("确认失败，请重试：{e}"),
                                    })
                                    .await;
                            } else {
                                if let Some(sync) = &p2p {
                                    let by = teacher_display_name(&pool).await;
                                    if let Err(e) = sync.publish_ack(&warning_id, &by) {
                                        // 广播失败不算确认失败：本机已绿，同事稍后靠重传同步。
                                        tracing::warn!("广播预警确认失败：{e:#}");
                                    }
                                }
                                refresh_class(&engine, &events, class_id, &pool).await;
                            }
                        }
                        HubCommand::TrustPeer { node_id } => {
                            trust_peer(peers_store.as_deref(), &p2p, &gate, &node_id, &events).await;
                        }
                        HubCommand::DismissPeer { node_id } => {
                            if let Some(store) = peers_store.as_deref() {
                                if let Err(e) = store.dismiss_pending(&node_id) {
                                    tracing::warn!(node_id, "移除待确认同事失败：{e:#}");
                                } else {
                                    tracing::info!(node_id, "已忽略待确认同事");
                                }
                            }
                        }
                        HubCommand::RescanPeers => {
                            if let Some(n) = &rescan {
                                tracing::info!("手动触发网段扫描");
                                n.notify_one();
                            }
                        }
                        HubCommand::AddPeerManual { addr } => {
                            add_peer_manual(&p2p, peers_store.as_deref(), &gate, &addr, &events, &pool).await;
                        }
                        HubCommand::SetSyncFolder { path } => {
                            // 运行时状态：导出/导入立刻改道；配置持久化由 UI 侧写 config.json。
                            if let Some(sync) = &p2p {
                                sync.set_sync_folder(path.clone());
                                if path.trim().is_empty() {
                                    tracing::info!("已关闭文件同步（共享目录清空）");
                                } else {
                                    tracing::info!(folder = %path, "共享交换目录已更新，立即试跑一轮导入");
                                    run_file_sync(&p2p, peers_store.as_deref(), &events).await;
                                }
                            }
                        }
                        HubCommand::FileSyncNow => {
                            run_file_sync(&p2p, peers_store.as_deref(), &events).await;
                        }
                    }
                }
                _ = tick.tick() => {
                    beats = beats.wrapping_add(1);
                    // 定期宣告"我是谁"，同事的状态栏才能显示人名。
                    if beats.is_multiple_of(ANNOUNCE_EVERY) {
                        if let Some(sync) = &p2p {
                            let name = teacher_display_name(&pool).await;
                            if let Err(e) = sync.publish_presence(&name) {
                                tracing::debug!("上线宣告入队失败（可忽略）：{e}");
                            }
                        }
                    }
                    // 定期扫一轮共享目录的离线事件包（通道 B；未配置时是空转）。
                    if beats.is_multiple_of(FILE_SYNC_EVERY) {
                        run_file_sync(&p2p, peers_store.as_deref(), &events).await;
                    }
                    report_health(
                        &p2p, &events, publish_failed, &mut slots, &pool,
                        peers_store.as_deref(),
                    )
                    .await;
                }
                // 去抖的预警刷新到点：批量保存已落库，现在算出来的才是新数据。
                _ = async {
                    match deferred_refresh {
                        Some((_, at)) => tokio::time::sleep_until(at).await,
                        None => std::future::pending::<()>().await,
                    }
                }, if deferred_refresh.is_some() => {
                    if let Some((class_id, _)) = deferred_refresh.take() {
                        refresh_class(&engine, &events, class_id, &pool).await;
                    }
                }
            }
        }
    })
}

/// `RefreshWarnings` 的去抖窗口：批量保存经 db worker 逐条落库（100 条也就
/// 几十毫秒），窗口内重复的刷新请求合并成一次，且必然落在写入完成之后。
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(400);

/// 跑一轮**通道 B（离线事件包）导入**：把共享目录里同事导出的包收进来、验签、投影。
///
/// 这是 `commands::facade::sync_now` 与 hub worker 心跳共用的唯一实现——
/// 两种入口都走这里，避免“门面一份、worker 一份”两套同步逻辑。
/// 没有 P2P 上下文或未配置共享目录时返回默认（空）报告，绝不上抛错误。
pub async fn offline_sync_round(
    p2p: &Option<P2pSync>,
    peers: Option<&crate::p2p::peers::PeerStore>,
) -> crate::p2p::outbox::ImportReport {
    let (Some(sync), Some(store)) = (p2p, peers) else {
        return ImportReport::default(); // 单机模式没有 P2P 上下文
    };
    let Some(folder) = sync.sync_folder() else {
        return ImportReport::default(); // 未配置共享目录 = 通道 B 关闭
    };

    crate::p2p::outbox::import_from_folder(
        std::path::Path::new(&folder),
        store,
        move |ev| {
            let sync = sync.clone();
            async move { sync.apply_incoming(&ev).await }
        },
    )
    .await
}

/// 跑一轮**通道 B（离线事件包）导入**并汇报给状态栏。
///
/// 自适应就体现在这：不管通道 A 通不通都跑——配了共享目录就导入（幂等，
/// 走通道 A 已同步的事件会被去重拦下）；没配置就是一次空转，零开销。
/// 任何失败只 `warn`，绝不上抛打断心跳循环。
async fn run_file_sync(
    p2p: &Option<P2pSync>,
    peers_store: Option<&crate::p2p::peers::PeerStore>,
    events: &mpsc::Sender<HubEvent>,
) {
    let report = offline_sync_round(p2p, peers_store).await;

    // 只有真扫到东西才刷新"上次同步"，免得状态栏每分钟跳一次假动静。
    if report.total_seen() > 0 {
        let at = chrono::Local::now().format("%H:%M").to_string();
        let sent = p2p.as_ref().map(|s| s.take_sent_delta()).unwrap_or(0);
        let _ = events
            .send(HubEvent::FileSyncUpdated {
                at,
                received: report.imported,
                sent,
            })
            .await;
    }
}

/// 处理一批成绩/缺交：广播给同事 → 重算受影响班级的预警。返回是否发生了广播失败。
async fn handle_sync_batch(
    items: Vec<crate::commands::HubSyncItem>,
    p2p: &Option<P2pSync>,
    pool: &SqlitePool,
    engine: &LocalWarningEngine,
    events: &mpsc::Sender<HubEvent>,
    subject: &str,
    cache: &mut HashMap<String, i32>,
) -> bool {
    let mut affected: BTreeSet<i32> = BTreeSet::new();
    let mut failed = false;

    for item in items {
        let Some(class_id) = resolve_class(pool, cache, &item.assignment_id).await else {
            // 查不到班级不算失败：可能作业刚被删。留痕但不打扰老师。
            tracing::warn!(
                assignment = %item.assignment_id,
                "找不到该作业所属班级，跳过本次同步（本机数据不受影响）"
            );
            continue;
        };
        affected.insert(class_id);

        // 单机模式：数据本来就在本机库里，无需广播，直接进入重算。
        let Some(sync) = p2p else { continue };

        // #83：广播载荷里的 assignment_id 升级为归一化键 `{date}|{title}`，
        // 接收端拿它跟本机作业对账，同一份作业两端都录只算一次预警。
        // 查不到 (date,title) 就原样发旧值（降级，不拦广播）。
        let akey = match sqlx::query_as::<_, (String, String)>(
            "SELECT date, title FROM assignments WHERE id = ?",
        )
        .bind(&item.assignment_id)
        .fetch_optional(pool)
        .await
        {
            Ok(Some((d, t))) => crate::p2p::sync::assignment_key(&d, &t),
            _ => item.assignment_id.clone(),
        };

        let result = match item.score {
            Some(score) => sync.publish_grade(
                class_id,
                &item.student_number,
                &akey,
                score,
                // 本机成绩口径是百分制（A/B/C 也换算过），满分固定 100。
                100.0,
                item.exam_type,
            ),
            None => sync.publish_missing(
                class_id,
                &item.student_number,
                &akey,
                item.exam_type,
            ),
        };
        if let Err(e) = result {
            failed = true;
            tracing::warn!(
                class_id,
                subject = %subject,
                "广播事件失败：{e:#}（转入降级分支：预警仅按本机数据计算）"
            );
        }
    }

    // 无论发得出去还是发不出去，本机预警都要重算一遍：
    // 发得出去 → 同事数据稍后到；发不出去 → 至少本机这笔立刻反映在圆点上。
    for class_id in affected {
        refresh_class(engine, events, class_id, pool).await;
    }
    failed
}

/// 反查作业所属班级（带缓存）。
async fn resolve_class(
    pool: &SqlitePool,
    cache: &mut HashMap<String, i32>,
    assignment_id: &str,
) -> Option<i32> {
    if let Some(v) = cache.get(assignment_id) {
        return Some(*v);
    }
    let id: i32 = assignment_id.parse().ok()?;
    let got: Option<i32> = sqlx::query_scalar("SELECT class_id FROM assignments WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    if let Some(v) = got {
        cache.insert(assignment_id.to_string(), v);
    }
    got
}

/// 重算一个班的预警并回传 UI（`WarningsUpdated` 是圆点的唯一来源）。
async fn refresh_class(
    engine: &LocalWarningEngine,
    events: &mpsc::Sender<HubEvent>,
    class_id: i32,
    pool: &SqlitePool,
) {
    // None = 本班各科都重算：这里是远端事件触发的重算，不知道是哪个学科的事件。
    match engine.evaluate_all(class_id, None).await {
        Ok(list) => {
            if events
                .send(HubEvent::WarningsUpdated { warnings: list })
                .await
                .is_err()
            {
                tracing::debug!("UI 预警通道关闭");
            }
        }
        Err(e) => {
            // 引擎算不出来（库坏了等）就退回读缓存，总比界面卡住强。
            tracing::warn!(class_id, "本地预警计算失败：{e:#}（回退读本机缓存）");
            if let Ok(list) = get_warnings_by_class(pool, class_id).await {
                let _ = events
                    .send(HubEvent::WarningsUpdated { warnings: list })
                    .await;
            }
        }
    }
}

/// 把同步通道的健康状况报给 UI（只在变化时发，避免刷屏）。
///
/// 健康 = 有同事在线 **且** 最近没有广播失败。两者任一不成立都是同一条降级分支：
/// 界面显示 ⚠️，但预警照算（离线自治）。
/// 待确认（TOFU）同事的变化也会在这里同步给状态栏。
/// 状态栏上报的"上次已报状态"缓存：只在变化时发事件，避免刷屏。
#[derive(Default)]
struct HealthSlots {
    healthy: Option<bool>,
    peers: Option<usize>,
    pending: Option<Vec<String>>,
}

async fn report_health(
    p2p: &Option<P2pSync>,
    events: &mpsc::Sender<HubEvent>,
    publish_failed: bool,
    slots: &mut HealthSlots,
    pool: &SqlitePool,
    peers_store: Option<&crate::p2p::peers::PeerStore>,
) {
    // 待确认名单（Standalone 也读得到，但通常为空）。
    let pending: Vec<String> = match peers_store {
        Some(store) => store
            .pending()
            .into_iter()
            .map(|p| format!("{}#{}", p.display_name, p.node_id))
            .collect(),
        None => Vec::new(),
    };
    if slots.pending != Some(pending.clone()) {
        slots.pending = Some(pending.clone());
        if !pending.is_empty() {
            tracing::info!(count = pending.len(), "有同事等待老师确认（TOFU）");
        }
    }

    let Some(sync) = p2p else {
        // 单机模式：没有"同步通道"这回事，报一次 true 让状态栏显示本地可用。
        if slots.healthy != Some(true) {
            slots.healthy = Some(true);
            let _ = events.send(HubEvent::ConnectionChanged(true)).await;
        }
        if !pending.is_empty() {
            let _ = events
                .send(HubEvent::PeersUpdated { count: 0, names: Vec::new(), pending })
                .await;
        }
        return;
    };

    let peers = sync.node().peer_count().await;
    let healthy = peers > 0 && !publish_failed;

    if slots.healthy != Some(healthy) {
        slots.healthy = Some(healthy);
        if !healthy {
            tracing::warn!(
                peers,
                publish_failed,
                "同步通道降级：预警仅按本机数据计算（同事上线/可广播后自动恢复）"
            );
        }
        let _ = events.send(HubEvent::ConnectionChanged(healthy)).await;
    }

    if slots.peers != Some(peers) || slots.pending != Some(pending.clone()) {
        slots.peers = Some(peers);
        // 同事昵称来自上线宣告（p2p_peers）；没收到过就显示 PeerId 前 8 位。
        let names = peer_names(pool, &sync.node().connected_peers().await).await;
        let _ = events
            .send(HubEvent::PeersUpdated { count: peers, names, pending })
            .await;
    }
}

/// 老师确认信任一位待确认同事：写入 peers.json → 更新信任闸门 → 立刻拨号。
async fn trust_peer(
    peers_store: Option<&crate::p2p::peers::PeerStore>,
    p2p: &Option<P2pSync>,
    gate: &Option<TrustedPeers>,
    node_id: &str,
    events: &mpsc::Sender<HubEvent>,
) {
    let (Some(store), Some(sync)) = (peers_store, p2p) else {
        return; // 单机模式不会有待确认名单
    };
    // 从待确认名单里找回这条记录（带昵称/地址），没有就说明已经处理过。
    let Some(rec) = store.pending().into_iter().find(|p| p.node_id == node_id) else {
        tracing::debug!(node_id, "待确认名单里没有这位同事（可能已处理）");
        return;
    };
    match store.trust(&rec) {
        Ok(true) => {
            tracing::info!(node_id, teacher = %rec.display_name, "老师已信任同事，开始同步");
            // ⚠️ 光写 peers.json 不够：libp2p 的信任闸门在内存里，必须同步放行，
            // 否则刚确认的同事还是会被闸门断开。
            if let Some(gate) = gate {
                if let Ok(mut set) = gate.write() {
                    set.insert(node_id.to_string());
                }
            }
            if !rec.last_addr.is_empty() {
                if let Err(e) = sync.node().dial_peer(&rec.last_addr, &rec.node_id) {
                    tracing::warn!(node_id, "信任后拨号失败（等下次扫描重试）：{e:#}");
                }
            }
        }
        Ok(false) => {} // 幂等
        Err(e) => {
            let _ = events
                .send(HubEvent::AcknowledgeFailed {
                    message: format!("信任同事失败：{e}"),
                })
                .await;
        }
    }
}

/// 手动添加同事：老师亲手填的地址 = 明确的信任表达，握手成功直接进名单。
async fn add_peer_manual(
    p2p: &Option<P2pSync>,
    peers_store: Option<&crate::p2p::peers::PeerStore>,
    gate: &Option<TrustedPeers>,
    addr: &str,
    events: &mpsc::Sender<HubEvent>,
    pool: &SqlitePool,
) {
    let (Some(sync), Some(store)) = (p2p, peers_store) else {
        let _ = events
            .send(HubEvent::AcknowledgeFailed {
                message: "当前是单机模式，无法添加同事".to_string(),
            })
            .await;
        return;
    };
    let node = sync.node();
    let Ok(target) = addr.trim().parse::<std::net::SocketAddr>() else {
        let _ = events
            .send(HubEvent::AcknowledgeFailed {
                message: format!("地址格式不对：{addr}（应为 IP:端口，如 192.168.1.105:4001）"),
            })
            .await;
        return;
    };
    // 握手：失败要给老师一个明确的说法。
    let identity = crate::p2p::identity::TeacherIdentity::load_or_create(std::path::Path::new("./data"));
    let identity = match identity {
        Ok(i) => i,
        Err(e) => {
            let _ = events
                .send(HubEvent::AcknowledgeFailed { message: format!("读取本机身份失败：{e}") })
                .await;
            return;
        }
    };
    match crate::p2p::discovery::probe_peer(
        target,
        &identity,
        &teacher_display_name(pool).await,
        &node.class_keys(),
        node.my_addrs(),
    )
    .await
    {
        Ok(peer) => {
            let rec = peer.to_record();
            if let Err(e) = store.trust(&rec) {
                let _ = events
                    .send(HubEvent::AcknowledgeFailed { message: format!("写入同事名单失败：{e}") })
                    .await;
                return;
            }
            tracing::info!(teacher = %rec.display_name, node_id = %rec.node_id, "手动添加同事成功");
            if let Some(gate) = gate {
                if let Ok(mut set) = gate.write() {
                    set.insert(rec.node_id.clone());
                }
            }
            if !rec.last_addr.is_empty() {
                if let Err(e) = node.dial_peer(&rec.last_addr, &rec.node_id) {
                    tracing::warn!(node_id = %rec.node_id, "拨号失败（等扫描重试）：{e:#}");
                }
            }
        }
        Err(e) => {
            let _ = events
                .send(HubEvent::AcknowledgeFailed {
                    message: format!("添加同事失败：{e}"),
                })
                .await;
        }
    }
}

/// 把 PeerId 列表翻成"人名（PeerId前8位）"，收到过上线宣告的显真名。
async fn peer_names(pool: &SqlitePool, peers: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(peers.len());
    for p in peers {
        let name: Option<String> =
            sqlx::query_scalar::<_, String>("SELECT teacher_name FROM p2p_peers WHERE peer_id = ?")
                .bind(p)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten()
                .filter(|s: &String| !s.trim().is_empty());
        match name {
            Some(n) => out.push(n),
            None => out.push(format!("同事 {}", p.chars().take(8).collect::<String>())),
        }
    }
    out
}

/// 本机最近登录/注册的老师昵称（用于上线宣告）。
///
/// hw.db 里可能有多位老师的账号；启动阶段 UI 还没登录，取最近创建的那个。
/// 宣告只是"我是谁"的提示，不影响任何数据事实，取不到就留空。
pub async fn teacher_display_name(pool: &SqlitePool) -> String {
    sqlx::query_scalar::<_, String>("SELECT display_name FROM users ORDER BY id DESC LIMIT 1")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}
