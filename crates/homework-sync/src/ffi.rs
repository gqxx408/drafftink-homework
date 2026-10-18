//! # FFI 友好的同步门面（规格 §9：移动端集成）
//!
//! 把 `SyncClient` 的「重连状态机 + tokio 任务」封装成一个可被 Android（UniFFI）/
//! 鸿蒙（napi-ohos）直接调用的 [`SyncManager`]：
//!
//! - [`SyncStatus`]：UI 只关心的 6 个语义状态（Idle/Connecting/Connected/Syncing/Reconnecting/Error）
//! - [`SyncStatusCallback`]：状态变化回调（binding 层实现，UI 切主线程自己负责）
//! - [`SyncManager`]：持有 tokio runtime handle，spawn `client.run()`，start/stop 控生命周期
//!
//! ⚠️ 本模块**不依赖** uniffi / napi——FFI 框架相关的 `#[uniffi::export]` / `#[napi]`
//! 包裹放在 `bindings/android-uniffi` 与 `bindings/harmony-napi`，符合
//! 「core 依赖树不含 android/jni/napi/ohos」红线。binding 层只需持有一个
//! `Arc<SyncManager<TcpTransport>>` 并把它接到各自的回调接口即可。
//!
//! ⚠️ `SyncManager` 对传输层**泛型**（`T: Transport`），本 crate 只依赖 `homework_ports::Transport`
//! 端口、不绑定具体传输——具体的 `TcpTransport` 由移动端 binding 在实例化时注入，
//! 呼应规格 §2「只依赖 Transport 端口，不依赖具体传输实现」的分层红线。

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use libp2p_identity::Keypair;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::auth::ClientAuthenticator;
use crate::client::{LocalSink, SyncClient};
use crate::outbox::{Outbox, OutboxStore};
use crate::protocol::PROTOCOL_VERSION;
use crate::state_machine::ConnState;
use homework_ports::Transport;

/// `Outbox` 的 dyn 存储别名（与 `client.rs` 内部一致）。
type DynOutboxStore = dyn OutboxStore;

/// UI 只关心的同步状态（规格 §9.1：Connected / Reconnecting / Syncing / Error）。
///
/// 与 [`crate::state_machine::ConnState`] 的区别：后者是内部重连状态机的精细态
/// （含 `Handshake` / `Disconnected`），`SyncStatus` 是给 UI 的**语义聚合**——
/// 例如 `Handshake` 在 UI 上仍算「连接中」，不单独暴露。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncStatus {
    /// 空闲（未启动 / 已停止）。
    Idle,
    /// 正在建连 / 握手认证中。
    Connecting,
    /// 已连接，可拉取 / 推送。
    Connected,
    /// 正在拉取增量。
    Syncing,
    /// 连接断开，退避后重连中。
    Reconnecting,
    /// 致命错误（认证被拒 / 版本不匹配等），不重试，携带原因。
    Error(String),
}

impl SyncStatus {
    /// 给 Kotlin / ArkTS 用的稳定字符串（避免直接耦合 Rust 枚举变体名）。
    pub fn as_str(&self) -> &'static str {
        match self {
            SyncStatus::Idle => "Idle",
            SyncStatus::Connecting => "Connecting",
            SyncStatus::Connected => "Connected",
            SyncStatus::Syncing => "Syncing",
            SyncStatus::Reconnecting => "Reconnecting",
            SyncStatus::Error(_) => "Error",
        }
    }

    /// 从内部连接状态映射（只在语义变化时由 `SyncClient` 切换，UI 不会收到抖动）。
    pub fn from_conn_state(s: &ConnState) -> SyncStatus {
        match s {
            ConnState::Disconnected => SyncStatus::Idle,
            ConnState::Connecting | ConnState::Handshake => SyncStatus::Connecting,
            ConnState::Connected => SyncStatus::Connected,
            ConnState::Syncing => SyncStatus::Syncing,
            ConnState::Reconnecting => SyncStatus::Reconnecting,
            ConnState::Fatal(reason) => SyncStatus::Error(reason.clone()),
        }
    }
}

/// 状态变化回调：由 binding 层实现（Kotlin `callback_interface` / ArkTS `ThreadsafeFunction`）。
///
/// ⚠️ 同步回调（非 async）：`on_status` 在 tokio worker 线程上被调用，**不是 UI 线程**。
/// binding 层必须自己把状态切回主线程再刷新 `@State` / `LiveData`。
pub trait SyncStatusCallback: Send + Sync {
    /// 状态变化（携带语义状态，UI 据此切换界面）。
    fn on_status(&self, status: SyncStatus);
}

/// 同步门面：把 `SyncClient` + tokio 任务封装成「start / stop」生命周期。
///
/// 对传输层泛型（`T: Transport`）；移动端 binding 用 `TcpTransport` 实例化，
/// 本 crate 自己不绑具体传输（规格 §2 分层红线）。
///
/// ⚠️ 持有 `tokio::runtime::Handle`（由调用方传入其**单例** runtime，
/// 不自己 `new` 一个 runtime——移动端 binding 层已有单例 tokio，避免多 runtime 冲突）。
pub struct SyncManager<T>
where
    T: Transport + 'static,
    T::Stream: AsyncRead + AsyncWrite + Send + Sync + Unpin,
{
    keypair: Keypair,
    version: u32,
    outbox: Arc<Outbox<DynOutboxStore>>,
    local: Arc<dyn LocalSink>,
    callback: Arc<dyn SyncStatusCallback>,
    runtime: Handle,
    stop_token: Arc<AtomicBool>,
    task: Mutex<Option<JoinHandle<()>>>,
    _m: PhantomData<fn() -> T>,
}

impl<T> SyncManager<T>
where
    T: Transport + 'static,
    T::Stream: AsyncRead + AsyncWrite + Send + Sync + Unpin,
{
    /// 构造门面。
    ///
    /// - `keypair`：本机 Ed25519 密钥对（扫码配对时由调用方注入）。
    /// - `outbox_store`：上行事件持久化（写本地优先 + 重放），移动端接 fjall / sqlx。
    /// - `local`：下行事件落库出口（接移动端 driver）。
    /// - `callback`：状态变化回调（刷新 UI）。
    /// - `runtime`：调用方的单例 tokio runtime handle（用于 spawn 同步任务）。
    pub fn new(
        keypair: Keypair,
        outbox_store: impl OutboxStore + 'static,
        local: Arc<dyn LocalSink>,
        callback: Arc<dyn SyncStatusCallback>,
        runtime: Handle,
    ) -> Self {
        let outbox: Arc<Outbox<DynOutboxStore>> = Arc::new(Outbox::new(outbox_store));
        Self {
            keypair,
            version: PROTOCOL_VERSION,
            outbox,
            local,
            callback,
            runtime,
            stop_token: Arc::new(AtomicBool::new(false)),
            task: Mutex::new(None),
            _m: PhantomData,
        }
    }

    /// 启动同步：在后台 tokio 任务里跑 `SyncClient::run()`。
    ///
    /// 重复调用安全：会先清掉上一个任务再启新的（例如切换服务器地址）。
    pub fn start(&self, addr: &str) {
        // 清掉旧任务（置位令牌 + abort），防止多个 client 并发跑
        self.clear_task();
        // 复位令牌，否则 run() 循环顶端会立刻退出
        self.stop_token.store(false, Ordering::SeqCst);

        let mut client: SyncClient<T> = SyncClient::new(
            addr.to_string(),
            ClientAuthenticator::new(self.keypair.clone(), self.version),
            self.outbox.clone(),
            self.local.clone(),
        )
        .with_status_callback(self.callback.clone())
        .with_stop_token(self.stop_token.clone());

        let callback = self.callback.clone();
        let handle = self.runtime.spawn(async move {
            // Ok = 被 stop 主动结束；Err = 致命错误（认证被拒 / 版本不匹配等）
            if let Err(e) = client.run().await {
                callback.on_status(SyncStatus::Error(e.to_string()));
            }
            // 正常 / 致命结束都不在这里再 emit Idle：stop() 已发 Idle，fatal 已发 Error。
        });
        *self.task.lock().unwrap() = Some(handle);
    }

    /// 主动停止：取消后台任务 + 复位令牌 + 通知 UI 回到 Idle。
    ///
    /// 对应规格 §9.4「App 进入后台 → 取消网络请求」。abort 保证即时生效
    /// （即便 client 正阻塞在建连 / 读帧），同时直接 emit `Idle` 让 UI 确定归位。
    pub fn stop(&self) {
        self.stop_token.store(true, Ordering::SeqCst);
        if let Some(h) = self.task.lock().unwrap().take() {
            h.abort();
        }
        self.callback.on_status(SyncStatus::Idle);
    }

    /// 仅清理旧任务（供 `start` 重入用）：置位令牌 + abort，但不 emit Idle、不动 callback。
    fn clear_task(&self) {
        self.stop_token.store(true, Ordering::SeqCst);
        if let Some(h) = self.task.lock().unwrap().take() {
            h.abort();
        }
    }

    /// 当前有没有后台任务在跑（供 UI / 测试观测）。
    pub fn is_running(&self) -> bool {
        self.task.lock().unwrap().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::LocalSink;
    use crate::outbox::{OutboxItem, OutboxStore, SyncError};
    use crate::protocol::SyncEvent;
    use async_trait::async_trait;
    use homework_transport_tcp::TcpTransport;
    use std::sync::Mutex as StdMutex;

    // ── 测试用：内存 outbox 存储 ──
    struct MemOutbox {
        items: StdMutex<Vec<OutboxItem>>,
    }
    impl MemOutbox {
        fn new() -> Self {
            Self {
                items: StdMutex::new(Vec::new()),
            }
        }
    }
    #[async_trait]
    impl OutboxStore for MemOutbox {
        async fn enqueue(&self, event: &SyncEvent) -> Result<i64, SyncError> {
            let mut g = self.items.lock().unwrap();
            let id = (g.len() as i64) + 1;
            g.push(OutboxItem {
                id,
                event: event.clone(),
                attempts: 0,
                last_error: None,
            });
            Ok(id)
        }
        async fn mark_sent(&self, id: i64) -> Result<(), SyncError> {
            self.items.lock().unwrap().retain(|i| i.id != id);
            Ok(())
        }
        async fn mark_failed(&self, id: i64, reason: &str) -> Result<(), SyncError> {
            if let Some(i) = self.items.lock().unwrap().iter_mut().find(|i| i.id == id) {
                i.attempts += 1;
                i.last_error = Some(reason.to_string());
            }
            Ok(())
        }
        async fn pending(&self, _limit: usize) -> Result<Vec<OutboxItem>, SyncError> {
            Ok(self.items.lock().unwrap().clone())
        }
        async fn pending_count(&self) -> Result<usize, SyncError> {
            Ok(self.items.lock().unwrap().len())
        }
    }

    // ── 测试用：无操作落库 ──
    struct DevNullLocal;
    #[async_trait]
    impl LocalSink for DevNullLocal {
        async fn apply(&self, _event: &SyncEvent) -> Result<(), SyncError> {
            Ok(())
        }
    }

    // ── 测试用：记录状态序列的回调 ──
    #[derive(Default)]
    struct RecordingCallback {
        statuses: StdMutex<Vec<SyncStatus>>,
    }
    impl SyncStatusCallback for RecordingCallback {
        fn on_status(&self, status: SyncStatus) {
            self.statuses.lock().unwrap().push(status);
        }
    }

    #[test]
    fn status_mapping_covers_all_conn_states() {
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Disconnected),
            SyncStatus::Idle
        );
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Connecting),
            SyncStatus::Connecting
        );
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Handshake),
            SyncStatus::Connecting
        );
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Connected),
            SyncStatus::Connected
        );
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Syncing),
            SyncStatus::Syncing
        );
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Reconnecting),
            SyncStatus::Reconnecting
        );
        assert_eq!(
            SyncStatus::from_conn_state(&ConnState::Fatal("boom".into())),
            SyncStatus::Error("boom".into())
        );
    }

    #[test]
    fn status_as_str_is_stable() {
        assert_eq!(SyncStatus::Idle.as_str(), "Idle");
        assert_eq!(SyncStatus::Connecting.as_str(), "Connecting");
        assert_eq!(SyncStatus::Connected.as_str(), "Connected");
        assert_eq!(SyncStatus::Syncing.as_str(), "Syncing");
        assert_eq!(SyncStatus::Reconnecting.as_str(), "Reconnecting");
        assert_eq!(SyncStatus::Error("x".into()).as_str(), "Error");
    }

    #[test]
    fn manager_start_then_stop_reports_idle() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let handle = rt.handle().clone();
        let cb = Arc::new(RecordingCallback::default());
        let mgr = SyncManager::<TcpTransport>::new(
            Keypair::generate_ed25519(),
            MemOutbox::new(),
            Arc::new(DevNullLocal),
            cb.clone(),
            handle,
        );
        // 连一个不可能成功的地址：会尝试建连（Connecting）后失败进入退避
        mgr.start("127.0.0.1:1");
        std::thread::sleep(std::time::Duration::from_millis(150));
        mgr.stop();
        let statuses = cb.statuses.lock().unwrap().clone();
        assert!(
            statuses.contains(&SyncStatus::Idle),
            "stop 必须报告 Idle，实际收到 {:?}",
            statuses
        );
        assert!(!mgr.is_running(), "stop 后不应再有后台任务");
    }

    #[tokio::test]
    async fn client_run_exits_immediately_when_stop_token_set() {
        let token = Arc::new(AtomicBool::new(true));
        let mut client: SyncClient<TcpTransport> = SyncClient::new(
            "127.0.0.1:1".to_string(),
            ClientAuthenticator::from_keypair(Keypair::generate_ed25519()),
            Arc::new(Outbox::new(MemOutbox::new())),
            Arc::new(DevNullLocal),
        )
        .with_stop_token(token);
        // 令牌已置位 → 循环顶端直接 Idle 退出，不会发起任何连接
        let res = client.run().await;
        assert!(res.is_ok(), "已置位 stop_token 时 run() 必须干净退出");
    }
}
