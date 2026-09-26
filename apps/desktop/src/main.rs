//! 作业统计系统入口。
//!
//! ## 启动顺序（每一步都不阻断启动）
//! 1. `data/hw.db`：老师自己的账本（班级/学生/作业/成绩），跑本工程迁移；
//! 2. `data/identity.key` + `data/hub_secret`：本机 P2P 身份与本地密钥，首启生成；
//! 3. 读 `data/config.json` 定模式：**Standalone**（单机）或 **P2P**（默认，局域网同步）；
//! 4. `data/hub.db`：hub-core 的第二本账（聚合档案/预警/规则/事件流水），播种两条预警规则；
//! 5. P2P 模式才起 libp2p 节点（mDNS 发现 + 按班级订阅），起不来就**静默降级为单机**；
//! 6. 起同步后台任务（`spawn_hub_worker` + `run_p2p_sync`），最后拉起 egui 界面。
//!
//! 为什么"连不上同事"必须能不拦启动：学校没有服务器，老师的电脑开机就要能用，
//! 网络好不好、同事在不在线，都不能变成"软件打不开"。数据本机有、预警本机算，
//! 同步只是增量。

use std::str::FromStr;
use std::sync::Arc;

use eframe::egui;
use tokio::sync::mpsc;

use hw_tracker::commands::HubEvent;
use hw_tracker::config::{Config, HubMode};
use hw_tracker::hub::{LocalWarningEngine, RuleThresholds};
use hw_tracker::p2p::{P2pNode, P2pSync, TeacherIdentity};
use hw_tracker::{app, db, hub, p2p};

#[tokio::main]
async fn main() -> eframe::Result<()> {
    // ── 0. 启动自检：一眼确认相对路径解析到了哪里 ──
    // exe 搬家后最典型的问题就是"data 建到了别的目录"：这里把工作目录、
    // 数据目录、数据库文件的绝对路径打出来，日志与肉眼都能直接核对。
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let data_dir_abs = cwd.join("./data");
    println!("[boot] cwd      = {}", cwd.display());
    println!("[boot] data_dir = {}", data_dir_abs.display());
    println!("[boot] db_path  = {}", data_dir_abs.join("hw.db").display());

    // ── 1. 老师自己的账本 ──
    let pool = db::init_db().await.expect("数据库初始化失败");

    // ── 2. 身份与本地密钥（首启生成；失败不拦启动，只是这次不组网） ──
    let data_dir = std::path::PathBuf::from("./data");
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        eprintln!("[P2P] 创建 data 目录失败：{e}");
    }
    let identity: Option<Arc<TeacherIdentity>> =
        match TeacherIdentity::load_or_create(&data_dir) {
            Ok(id) => {
                println!("[P2P] 本机身份 {}（{}）", id.peer_id(), id.path().display());
                Some(Arc::new(id))
            }
            Err(e) => {
                eprintln!("[P2P] 身份初始化失败：{e}（本次以降级方式运行）");
                None
            }
        };
    if let Err(e) = p2p::ensure_hub_secret(&data_dir) {
        eprintln!("[P2P] hub_secret 初始化失败：{e}");
    }

    // ── 3. 模式与学科 ──
    let config = Config::load();
    let mode = config
        .as_ref()
        .map(|c| c.hub_mode)
        .unwrap_or(HubMode::P2P);
    println!("[boot] mode     = {}（配置文件缺失/损坏时默认 P2P）", mode.as_str());
    // 学科沿用环境变量 HUB_SUBJECT（默认 Math）：hw.db 的 assignments.subject 一直是空串。
    let subject_str = std::env::var("HUB_SUBJECT").unwrap_or_else(|_| "Math".into());
    let subject = hub_core::Subject::from_str(&subject_str).unwrap_or(hub_core::Subject::Other);

    // ── 4. hub.db + 预警规则阈值 ──
    let hub_store = match db::init_hub_db().await {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("[Hub] hub.db 初始化失败：{e}（阈值改用默认值）");
            None
        }
    };
    let thresholds = match &hub_store {
        Some(store) => {
            if let Err(e) = hub::seed_default_rules(store).await {
                eprintln!("[Hub] 播种预警规则失败：{e}");
            }
            RuleThresholds::load(store).await
        }
        None => RuleThresholds::default(),
    };
    println!(
        "[Hub] 预警阈值：下滑 {} 分 / 连续 {} 次 / 近 14 天缺交 {} 次（可在 hub.db 的 warning_rules 里改）",
        thresholds.drop_threshold, thresholds.drop_consecutive, thresholds.missing_count
    );

    // ── 5. 数据库后台打工人 ──
    let (db_tx, db_rx_worker) = mpsc::channel(100);
    let (db_tx_app, db_rx_app) = mpsc::channel(100);
    tokio::spawn(db::worker::run_db_worker(db_rx_worker, db_tx_app, pool.clone()));

    // ── 6. 同步/预警通道 ──
    let (hub_tx, hub_rx_worker) = mpsc::channel(100);
    let (hub_tx_app, hub_rx_app) = mpsc::channel(100);

    let peer_id = identity
        .as_ref()
        .map(|i| i.peer_id().to_string())
        .unwrap_or_default();
    let engine = LocalWarningEngine::new(pool.clone(), thresholds, subject, peer_id);

    // ── 7. P2P：起得来就组网，起不来就是单机（不拦启动） ──
    // 同事信任列表（TOFU）：./data/peers.json；闸门名单先按文件内容建好。
    let peer_store = Arc::new(p2p::PeerStore::open(&data_dir));
    let rescan = Arc::new(tokio::sync::Notify::new());
    let trusted: hub_p2p::TrustedPeers =
        Arc::new(std::sync::RwLock::new(peer_store.trusted_peer_ids()));
    let p2p_sync = start_p2p(
        mode,
        identity.clone(),
        hub_store.as_ref(),
        &pool,
        &engine,
        &hub_tx_app,
        &subject_str,
        Arc::clone(&peer_store),
        Arc::clone(&rescan),
        Arc::clone(&trusted),
        &data_dir,
        &config.as_ref().and_then(|c| c.sync_folder.clone()),
    )
    .await;

    // 实际在跑的模式：配置说要 P2P，但节点没起来（没身份/hub.db 不可用/端口被占）时，
    // 本次就是单机。状态栏显示"实际"而不是"期望"，免得老师以为在同步其实没在同步。
    let effective_mode = if p2p_sync.is_some() {
        HubMode::P2P
    } else {
        HubMode::Standalone
    };
    if p2p_sync.is_none() && mode.is_p2p() {
        eprintln!("[P2P] 本次以单机模式运行：数据与预警全在本机，不影响使用");
    }

    // ── 8. 同步后台：收命令、算预警、报状态（含 TOFU 确认/手动扫描） ──
    let peer_ctx = p2p_sync.as_ref().map(|sync| hub::PeerCtx {
        sync: Some(sync.clone()),
        store: Some(Arc::clone(&peer_store)),
        gate: Some(Arc::clone(&trusted)),
        rescan: Some(Arc::clone(&rescan)),
    });
    // 返回任务句柄：界面侧监测它是否意外退出（退出 = 预警/圆点永远不更新）。
    let hub_worker = hub::spawn_hub_worker(
        hub_rx_worker,
        hub_tx_app.clone(),
        pool.clone(),
        engine,
        peer_ctx,
        subject_str,
    );

    // ── 9. 无头模式（双进程/容器联调用）：不起界面，同步栈原地跑 ──
    // HW_HEADLESS=1 时：自动信任扫描到的同事（等价于老师点"信任"），
    // 并周期打印已连同事数，供联调脚本断言"互相发现"。
    if std::env::var("HW_HEADLESS").as_deref() == Ok("1") {
        println!("[Headless] 无头模式：不启动界面，P2P 同步栈保持运行");
        let auto_store = Arc::clone(&peer_store);
        let auto_gate = Arc::clone(&trusted);
        let auto_sync = p2p_sync.clone();
        tokio::spawn(async move {
            loop {
                if let Some(sync) = auto_sync.as_ref() {
                    // auto_store/auto_gate 都是 Arc，不是 Option，直接解引用用。
                    let store = auto_store.as_ref();
                    for p in store.pending() {
                        // trust 返回 Ok(false) 表示已在名单里（幂等），同样无需处理。
                        if matches!(store.trust(&p), Ok(true)) {
                            // 无头模式没有"老师点信任"这一步：直接放行内存闸门，
                            // 否则 libp2p 层会把刚信任的同事立刻断开。
                            if let Ok(mut set) = auto_gate.write() {
                                set.insert(p.node_id.clone());
                            }
                            if !p.last_addr.is_empty() {
                                let _ = sync.node().dial_peer(&p.last_addr, &p.node_id);
                            }
                            println!("[Headless] 已自动信任同事 {}", p.display_name);
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        });
        loop {
            if let Some(sync) = &p2p_sync {
                println!(
                    "[Headless] 已连同事数 = {}",
                    sync.node().peer_count().await
                );
            } else {
                println!("[Headless] 单机模式（未组网）");
            }
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        }
    }

    // ── 10. 界面 ──
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 640.0])
            .with_title("作业统计系统"),
        ..Default::default()
    };

    eframe::run_native(
        "作业统计系统",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(app::MyApp::new(
                cc,
                db_tx,
                db_rx_app,
                hub_tx,
                hub_rx_app,
                effective_mode,
                config,
                hub_worker,
            )))
        }),
    )
}

/// 启动局域网 P2P：注入身份、读本机班级、订阅班级主题、
/// 拉起接收循环与 **TCP 扫描发现层**（握手服务 + 定时扫描 + TOFU 信任分流）。
///
/// 返回 `None` 表示这次不组网（单机模式 / 没有身份 / hub.db 不可用 / 起节点失败），
/// 调用方据此走"纯本地"路径——**预警照算，只是少了同事的数据**。
#[allow(clippy::too_many_arguments)]
async fn start_p2p(
    mode: HubMode,
    identity: Option<Arc<TeacherIdentity>>,
    hub_store: Option<&hub_core::store::SharedStore>,
    pool: &sqlx::SqlitePool,
    engine: &LocalWarningEngine,
    events: &mpsc::Sender<HubEvent>,
    subject: &str,
    peer_store: Arc<p2p::PeerStore>,
    rescan: Arc<tokio::sync::Notify>,
    trusted: hub_p2p::TrustedPeers,
    data_dir: &std::path::Path,
    // 配置里的共享交换目录（通道 B；None = 未配置）。
    config_sync_folder: &Option<String>,
) -> Option<P2pSync> {
    if !mode.is_p2p() {
        println!("[P2P] 单机模式：不参与局域网同步");
        return None;
    }
    let (Some(identity), Some(store)) = (identity, hub_store) else {
        eprintln!("[P2P] 缺少身份或 hub.db，本次以单机方式运行");
        return None;
    };

    // libp2p 数据通道固定端口（4002）：重启后地址不变，peers.json 的 last_addr 才能秒级直连。
    if std::env::var("HUB_P2P_TCP_PORT").is_err() {
        std::env::set_var("HUB_P2P_TCP_PORT", p2p::node::LIBP2P_TCP_PORT.to_string());
    }
    // 握手端口默认 4001；同一台机器跑两套（联调）时可用 P2P_DISCOVERY_PORT 错开。
    let discovery_port = std::env::var("P2P_DISCOVERY_PORT")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(p2p::P2P_PORT);

    // 本机老师带的班 → 只订阅这些班的主题（别人的班一个都不订）。
    let classes = match p2p::load_class_keys(pool).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[P2P] 读取班级列表失败：{e}（本次以单机方式运行）");
            return None;
        }
    };
    println!(
        "[P2P] 本机班级：{}",
        if classes.is_empty() {
            "（还没有班级，开班后自动补订阅）".to_string()
        } else {
            classes
                .iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>()
                .join("、")
        }
    );

    match P2pNode::start(store.clone(), &identity, classes, Some(trusted)).await {
        Ok((node, rx)) => {
            // 老师昵称：离线包与上线宣告共用（读不到就用 PeerId 短前缀兜底）。
            let display_name = hub::worker::teacher_display_name(pool).await;
            let sync = P2pSync::new(
                pool.clone(),
                Arc::clone(&node),
                Arc::clone(&identity),
                data_dir.to_path_buf(),
                display_name.clone(),
                subject.to_string(),
            );
            // 配置里已有的共享目录：启动即生效（通道 B 无需老师再操作）。
            if let Some(folder) = &config_sync_folder {
                sync.set_sync_folder(folder.clone());
            }
            // 后台接收：验签 → 幂等 → 投影 → 触发该班预警重算 → 回传 UI。
            tokio::spawn(p2p::run_p2p_sync(
                sync.clone(),
                rx,
                engine.clone(),
                events.clone(),
            ));
            // 发现层：握手服务 + 定时 TCP 扫描 + TOFU 信任分流。
            tokio::spawn(p2p::run_discovery(
                Arc::clone(&node),
                identity,
                peer_store,
                display_name,
                rescan,
                p2p::DiscoveryConfig {
                    port: discovery_port,
                    scan_enabled: true,
                },
            ));
            println!(
                "[P2P] 已加入局域网同步（TCP 扫描发现：握手端口 {}，数据端口 {}）",
                p2p::P2P_PORT,
                p2p::node::LIBP2P_TCP_PORT
            );
            Some(sync)
        }
        Err(e) => {
            eprintln!("[P2P] 启动节点失败：{e}（本次以单机方式运行，数据与预警不受影响）");
            None
        }
    }
}
