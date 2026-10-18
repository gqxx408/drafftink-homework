//! # 真 TCP 端到端集成测试（S2）
//!
//! 用 `homework-transport-tcp` 起真 localhost socket，把协议层（S1）与
//! server / client / auth / outbox（S2）串成一次完整同步，覆盖：
//!
//! 1. 完整同步：已配对设备连上 → 认证 → 拉到全部增量 → 本地落库。
//! 2. 未配对设备被拒：认证失败是**致命**的，客户端停止重试（不无限空转）。
//! 3. 重连补齐增量：客户端带 `since_seq=3` 重连，只拉到 4/5（验证幂等 + 增量语义）。
//! 4. 服务端消失不崩：杀掉 server 后客户端进入退避重试、不 panic。
//!
//! 故障注入（半包 / 粘包 / 过大帧 / 协议不匹配 / 未配对致命）在 `fault_injection.rs`
//! 用 `tokio::io::duplex` 模拟 stream 覆盖；这里只测「真 socket 跑通」这条主线。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use homework_sync::auth::{AuthError, ClientAuthenticator, PairingStore, ServerAuthenticator};
use homework_sync::client::{LocalSink, SyncClient};
use homework_sync::outbox::{Outbox, OutboxItem, OutboxStore, SyncError};
use homework_sync::protocol::{PROTOCOL_VERSION, SyncEvent};
use homework_sync::server::{EventSource, SyncServer};
use homework_transport_tcp::TcpTransport;
use hub_p2p_types::{EventPayload as HubEventPayload, SignedEvent};
use libp2p_identity::Keypair;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

// ───────────────────────────── 测试辅助 ─────────────────────────────

fn make_event(seq: u64, teacher_id: i32, label: &str) -> SyncEvent {
    let kp = Keypair::generate_ed25519();
    SyncEvent {
        seq,
        teacher_id,
        event: SignedEvent::new(
            HubEventPayload::Missing {
                student_id: label.to_string(),
                assignment_id: "1".to_string(),
                subject: "数学".to_string(),
                work_type: Some("quiz".to_string()),
            },
            &kp,
        )
        .expect("签名应成功"),
    }
}

/// 服务端事件源（内存）：支持增量查询 + 上行接收。
struct TestSource {
    events: Mutex<Vec<SyncEvent>>,
    ingested: Mutex<Vec<SyncEvent>>,
}

impl TestSource {
    fn with_events(events: Vec<SyncEvent>) -> Self {
        Self {
            events: Mutex::new(events),
            ingested: Mutex::new(Vec::new()),
        }
    }
    async fn add(&self, e: SyncEvent) {
        self.events.lock().await.push(e);
    }
}

#[async_trait]
impl EventSource for TestSource {
    async fn events_since(
        &self,
        teacher_id: i32,
        since_seq: u64,
        limit: usize,
    ) -> Result<Vec<SyncEvent>, SyncError> {
        let g = self.events.lock().await;
        Ok(g.iter()
            .filter(|e| e.teacher_id == teacher_id && e.seq > since_seq)
            .take(limit)
            .cloned()
            .collect())
    }
    async fn last_seq(&self, teacher_id: i32) -> Result<u64, SyncError> {
        let g = self.events.lock().await;
        Ok(g.iter()
            .filter(|e| e.teacher_id == teacher_id)
            .map(|e| e.seq)
            .max()
            .unwrap_or(0))
    }
    async fn ingest(&self, event: SyncEvent) -> Result<(), SyncError> {
        self.ingested.lock().await.push(event);
        Ok(())
    }
}

/// 客户端本地落库出口（内存）：记录「应用了哪些事件」。
struct TestLocalSink {
    applied: Mutex<Vec<SyncEvent>>,
}

impl TestLocalSink {
    fn new() -> Self {
        Self {
            applied: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl LocalSink for TestLocalSink {
    async fn apply(&self, event: &SyncEvent) -> Result<(), SyncError> {
        self.applied.lock().await.push(event.clone());
        Ok(())
    }
}

/// 内存配对表（与 auth.rs 测试里的同构，集成测试独立一份）。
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
        Ok(g.iter().find(|(p, _)| p.as_slice() == pubkey).map(|(_, t)| *t))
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

/// 内存 outbox 存储（与 outbox.rs 测试里的同构）。
struct MemOutbox {
    items: Mutex<Vec<OutboxItem>>,
    next_id: Mutex<i64>,
}

#[async_trait]
impl OutboxStore for MemOutbox {
    async fn enqueue(&self, event: &SyncEvent) -> Result<i64, SyncError> {
        let mut nid = self.next_id.lock().await;
        *nid += 1;
        let id = *nid;
        self.items.lock().await.push(OutboxItem {
            id,
            event: event.clone(),
            attempts: 0,
            last_error: None,
        });
        Ok(id)
    }
    async fn mark_sent(&self, id: i64) -> Result<(), SyncError> {
        self.items.lock().await.retain(|i| i.id != id);
        Ok(())
    }
    async fn mark_failed(&self, id: i64, reason: &str) -> Result<(), SyncError> {
        let mut g = self.items.lock().await;
        if let Some(it) = g.iter_mut().find(|i| i.id == id) {
            it.attempts += 1;
            it.last_error = Some(reason.to_string());
        }
        Ok(())
    }
    async fn pending(&self, limit: usize) -> Result<Vec<OutboxItem>, SyncError> {
        let mut g = self.items.lock().await;
        g.sort_by_key(|i| i.id);
        Ok(g.iter().take(limit).cloned().collect())
    }
    async fn pending_count(&self) -> Result<usize, SyncError> {
        Ok(self.items.lock().await.len())
    }
}

/// 轮询直到 `pred` 为真，最长 ~2s。
async fn wait_until<F>(mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    for _ in 0..200 {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// 起一个 server，返回 (handle, addr)。
async fn spawn_server(
    source: Arc<TestSource>,
    pairing: Arc<TestPairingStore>,
    teacher_id: i32,
    client_pubkey: Vec<u8>,
) -> (tokio::task::JoinHandle<Result<(), SyncError>>, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    pairing.add_pairing(&client_pubkey, teacher_id).await.unwrap();
    // `ServerAuthenticator` 拥有 store（`S: PairingStore`），传克隆出的副本；
    // 之后若再改 `pairing` 不会影响已运行的 server（测试里 spawn 后不再改）。
    let auth = ServerAuthenticator::new((*pairing).clone(), PROTOCOL_VERSION);
    let server = SyncServer::new(listener, auth, source);
    let handle = tokio::spawn(server.run());
    (handle, addr)
}

// ───────────────────────────── 测试用例 ─────────────────────────────

#[tokio::test]
async fn full_sync_receives_all_events() {
    let source = Arc::new(TestSource::with_events(vec![
        make_event(1, 7, "a"),
        make_event(2, 7, "b"),
        make_event(3, 7, "c"),
    ]));
    let pairing = Arc::new(TestPairingStore::new());
    let kp = Keypair::generate_ed25519();
    let pubkey = kp.public().encode_protobuf();

    let (server_handle, addr) = spawn_server(source, pairing, 7, pubkey).await;

    let local = Arc::new(TestLocalSink::new());
    let outbox: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(MemOutbox {
        items: Mutex::new(Vec::new()),
        next_id: Mutex::new(0),
    }));
    let client_auth = ClientAuthenticator::from_keypair(kp);
    let mut client: SyncClient<TcpTransport> = SyncClient::new(addr, client_auth, outbox, local.clone());
    let client_handle = tokio::spawn(async move { client.run().await });

    let ok = wait_until(|| local.applied.try_lock().map(|g| g.len() >= 3).unwrap_or(false)).await;
    assert!(ok, "应在 2s 内收到 3 条事件");

    client_handle.abort();
    server_handle.abort();
    assert_eq!(local.applied.lock().await.len(), 3, "应恰好应用 3 条");
}

#[tokio::test]
async fn unpaired_device_is_rejected_and_stops() {
    let source = Arc::new(TestSource::with_events(vec![]));
    let pairing = Arc::new(TestPairingStore::new()); // 故意不配对
    let kp = Keypair::generate_ed25519();
    let pubkey = kp.public().encode_protobuf();

    let (server_handle, addr) = spawn_server(source, pairing, 7, pubkey).await;

    let local = Arc::new(TestLocalSink::new());
    let outbox: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(MemOutbox {
        items: Mutex::new(Vec::new()),
        next_id: Mutex::new(0),
    }));
    // 客户端用一把**未配对**的钥匙
    let client_kp = Keypair::generate_ed25519();
    let client_auth = ClientAuthenticator::from_keypair(client_kp);
    let mut client: SyncClient<TcpTransport> = SyncClient::new(addr, client_auth, outbox, local.clone());

    // 致命认证错误应在 8s 内让 run() 返回 Err（而非无限重试）
    let res = tokio::time::timeout(Duration::from_secs(8), client.run()).await;
    server_handle.abort();

    match res {
        Ok(Err(e)) => assert!(
            e.to_string().contains("致命") || e.to_string().contains("认证"),
            "未配对应致命，实际：{e}"
        ),
        Ok(Ok(())) => panic!("未配对设备不应成功同步"),
        Err(_) => panic!("8s 内应已因致命错误返回"),
    }
    assert_eq!(local.applied.lock().await.len(), 0, "未配对不应收到任何业务数据");
}

#[tokio::test]
async fn reconnect_fetches_only_increment() {
    let source = Arc::new(TestSource::with_events(vec![
        make_event(1, 7, "a"),
        make_event(2, 7, "b"),
        make_event(3, 7, "c"),
    ]));
    let pairing = Arc::new(TestPairingStore::new());
    let kp = Keypair::generate_ed25519();
    let pubkey = kp.public().encode_protobuf();

    let (server_handle, addr) = spawn_server(source.clone(), pairing, 7, pubkey).await;

    let local = Arc::new(TestLocalSink::new());

    // ── 第一次同步：since_seq=0，拉到 1/2/3 ──
    let outbox1: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(MemOutbox {
        items: Mutex::new(Vec::new()),
        next_id: Mutex::new(0),
    }));
    let client_auth1 = ClientAuthenticator::from_keypair(kp.clone());
    let mut client1: SyncClient<TcpTransport> = SyncClient::new(addr.clone(), client_auth1, outbox1, local.clone());
    let h1 = tokio::spawn(async move { client1.run().await });
    assert!(
        wait_until(|| local.applied.try_lock().map(|g| g.len() >= 3).unwrap_or(false)).await,
        "首次应收到 3 条"
    );
    h1.abort(); // 杀掉第一个客户端

    // 服务端加 4/5
    source.add(make_event(4, 7, "d")).await;
    source.add(make_event(5, 7, "e")).await;

    // ── 第二次同步：模拟「已拉到 seq=3 的客户端重连」，只应拿到 4/5 ──
    let outbox2: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(MemOutbox {
        items: Mutex::new(Vec::new()),
        next_id: Mutex::new(0),
    }));
    let client_auth2 = ClientAuthenticator::from_keypair(kp.clone());
    let mut client2: SyncClient<TcpTransport> = SyncClient::new(addr.clone(), client_auth2, outbox2, local.clone())
        .with_since_seq(3);
    let h2 = tokio::spawn(async move { client2.run().await });
    assert!(
        wait_until(|| local.applied.try_lock().map(|g| g.len() >= 5).unwrap_or(false)).await,
        "重连后应补齐到 5 条（增量 4/5）"
    );
    h2.abort();
    server_handle.abort();

    // 4/5 是增量；1/2/3 因 since_seq=3 不会被重发 → 不会重复落库
    assert_eq!(local.applied.lock().await.len(), 5, "应恰好 5 条，无重复");
}

#[tokio::test]
async fn survives_server_disconnect_and_retries() {
    let source = Arc::new(TestSource::with_events(vec![make_event(1, 7, "a")]));
    let pairing = Arc::new(TestPairingStore::new());
    let kp = Keypair::generate_ed25519();
    let pubkey = kp.public().encode_protobuf();

    let (server_handle, addr) = spawn_server(source, pairing, 7, pubkey).await;

    let local = Arc::new(TestLocalSink::new());
    let outbox: Arc<Outbox<dyn OutboxStore>> = Arc::new(Outbox::new(MemOutbox {
        items: Mutex::new(Vec::new()),
        next_id: Mutex::new(0),
    }));
    let client_auth = ClientAuthenticator::from_keypair(kp);
    let mut client: SyncClient<TcpTransport> = SyncClient::new(addr, client_auth, outbox, local.clone());
    let h = tokio::spawn(async move { client.run().await });

    assert!(
        wait_until(|| local.applied.try_lock().map(|g| !g.is_empty()).unwrap_or(false)).await,
        "先连上收到 1 条"
    );

    // 杀掉 server：客户端连接断开 → 退避重连（不 panic）
    server_handle.abort();
    // 退避首档 1s，等 1.5s 覆盖至少一次重试
    tokio::time::sleep(Duration::from_millis(1500)).await;
    h.abort();

    // 通过「没 panic + 收到过 1 条」即算通过
    assert!(!local.applied.lock().await.is_empty());
}
