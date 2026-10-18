//! # P2P 节点生命周期（Tauri 壳侧）
//!
//! egui 桌面版时代这些装配写在 `apps/desktop/src/main.rs::start_p2p`，随那版一起删了，
//! 于是 `homework_core::p2p` 整层**没有调用方**：节点、信任闸门、发现循环、后台同步
//! 循环全都能编译、都有测试（`tests/p2p_sync.rs` 双节点联调），但真机上没人启动它们。
//! 这个模块把那套装配原样搬回 Tauri 壳，并补上「失败不打断老师干活」的降级。
//!
//! ## 装配顺序（每一步都可能失败，失败即整体降级为单机模式）
//!
//! 1. **身份** `TeacherIdentity::load_or_create(data_dir)` → `data/identity.key`
//!    （Ed25519 长期密钥，重启后 PeerId 不变；文件损坏会自动重建，绝不 panic）。
//! 2. **第二本库** `data/hub.db`（hub-core 迁移）——P2P 事件流水与跨节点聚合档案落这里，
//!    与老师的 `hw.db` **分离不共库**（`hw.db` 是教务数据，不该被同步协议写坏）。
//! 3. **班级订阅表** `load_class_keys` → 只订本机老师教的班，别人的班一个不订。
//! 4. **信任闸门** `PeerStore::trusted_peer_ids()` → `TrustedPeers` 交给 libp2p，
//!    名单外的 PeerId **入站出站都断**（否则 TOFU 是摆设）。
//! 5. **节点** `P2pNode::start`（纯 TCP + Noise，mDNS 关掉：学校拦 UDP 组播）。
//! 6. **同步运行时** `P2pSync::new`（签名 + 广播 + 幂等投影 + 离线包留档）。
//! 7. **发现层** `run_discovery`（握手服务 4001 + 网段扫描 + 信任分流），后台跑。
//! 8. **两个后台循环**：
//!    - `run_p2p_sync`：收远端事件 → 幂等 → 投影 → 重算该班预警 → 回传 UI；
//!    - `spawn_hub_worker`：接 UI 命令（广播成绩、确认预警、信任同事、手动同步）+ 心跳。
//!
//! ## 为什么在「登录之后」才启动
//!
//! 节点要向同事自报姓名（`P2pSync` 的 `display_name` 会进每条事件的 author 名字，
//! 且不可事后改）。启动时还没登录，只能报个占位名；等登录拿到真实姓名再启动，
//! 同事列表里显示的就是「李老师」而不是「本机教师」。
//!
//! ## 降级原则（与内核一致：同步出问题绝不影响老师干活）
//!
//! 任何一步失败都**不 panic、不弹窗、不阻塞登录**：只把状态置为 `error` + 原因，
//! 应用照常单机可用（预警仍按本机数据算，见 `LocalWarningEngine`）。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use anyhow::Result;
use homework_core::commands::{HubCommand, HubEvent};
use homework_core::hub::local_engine::{LocalWarningEngine, RuleThresholds};
use homework_core::hub::{PeerCtx, spawn_hub_worker};
use homework_core::p2p::discovery::{DiscoveryConfig, run_discovery};
use homework_core::p2p::peers::{PeerRecord, PeerStore};
use homework_core::p2p::sync::P2pSync;
use homework_core::p2p::{P2pNode, TeacherIdentity, load_class_keys, run_p2p_sync};
use hub_core::store::{SharedStore, SqliteStore};
use hub_p2p::TrustedPeers;
use sqlx::SqlitePool;
use tokio::sync::{Notify, mpsc};

/// 事件里带的学科（P2P 侧的学科是**字符串**，与 `hw.db` 里中英混写的写法一样，
/// 由 `homework_core::subject::parse` 归一）。可用 `HW_P2P_SUBJECT` 覆盖。
const DEFAULT_SUBJECT: &str = "Math";

/// 启动后的 P2P 运行时句柄：节点 + 同步 + 名册 + 手动重扫开关。
pub struct P2pRuntime {
    pub node: Arc<P2pNode>,
    pub sync: P2pSync,
    pub peers: Arc<PeerStore>,
    pub peer_id: String,
    pub display_name: String,
    pub subject: String,
    pub started_at: String,
    /// 后台循环回传的状态缓存（连接状态 / 同事名册 / 上次文件同步）。
    pub status: Arc<Mutex<P2pStatusCache>>,
}

/// [P2pStatusCache]：后台循环把「现在连上几个同事、谁待确认」写进来，
/// `p2p_status` 命令直接读它——**UI 不需要订阅事件流，也就不会把 mpsc 通道塞满**。
#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pStatusCache {
    /// 同步通道是否可用（true = 有同事在线、可广播）。
    pub connection: Option<bool>,
    /// 已连上的同事数。
    pub connected: usize,
    /// 已连同事的昵称（来自上线宣告）。
    pub peer_names: Vec<String>,
    /// 待确认（TOFU）同事的「昵称#PeerId前8位」。
    pub pending: Vec<String>,
    /// 上次离线包同步：时刻 / 收 / 发。
    pub last_file_sync: Option<(String, usize, u64)>,
    /// 后台最近一次报错（给状态栏的黄色叹号用）。
    pub last_error: Option<String>,
}

/// P2P 在 [crate::AppState] 里的槽位状态。
pub enum P2pSlot {
    /// 未启动（还没登录，或 `HW_P2P=0` 显式关闭）。
    Off,
    /// 正在装配（节点启动要建库、跑迁移、等监听就绪，别让界面干等）。
    Starting,
    /// 已就绪。
    On {
        rt: Arc<P2pRuntime>,
        /// 给 UI 发命令的通道（广播成绩 / 信任同事 / 手动同步都走它）。
        tx: mpsc::Sender<HubCommand>,
    },
    /// 启动失败：单机模式继续用，界面显示原因。
    Failed(String),
}

/// 全局总开关：`HW_P2P=0` 时完全不启动（老师主动不让本机监听端口时用；
/// 也是 e2e 测试里避免真的占端口的手段）。
pub fn p2p_enabled() -> bool {
    std::env::var("HW_P2P").map(|v| v.trim() != "0").unwrap_or(true)
}

/// 事件里带的学科（`HW_P2P_SUBJECT` 优先）。
pub fn p2p_subject() -> String {
    std::env::var("HW_P2P_SUBJECT")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_SUBJECT.to_string())
}

/// 装配整套 P2P 运行时（见模块头的顺序表）。
///
/// 任何一步失败都返回 `Err(原因)`，调用方据此把状态置 `Failed`——**绝不 panic**。
pub async fn boot(
    pool: SqlitePool,
    data_dir: PathBuf,
    display_name: String,
) -> Result<(Arc<P2pRuntime>, mpsc::Sender<HubCommand>), String> {
    boot_with(pool, data_dir, display_name, DiscoveryConfig::default()).await
}

/// [`boot`] 的可配版本：发现层端口可换（测试用 `0` = 随机端口，避免和真机抢 4001）。
pub async fn boot_with(
    pool: SqlitePool,
    data_dir: PathBuf,
    display_name: String,
    discovery: DiscoveryConfig,
) -> Result<(Arc<P2pRuntime>, mpsc::Sender<HubCommand>), String> {
    // ① 身份：PeerId 跨重启稳定，同事认的是这个。
    // 包成 Arc：P2pSync 与发现层都要用同一份（签名私钥不能复制两份到处传）。
    let identity = Arc::new(
        TeacherIdentity::load_or_create(&data_dir).map_err(|e| format!("读本机身份失败：{e:#}"))?,
    );
    let peer_id = identity.peer_id().to_string();

    // ② 第二本库 hub.db（P2P 事件流水；与 hw.db 分离）。
    let hub_path = data_dir.join("hub.db");
    let hub_url = format!(
        "sqlite://{}?mode=rwc",
        hub_path.to_string_lossy().replace('\\', "/")
    );
    let hub: SharedStore = Arc::new(
        SqliteStore::connect(&hub_url)
            .await
            .map_err(|e| format!("打开 hub.db 失败：{e}"))?,
    );

    // ③ 只订本机的班。
    let classes = load_class_keys(&pool)
        .await
        .map_err(|e| format!("读取本机班级失败：{e}"))?;

    // ④ 信任闸门：peers.json 的快照，之后由 worker 动态放行。
    let peers = Arc::new(PeerStore::open(&data_dir));
    let gate: TrustedPeers = Arc::new(RwLock::new(peers.trusted_peer_ids()));

    // ⑤ 节点（纯 TCP + Noise；mDNS 关掉，学校网络拦 UDP 组播）。
    let (node, rx_events) = P2pNode::start(hub, &identity, classes, Some(gate.clone()))
        .await
        .map_err(|e| format!("启动 P2P 节点失败：{e:#}"))?;

    // ⑥ 同步运行时：签名 + 广播 + 幂等投影 + 离线包留档（data_dir 下的 outbox）。
    let subject = p2p_subject();
    // 本机 owner 教师（单教师桌面）：用于 seq 事件日志归属，读取语义不受影响。
    let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users ORDER BY id LIMIT 1")
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
        .unwrap_or(1);
    let sync = P2pSync::new(
        pool.clone(),
        Arc::clone(&node),
        Arc::clone(&identity),
        data_dir.clone(),
        display_name.clone(),
        subject.clone(),
        teacher_id,
    );

    // ⑦ 引擎（与门面同源：同一份 hw.db + 同一份 warning_model）——不给学科，
    // 学科由作业数据决定（#82）。
    let engine = LocalWarningEngine::new(
        pool.clone(),
        RuleThresholds::default(),
        peer_id.clone(),
    );

    // ⑧ 两条通道：UI → worker 命令、worker → UI 事件。
    let (cmd_tx, cmd_rx) = mpsc::channel::<HubCommand>(64);
    let (ev_tx, ev_rx) = mpsc::channel::<HubEvent>(64);
    let status = Arc::new(Mutex::new(P2pStatusCache::default()));

    // 事件消费者：把 worker 的状态回传写进缓存，供 `p2p_status` 读。
    // **必须有**：没人 drain 的话 64 条就把通道塞满，worker 会卡在 send 上不动。
    tokio::spawn(consume_events(ev_rx, Arc::clone(&status)));

    // 收远端事件 → 幂等 → 投影 → 重算该班预警。
    tokio::spawn(run_p2p_sync(
        sync.clone(),
        rx_events,
        engine.clone(),
        ev_tx.clone(),
    ));

    // UI 命令 + 心跳（宣告在线 / 文件同步 / 健康状态）。
    let rescan = Arc::new(Notify::new());
    let worker = spawn_hub_worker(
        cmd_rx,
        ev_tx,
        pool.clone(),
        engine,
        Some(PeerCtx {
            sync: Some(sync.clone()),
            store: Some(Arc::clone(&peers)),
            gate: Some(gate),
            rescan: Some(Arc::clone(&rescan)),
        }),
        subject.clone(),
    );
    // worker 死了界面必须看得见（否则圆点永远不更新且毫无声息）。
    let status_for_worker = Arc::clone(&status);
    tokio::spawn(async move {
        if let Err(e) = worker.await {
            let msg = format!("同步后台循环意外退出：{e}");
            eprintln!("❌ {msg}");
            if let Ok(mut g) = status_for_worker.lock() {
                g.last_error = Some(msg);
            }
        }
    });

    // ⑨ 发现层：握手服务 4001 + 网段扫描 + 信任分流（老师确认前不同步）。
    tokio::spawn(run_discovery(
        Arc::clone(&node),
        identity,
        Arc::clone(&peers),
        display_name.clone(),
        Arc::clone(&rescan),
        discovery,
    ));

    let rt = Arc::new(P2pRuntime {
        node,
        sync,
        peers,
        peer_id,
        display_name,
        subject,
        started_at: chrono::Local::now().format("%H:%M:%S").to_string(),
        status,
    });
    Ok((rt, cmd_tx))
}

/// 把 worker 回传的事件写进状态缓存（只留状态，事件本体不外传）。
async fn consume_events(mut rx: mpsc::Receiver<HubEvent>, cache: Arc<Mutex<P2pStatusCache>>) {
    while let Some(ev) = rx.recv().await {
        let mut g = match cache.lock() {
            Ok(g) => g,
            // 锁中毒说明别的任务 panic 过；状态栏少更新一次不该拖垮整个 P2P。
            Err(poisoned) => poisoned.into_inner(),
        };
        match ev {
            HubEvent::ConnectionChanged(ok) => g.connection = Some(ok),
            HubEvent::PeersUpdated {
                count,
                names,
                pending,
            } => {
                g.connected = count;
                g.peer_names = names;
                g.pending = pending;
            }
            HubEvent::FileSyncUpdated { at, received, sent } => {
                g.last_file_sync = Some((at, received, sent));
            }
            HubEvent::AcknowledgeFailed { message } => g.last_error = Some(message),
            // 预警刷新走命令重算（`get_warnings`），这里只记条数当心跳，不缓存内容。
            HubEvent::WarningsUpdated { warnings } => {
                g.last_error = None;
                println!("🔄 远端事件已应用，{} 条预警已重算", warnings.len());
            }
        }
    }
    println!("ℹ️ P2P 事件通道关闭（应用退出或后台已停），状态缓存不再更新");
}

/// 同事记录 → 展示层（给前端的信任/待确认名单用）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerDto {
    pub node_id: String,
    pub display_name: String,
    pub last_seen: String,
    pub last_addr: String,
    pub class_keys: Vec<String>,
}

impl From<PeerRecord> for PeerDto {
    fn from(r: PeerRecord) -> Self {
        PeerDto {
            node_id: r.node_id,
            display_name: r.display_name,
            last_seen: r.last_seen,
            last_addr: r.last_addr,
            class_keys: r.class_keys,
        }
    }
}

/// 登录后拉起 P2P：**幂等**的槽位状态机（`Off → Starting → On / Failed`）。
///
/// 放在内核侧而不是 `main.rs` 里，是为了让「登录之后到底会不会把节点拉起来」
/// 这条路径能被单测直接覆盖——GUI 只剩一行调用。
///
/// - 已在 `Starting`/`On`：直接返回（重复登录不会起两个节点）；
/// - 之前 `Failed`：**不自动重试**（反复重启节点只会刷日志，老师看不出所以然），
///   要再试请重启应用；
/// - `HW_P2P=0`：直接返回 `Off`（本机不监听任何端口）。
pub fn ensure_started(
    slot: &Arc<Mutex<P2pSlot>>,
    pool: SqlitePool,
    data_dir: PathBuf,
    display_name: String,
) {
    if !p2p_enabled() {
        println!("ℹ️ HW_P2P=0：本机不启动 P2P，同步功能关闭（单机模式）");
        return;
    }
    {
        let mut guard = match slot.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match &*guard {
            P2pSlot::Starting | P2pSlot::On { .. } => return,
            P2pSlot::Failed(msg) => {
                println!("⚠️ P2P 之前启动失败，仍按单机模式运行：{msg}");
                return;
            }
            P2pSlot::Off => {}
        }
        *guard = P2pSlot::Starting;
    }

    // 状态槽用 Arc 共享：后台任务完成后要回写，而这里只有借用。
    let flag = Arc::clone(slot);
    tauri::async_runtime::spawn(async move {
        let result = boot(pool, data_dir, display_name).await;
        let mut guard = match flag.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match result {
            Ok((rt, tx)) => {
                println!(
                    "✅ P2P 已启动：{}（学科 {}，已信任 {} 位同事）",
                    rt.peer_id,
                    rt.subject,
                    rt.peers.trusted().len()
                );
                *guard = P2pSlot::On { rt, tx };
            }
            Err(msg) => {
                // 零 panic 回退：打日志 + 状态里留原因，界面显示「单机模式」。
                eprintln!("❌ P2P 启动失败（{msg}）——本机继续单机使用（预警照常按本机数据算）");
                *guard = P2pSlot::Failed(msg);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use homework_core::p2p::discovery::DiscoveryConfig;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    /// 借一个当前没被占用的 TCP 端口（测试里绝不能和真机抢 4001/4002）。
    fn free_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let p = l.local_addr().expect("addr").port();
        drop(l);
        p
    }

    async fn temp_hw() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().expect("hw dir");
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(dir.path().join("hw.db"))
                    .create_if_missing(true)
                    .foreign_keys(true),
            )
            .await
            .expect("open hw.db");
        sqlx::migrate!("../../crates/homework-core/migrations")
            .run(&pool)
            .await
            .expect("hw migrations");
        // 走**真实注册路径**（bcrypt 哈希 + 落库），和登录页点「注册并登录」是同一条：
        // 节点自报的名字就是这里返回的 display_name，所以测试必须用真注册而不是插库。
        homework_core::commands::facade::register_user(&pool, "t", "x", "王老师")
            .await
            .expect("register");
        sqlx::query("INSERT INTO classes (teacher_id, name, class_uid) VALUES (1, '五(3)', '五(3)')")
            .execute(&pool)
            .await
            .expect("seed class");
        (dir, pool)
    }

    /// 验收：整套装配能起来，且**不留半成品**——
    /// 身份文件与 hub.db 都真的落盘、PeerId 跨重启稳定（同事认的是它）、
    /// 没连上任何同事时状态是「不可用」而不是报错（离线自治）。
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_boot_brings_up_full_stack() {
        let (hw_dir, pool) = temp_hw().await;
        let data_dir = hw_dir.path().join("data");
        std::fs::create_dir_all(&data_dir).expect("data dir");
        // 端口挪开，别和真机 / 另一条测试抢。
        std::env::set_var("HUB_P2P_TCP_PORT", free_port().to_string());

        let (rt, tx) = boot_with(
            pool.clone(),
            data_dir.clone(),
            "王老师".to_string(),
            DiscoveryConfig {
                port: 0, // 随机握手端口
                scan_enabled: false,
            },
        )
        .await
        .expect("P2P 应能启动");

        assert!(!rt.peer_id.is_empty(), "必须有本机 PeerId");
        assert!(
            data_dir.join("identity.key").exists(),
            "身份密钥应落盘（重启后 PeerId 才不变）"
        );
        assert!(
            data_dir.join("hub.db").exists(),
            "P2P 事件流水那本账应落盘，且与 hw.db 分离"
        );
        assert_eq!(rt.display_name, "王老师", "同事看到的应该是登录后的真名");
        assert!(rt.peers.trusted().is_empty(), "首次使用信任名单为空是合法的");
        assert!(rt.peers.pending().is_empty());

        // UI 命令通道可发：广播一批成绩（单机无同事时 worker 只记 warn，不该崩）。
        tx.send(HubCommand::SyncBatch { items: Vec::new() })
            .await
            .expect("命令通道应可用");

        // 心跳跑一轮后应报出「同步通道不可用」——离线自治，不是故障。
        let mut reported = false;
        for _ in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let cache = rt.status.lock().expect("status lock").clone();
            if cache.connection.is_some() {
                assert_eq!(cache.connection, Some(false), "没有同事时必须是不可用");
                assert_eq!(cache.connected, 0);
                reported = true;
                break;
            }
        }
        assert!(reported, "worker 心跳应至少上报一次连接状态");

        // 同一份 data_dir 再起一次：PeerId 必须一致（否则同事重启一次就认成新机器，
        // 名册里的信任记录全部作废——这是「重启后同事全变待确认」的根）。
        let first_peer_id = rt.peer_id.clone();
        drop(rt);
        drop(tx);
        std::env::set_var("HUB_P2P_TCP_PORT", free_port().to_string());
        let (rt2, _tx2) = boot_with(
            pool,
            data_dir,
            "王老师".to_string(),
            DiscoveryConfig {
                port: 0,
                scan_enabled: false,
            },
        )
        .await
        .expect("第二次启动");
        assert_eq!(
            rt2.peer_id, first_peer_id,
            "重启后 PeerId 必须稳定（身份来自 data/identity.key）"
        );
    }

    /// 验收：登录触发的那条路径（`ensure_started`）能把槽位从 `Off` 推到 `On`，
    /// 且**幂等**——连着调两次只会有一个节点（重复登录是常事）。
    /// 名字这一环也一起锁住：节点自报的名字必须来自真实注册返回的 `display_name`。
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_ensure_started_is_idempotent() {
        let (hw_dir, pool) = temp_hw().await;
        let data_dir = hw_dir.path().join("data");
        std::fs::create_dir_all(&data_dir).expect("data dir");
        std::env::set_var("HUB_P2P_TCP_PORT", free_port().to_string());
        let slot = Arc::new(Mutex::new(P2pSlot::Off));

        // 模拟 login 命令：拿到登录用户 → 用他的 display_name 启动。
        let user = homework_core::commands::facade::login_user(&pool, "t", "x")
            .await
            .expect("真实登录（bcrypt 校验）");
        ensure_started(
            &slot,
            pool.clone(),
            data_dir.clone(),
            user.display_name.clone(),
        );
        // 幂等：立刻再调一次（模拟重复登录），不会把已就绪的节点顶掉。
        ensure_started(&slot, pool.clone(), data_dir, user.display_name.clone());

        let mut ready: Option<String> = None;
        for _ in 0..80 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let g = slot.lock().expect("slot lock");
            match &*g {
                P2pSlot::On { rt, .. } => {
                    assert_eq!(
                        rt.display_name, user.display_name,
                        "同事看到的名字必须来自登录用户的 display_name"
                    );
                    ready = Some(rt.peer_id.clone());
                    break;
                }
                P2pSlot::Failed(msg) => panic!("不该失败却失败：{msg}"),
                _ => {}
            }
        }
        let peer_id = ready.expect("登录后应能启动 P2P 节点");
        assert!(!peer_id.is_empty());
        // 第二次调用没有把状态打回 Starting（否则就是起了两个节点/状态机坏了）。
        assert!(matches!(
            &*slot.lock().expect("slot lock"),
            P2pSlot::On { .. }
        ));
    }

    /// 验收：全局开关 `HW_P2P=0` 时**根本不启动**（老师主动不让本机监听端口的场合），
    /// 槽位必须还停在 `Off`——不能「关了开关却把节点起起来」。
    #[tokio::test]
    async fn test_p2p_switch_blocks_start() {
        std::env::set_var("HW_P2P", "0");
        assert!(!p2p_enabled());
        let slot = Arc::new(Mutex::new(P2pSlot::Off));
        let dir = tempfile::tempdir().expect("dir");
        // pool 用不上（开关关着就该在碰库之前就返回），传空池也无所谓。
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(dir.path().join("unused.db"))
                    .create_if_missing(true),
            )
            .await
            .expect("pool");
        ensure_started(&slot, pool, dir.path().to_path_buf(), "王老师".to_string());
        assert!(
            matches!(&*slot.lock().expect("slot lock"), P2pSlot::Off),
            "HW_P2P=0 时不得启动"
        );
        std::env::set_var("HW_P2P", "1");
        assert!(p2p_enabled());
        std::env::remove_var("HW_P2P");
        assert!(p2p_enabled(), "默认开启");
    }

    /// 验收：学科可配（`HW_P2P_SUBJECT`），默认 Math。
    #[test]
    fn test_subject_switch() {
        std::env::remove_var("HW_P2P_SUBJECT");
        assert_eq!(p2p_subject(), "Math");
        std::env::set_var("HW_P2P_SUBJECT", " 语文 ");
        assert_eq!(p2p_subject(), "语文", "两侧空白应裁掉");
        std::env::set_var("HW_P2P_SUBJECT", "  ");
        assert_eq!(p2p_subject(), "Math", "全空白视为没设");
        std::env::remove_var("HW_P2P_SUBJECT");
    }
}
