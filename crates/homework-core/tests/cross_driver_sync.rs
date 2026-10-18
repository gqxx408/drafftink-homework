//! # 跨 driver TCP 真数据端到端（#67）
//!
//! 唯一目标：证明「两端都接（先客户端后服务端）」的**真实数据闭环**——
//! 服务端 `EventSource` 是桌面端真 sqlx 实现 [`DesktopEventSource`]（读本机
//! `sync_event_log`），客户端 `LocalSink` / `OutboxStore` 是手机端真 fjall
//! 实现 [`FjallRepo`]，两者经**真 TCP**（[`TcpTransport`]）串一次完整同步。
//!
//! 这是 `homework-sync/tests/tcp_integration.rs`（全套内存 mock）之外的**跨 driver**
//! 那半边：那套证明「协议/状态机/认证/outbox 语义对」，这套证明「两个真实存储
//! driver 在同一进程里零 C 共存、经真 socket 把数据搬过去」。
//!
//! ## 范围（诚实边界）
//!
//! - ✅ **拉取方向（服务端→手机）全真**：桌面 sqlx 里的已发布事件 → 手机 fjall
//!   双写（保真 `sync_inbox` + UI 可读 `p2p_remote_events`）。
//! - ⚠️ **上传方向（手机→服务端）的 `ingest`**：`DesktopEventSource::ingest` 复用
//!   `P2pSync::apply_incoming`，后者依赖一个**真 libp2p 节点**（`P2pNode::start`
//!   要起 swarm + hub.db）。那属于重量级、带网络的启动，不适合放进确定性集成测试；
//!   其投影逻辑（验签 → 幂等闸门 → `p2p_remote_events`）已由 `homework-core`
//!   的 `p2p::sync` 单测 + 应用级 `apps/desktop-tauri/tests/p2p_sync.rs`（那套才
//!   起真 `P2pSync`）覆盖。本文件只把「读方向」的跨 driver 闭环钉死。
//!
//! 红线维持：`homework-sync` 仍**不**依赖 sqlx / libp2p 网络栈；本测试在
//! `homework-core` 里跑（core 本来就持 sqlx），fjall 纯 Rust 零 C，与 sqlx 的
//! `libsqlite3-sys` 无符号冲突，可同进程共存。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use homework_core::p2p::DesktopEventSource;
use homework_sync::auth::{AuthError, ClientAuthenticator, PairingStore, ServerAuthenticator};
use homework_sync::client::{LocalSink, SyncClient};
use homework_sync::outbox::{Outbox, OutboxStore};
use homework_sync::protocol::PROTOCOL_VERSION;
use homework_sync::server::{EventSource, SyncServer};
use homework_storage_sqlite::{FjallBackend, FjallRepo};
use homework_ports::snapshot::SnapshotRepository;
use homework_transport_tcp::TcpTransport;
use hub_p2p::{EventPayload, SignedEvent};
use libp2p_identity::Keypair;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::SqlitePool;
use std::str::FromStr;
use tokio::net::TcpListener;

// ───────────────────────────── 构造辅助 ─────────────────────────────

/// 桌面端服务端事件源：起一个内存 sqlx 池、跑全部迁移（含本次新增的
/// `sync_event_log`），把给定的已签名本地事件灌进 seq 日志（模拟
/// `P2pSync::publish_dual_channel` 的 drain 任务写入）。
///
/// `teacher_id` 恒为 1（桌面单教师）；`events_since`/`last_seq` 忽略入参、
/// 永远服务本机这一位，故直接给本机教师灌事件即可。
async fn desktop_pool(events: &[SignedEvent]) -> SqlitePool {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")
        .unwrap()
        .create_if_missing(true);
    let pool = SqlitePool::connect_with(opts).await.unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();

    for ev in events {
        sqlx::query(
            "INSERT INTO sync_event_log (teacher_id, event_id, payload_json, author, ts) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(1i32)
        .bind(ev.event_id.to_string())
        .bind(serde_json::to_string(ev).unwrap())
        .bind(&ev.author)
        .bind(ev.timestamp.to_rfc3339())
        .execute(&pool)
        .await
        .unwrap();
    }
    pool
}

/// 手机端 fjall 后端：内存 + 迁移 + 种一个本机班级（`class_uid = "cls-1"`）。
///
/// 班级是 `flatten_to_remote` 的路由前提：事件里的跨机器学号 `hw-cls-1-0001`
/// 要能用本机班级键反解，才会展平成 `p2p_remote_events`（否则只留保真副本）。
fn phone_backend() -> Arc<FjallBackend> {
    let backend = Arc::new(FjallBackend::open_in_memory().unwrap());
    backend.migrate().unwrap();
    let seeder = FjallRepo::new(backend.clone());
    seeder.seed_class(1, 1, "初三(2)班", "cls-1").unwrap();
    seeder.seed_student(1, 1, "0001", "张三").unwrap();
    backend
}

/// 造一条已签名的成绩事件（跨机器学号 `hw-cls-1-{学号}`）。
fn grade_signed_event(student_number: &str, assignment: &str, score: f32) -> SignedEvent {
    let kp = Keypair::generate_ed25519();
    SignedEvent::new(
        EventPayload::Grade {
            student_id: format!("hw-cls-1-{student_number}"),
            assignment_id: assignment.to_string(),
            score,
            max_score: 100.0,
            subject: "数学".to_string(),
            work_type: "quiz".to_string(),
        },
        &kp,
    )
    .expect("签名应成功")
}

/// 内存配对表（与 `tcp_integration.rs` / `auth.rs` 测试同构）。
#[derive(Clone)]
#[allow(clippy::type_complexity)]
struct TestPairingStore {
    pairs: Arc<std::sync::Mutex<Vec<(Vec<u8>, i32)>>>,
}

impl TestPairingStore {
    fn new() -> Self {
        Self {
            pairs: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }
}

#[async_trait]
impl PairingStore for TestPairingStore {
    async fn teacher_of(&self, pubkey: &[u8]) -> Result<Option<i32>, AuthError> {
        let g = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        Ok(g.iter()
            .find(|(p, _)| p.as_slice() == pubkey)
            .map(|(_, t)| *t))
    }
    async fn add_pairing(&self, pubkey: &[u8], teacher_id: i32) -> Result<(), AuthError> {
        let mut g = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        if !g.iter().any(|(p, _)| p.as_slice() == pubkey) {
            g.push((pubkey.to_vec(), teacher_id));
        }
        Ok(())
    }
    async fn list_pairings(&self) -> Result<Vec<(Vec<u8>, i32)>, AuthError> {
        Ok(self
            .pairs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }
}

/// 轮询直到异步 `pred` 为真，最长 ~3s（跨 driver 落库比内存 mock 略慢，放宽）。
async fn wait_until_async<F, Fut>(mut pred: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if pred().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

// ───────────────────────────── 测试用例 ─────────────────────────────

/// 核心闭环：桌面 sqlx 里的 2 条成绩事件经真 TCP 拉到手机，手机 fjall 双写。
///
/// 断言的每一处都落在**真实存储**上（不是内存 Vec）：
/// - `sync_inbox`：保真副本（整条 `SignedEvent`，键 = event_id）。
/// - `p2p_remote_events`：UI 可读的展平行（按本机班级键 `cls-1` 反解学号）。
#[tokio::test]
async fn desktop_sqlx_source_feeds_phone_fjall_over_real_tcp() {
    // ── 桌面（服务端）：真 sqlx + 本机已发布事件 ──
    let e1 = grade_signed_event("0001", "2026-10-01|quiz", 92.0);
    let e2 = grade_signed_event("0001", "2026-10-02|quiz", 85.0);
    let e1_id = e1.event_id.to_string();
    let e2_id = e2.event_id.to_string();
    let pool = desktop_pool(&[e1, e2]).await;

    // ── 手机（客户端）：真 fjall，三份 FjallRepo 共享同一后端 ──
    // （LocalSink 写 / Outbox 待发 / 断言读，均同库）
    let backend = phone_backend();
    let local_repo = FjallRepo::new(backend.clone());
    let outbox_repo = FjallRepo::new(backend.clone());
    let assert_repo = FjallRepo::new(backend.clone());

    // ── 起服务端：真 DesktopEventSource 读 seq 日志 ──
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let pairing = TestPairingStore::new();
    let kp = Keypair::generate_ed25519();
    pairing
        .add_pairing(&kp.public().encode_protobuf(), 1)
        .await
        .unwrap();
    let auth = ServerAuthenticator::new(pairing, PROTOCOL_VERSION);
    let source: Arc<dyn EventSource> = DesktopEventSource::new(pool, 1, None);
    let server = SyncServer::new(listener, auth, source);
    let server_handle = tokio::spawn(server.run());

    // ── 起客户端：真 FjallRepo 同时当 OutboxStore + LocalSink ──
    let local: Arc<dyn LocalSink> = Arc::new(local_repo);
    let outbox: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(outbox_repo));
    let client_auth = ClientAuthenticator::from_keypair(kp);
    let mut client: SyncClient<TcpTransport> =
        SyncClient::new(addr, client_auth, outbox, local.clone());
    let client_handle = tokio::spawn(async move { client.run().await });

    // ── 等手机把 2 条都落进 p2p_remote_events ──
    let ok = wait_until_async(|| async {
        assert_repo
            .remote_events("cls-1", "0001", "")
            .await
            .map(|v| v.len() >= 2)
            .unwrap_or(false)
    })
    .await;
    client_handle.abort();
    server_handle.abort();

    assert!(
        ok,
        "手机应在 3s 内经真 TCP 拉齐桌面 2 条成绩并展平到 p2p_remote_events"
    );

    // 保真副本：两条 SignedEvent 原样在 sync_inbox（键 = event_id）。
    let inbox1 = assert_repo.read_inbox_event(&e1_id).unwrap();
    let inbox2 = assert_repo.read_inbox_event(&e2_id).unwrap();
    assert!(inbox1.is_some(), "e1 保真副本必须在 sync_inbox");
    assert!(inbox2.is_some(), "e2 保真副本必须在 sync_inbox");
    assert_eq!(inbox1.unwrap().event_id.to_string(), e1_id);
    assert_eq!(inbox2.unwrap().event_id.to_string(), e2_id);

    // UI 可读：恰好 2 条 grade 展平行，分数与桌面一致。
    let remotes = assert_repo.remote_events("cls-1", "0001", "").await.unwrap();
    assert_eq!(remotes.len(), 2, "应恰好展平 2 条远端成绩，无重复");
    assert!(remotes.iter().all(|r| r.kind == "grade"), "均为 grade");
    let scores: Vec<f64> = remotes.iter().map(|r| r.score.unwrap()).collect();
    assert!(scores.contains(&92.0) && scores.contains(&85.0), "分数应为 {scores:?}");
    assert!(
        remotes.iter().all(|r| r.work_type == "quiz"),
        "work_type 应透传为 quiz"
    );
}

/// 增量语义的跨 driver 版：手机已应用到某 seq 后重连，只补增量、不重复落库。
///
/// 用 `with_since_seq(1)` 模拟「上次已拉到 seq=1 的手机」，这次只应拿到 seq=2
/// 那一条——`p2p_remote_events` 恰好 1 条（不是 2），证明 `since_seq` 语义跨 driver 成立。
#[tokio::test]
async fn phone_reconnect_fetches_only_increment_across_drivers() {
    let e1 = grade_signed_event("0001", "2026-10-01|quiz", 92.0); // seq=1
    let e2 = grade_signed_event("0001", "2026-10-02|quiz", 85.0); // seq=2
    let e1_id = e1.event_id.to_string();
    let e2_id = e2.event_id.to_string();
    let pool = desktop_pool(&[e1, e2]).await;

    let backend = phone_backend();
    let local_repo = FjallRepo::new(backend.clone());
    let outbox_repo = FjallRepo::new(backend.clone());
    let assert_repo = FjallRepo::new(backend.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let pairing = TestPairingStore::new();
    let kp = Keypair::generate_ed25519();
    pairing
        .add_pairing(&kp.public().encode_protobuf(), 1)
        .await
        .unwrap();
    let auth = ServerAuthenticator::new(pairing, PROTOCOL_VERSION);
    let source: Arc<dyn EventSource> = DesktopEventSource::new(pool, 1, None);
    let server = SyncServer::new(listener, auth, source);
    let server_handle = tokio::spawn(server.run());

    let local: Arc<dyn LocalSink> = Arc::new(local_repo);
    let outbox: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(outbox_repo));
    let client_auth = ClientAuthenticator::from_keypair(kp);
    // 关键：声称已应用到 seq=1 → 只应增量拉到 seq=2。
    let mut client: SyncClient<TcpTransport> =
        SyncClient::new(addr, client_auth, outbox, local.clone()).with_since_seq(1);
    let client_handle = tokio::spawn(async move { client.run().await });

    let ok = wait_until_async(|| async {
        assert_repo
            .remote_events("cls-1", "0001", "")
            .await
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    })
    .await;
    // 再等一小段，确认不会继续灌进第 2 条（增量只有 1 条）。
    tokio::time::sleep(Duration::from_millis(200)).await;
    client_handle.abort();
    server_handle.abort();

    assert!(ok, "手机应至少拉到增量 seq=2 那一条");
    let remotes = assert_repo.remote_events("cls-1", "0001", "").await.unwrap();
    assert_eq!(
        remotes.len(),
        1,
        "since_seq=1 后只应收到 seq=2 一条增量，无重复"
    );
    // 收到的是 seq=2（85 分）那条，不是 seq=1（92 分）。
    assert_eq!(remotes[0].score, Some(85.0));
    // 保真副本里也只有 seq=2 那条（seq=1 从未下发）。
    assert!(assert_repo.read_inbox_event(&e1_id).unwrap().is_none());
    assert!(assert_repo.read_inbox_event(&e2_id).unwrap().is_some());
}
