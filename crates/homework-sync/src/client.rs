//! # 手机端 `SyncClient`（规格 §4、§8、§9）
//!
//! 拓扑：手机 = **TCP Client**（IP 常变、会休眠、会被杀后台）。
//! 同步语义而非订阅语义——「前台拉取增量 + outbox 重放」，
//! **不假设 socket 常驻**（规格 §0：Android Doze / 鸿蒙后台管控下 TCP 几分钟即被杀）。
//!
//! ## `run()` 主循环
//!
//! ```text
//! loop {
//!     StartConnect
//!     ├─ 建连失败          → ConnectFailed → 退避 → 重来
//!     ├─ 握手认证失败       → 致命(AuthFailed) 停止 / 可重试则退避
//!     └─ 认证通过           → HandshakeOk → connected_once()
//!          ├─ 1. outbox 重放            （SyncReq 之前，规格 §8）
//!          ├─ 2. SyncReq(since_seq)
//!          └─ 3. select! { 读帧 / 心跳 tick / Ack 超时 }
//!                 SyncResp|EventPush → seq.offer（幂等）→ 本地落库 → Ack
//!                 Pong              → 本次心跳成功
//!                 tick              → 发 Ping（20~30s，比 NAT 超时短）
//!                 Ack 超时          → HeartbeatAckTimeout → 判死
//!     断线 → TransportError → 退避 → 重连
//! }
//! ```
//!
//! ## 断线判定不用 `is_connected()`
//!
//! 规格 §4.2：TCP 上 `is_connected()` 基本是谎言（僵尸连接读写都不报错但数据不通）。
//! 本模块的心跳是「**发 Ping 并等 Pong**」，`HEARTBEAT_ACK_TIMEOUT` 内没等到就判死——
//! 由 `select!` 的超时分支直接触发，不查任何连接状态。

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use homework_ports::Transport;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{FramedRead, FramedWrite};

use crate::auth::ClientAuthenticator;
use crate::outbox::{EventSink, Outbox, SyncError};
use crate::protocol::{FrameCodec, Msg, SyncEvent, PROTOCOL_VERSION};
use crate::seq::{OfferResult, SeqTracker};
use crate::state_machine::{
    backoff, ClientStateMachine, ConnState, Ev, HEARTBEAT_ACK_TIMEOUT, HEARTBEAT_INTERVAL,
};
use crate::ffi::{SyncStatus, SyncStatusCallback};

/// 本地落库出口：把收到的事件写进本地存储（实现方接移动端 driver）。
///
/// ⚠️ 用 `#[async_trait]`（不是 native async fn）因为 `SyncClient` 持有
/// `Arc<dyn LocalSink>`——native async fn in trait 不满足 dyn 兼容。
#[async_trait]
pub trait LocalSink: Send + Sync {
    async fn apply(&self, event: &SyncEvent) -> Result<(), SyncError>;
}

/// 读半 / 写半的类型别名（`tokio::io::split` 的产物，按底层流类型参数化）。
/// ⚠️ 用 `tokio::io::ReadHalf<T>` / `WriteHalf<T>`（free `split` 返回），
/// 不是 `OwnedReadHalf`（那是 `TcpStream::into_split` 的专属产物）。
type ReadHalf<T> = FramedRead<tokio::io::ReadHalf<T>, FrameCodec>;
type WriteHalf<T> = FramedWrite<tokio::io::WriteHalf<T>, FrameCodec>;

/// outbox 存储的 dyn 别名。
type DynOutboxStore = dyn crate::outbox::OutboxStore;

/// 同步客户端。
///
/// ⚠️ `T::Stream` 的 `AsyncRead + AsyncWrite + Send + Unpin` 约束直接写在这里的
/// `where` 子句——`homework_ports::Transport` 不绑这些（否则 tokio 会胖进 FFI 边界 crate）。
pub struct SyncClient<T>
where
    T: Transport,
    T::Stream: AsyncRead + AsyncWrite + Send + Sync + Unpin,
{
    addr: String,
    auth: ClientAuthenticator,
    sm: ClientStateMachine,
    seq: SeqTracker,
    outbox: Arc<Outbox<DynOutboxStore>>,
    local: Arc<dyn LocalSink>,
    /// 随机源（退避 jitter 用）；测试可注入固定值让断言确定。
    rand01: Box<dyn Fn() -> f64 + Send + Sync>,
    /// 状态变化回调（UI 只关心语义状态，不碰 socket，规格 §9）。
    status_cb: Arc<dyn SyncStatusCallback>,
    /// 停止令牌（与 `SyncManager` 共享同一 `Arc`；被置位后 `run()` 循环顶端退出）。
    stop_token: Arc<AtomicBool>,
    /// 上次回调出去的语义状态（只在变化时回调，避免对 UI 重复刷新）。
    last_status: SyncStatus,
    _m: PhantomData<fn() -> T>,
}

impl<T> SyncClient<T>
where
    T: Transport,
    T::Stream: AsyncRead + AsyncWrite + Send + Sync + Unpin,
{
    pub fn new(
        addr: String,
        auth: ClientAuthenticator,
        outbox: Arc<Outbox<DynOutboxStore>>,
        local: Arc<dyn LocalSink>,
    ) -> Self {
        Self {
            addr,
            auth,
            sm: ClientStateMachine::new(),
            seq: SeqTracker::new(),
            outbox,
            local,
            rand01: Box::new(|| rand::random::<f64>() % 1.0),
            status_cb: Arc::new(NoopStatusCallback),
            stop_token: Arc::new(AtomicBool::new(false)),
            last_status: SyncStatus::Idle,
            _m: PhantomData,
        }
    }

    /// 注入确定性随机源（测试用：让退避时长可断言）。
    pub fn with_rand(mut self, f: impl Fn() -> f64 + Send + Sync + 'static) -> Self {
        self.rand01 = Box::new(f);
        self
    }

    /// 注入「本地已连续应用到 `seq` 的基线」（断线重连后只拉增量用）。
    ///
    /// 落库层已有历史时调用，否则首次 `SyncReq.since_seq = 0` 会把整份历史重拉一遍。
    /// 见 [`SeqTracker::seed`]。
    pub fn with_since_seq(mut self, seq: u64) -> Self {
        self.seq.seed(seq);
        self
    }

    /// 注入状态回调（UI 订阅连接状态用，规格 §9：UI 只关心
    /// Idle/Connecting/Connected/Syncing/Reconnecting/Error）。
    pub fn with_status_callback(mut self, cb: Arc<dyn SyncStatusCallback>) -> Self {
        self.status_cb = cb;
        self
    }

    /// 注入停止令牌（与 `SyncManager` 共享同一 `Arc`；由它控制 `request_stop()` / 后台任务退出）。
    pub fn with_stop_token(mut self, token: Arc<AtomicBool>) -> Self {
        self.stop_token = token;
        self
    }

    /// 请求停止（设置令牌；`run()` 在循环顶端检测到后干净退出，不重试）。
    ///
    /// 与 [`SyncClient::stop`]（状态机 `Ev::Stop`）不同：这是 FFI 友好的共享令牌方式，
    /// 不要求持有 `&mut self`，且对「退避中 / 建连中」同样即时生效（下一轮循环顶端即退出）。
    pub fn request_stop(&self) {
        self.stop_token.store(true, Ordering::SeqCst);
    }

    pub fn state(&self) -> &ConnState {
        self.sm.state()
    }

    /// 当前已连续应用到的 seq（下次 `SyncReq.since_seq`）。
    pub fn since_seq(&self) -> u64 {
        self.seq.applied_seq()
    }

    /// 已应用事件条数。
    pub fn applied_count(&self) -> u64 {
        self.seq.applied_count()
    }

    /// 待同步条数（UI「有 N 条待同步」）。
    pub async fn pending_count(&self) -> usize {
        self.outbox.pending_count().await.unwrap_or(0)
    }

    /// 主动停止（App 进后台 / 用户点断开）。
    ///
    /// 同时置位停止令牌——无论当前处于「建连中 / 同步中 / 退避中」哪一阶段，
    /// `run()` 下一轮循环顶端都会读到令牌并退出，避免「退避中调 stop 反而重连」的死循环。
    pub fn stop(&mut self) {
        self.stop_token.store(true, Ordering::SeqCst);
        self.sm.on_event(Ev::Stop);
    }

    fn jitter(&self) -> f64 {
        (self.rand01)().clamp(0.0, 1.0)
    }

    /// 仅当语义状态变化时回调（避免对 UI 重复刷同一状态导致闪烁）。
    fn emit(&mut self, status: SyncStatus) {
        if status != self.last_status {
            self.last_status = status.clone();
            self.status_cb.on_status(status);
        }
    }

    /// 把当前内部连接状态映射成语义状态并回调（仅变化才回调）。
    fn emit_state(&mut self) {
        let s = SyncStatus::from_conn_state(self.sm.state());
        self.emit(s);
    }

    /// 主循环。`Ok(())` = 被 `stop()` 主动结束；`Err` = 致命错误（应提示用户）。
    pub async fn run(&mut self) -> Result<(), SyncError> {
        loop {
            // 停止令牌优先：被 `request_stop()` / `SyncManager::stop()` 置位后，
            // 立刻归位 Idle 并干净退出（不重试、不报错）。这保证「退避中 / 建连中」
            // 调停止也能即时生效，而不是下一轮又去重连。
            if self.stop_token.load(Ordering::SeqCst) {
                self.emit(SyncStatus::Idle);
                return Ok(());
            }

            // ⚠️ 这里**不能**对初始 `Disconnected` 提前 `return`：
            // `ClientStateMachine::new()` 的初始态就是 `Disconnected`，
            // 一进来就返回会导致客户端永远不发起连接。
            // 只有「`stop()` 之后」回到 `Disconnected` 才应当结束（见循环底部）。
            if let ConnState::Fatal(reason) = self.sm.state() {
                // 先克隆出拥有的 reason（避免持有 self.sm 的不可变借用与 emit 的 &mut self 冲突）
                let reason = reason.clone();
                self.emit(SyncStatus::Error(reason.clone()));
                return Err(SyncError::Send(format!("致命错误，不重试：{reason}")));
            }

            self.sm.on_event(Ev::StartConnect);
            self.emit_state(); // Disconnected → Connecting
            self.connected_once().await;

            // 走到这里说明连接断了（或被拒 / 被主动停止）
            match self.sm.state() {
                ConnState::Fatal(reason) => {
                    let reason = reason.clone();
                    self.emit(SyncStatus::Error(reason.clone()));
                    return Err(SyncError::Send(format!("致命错误，不重试：{reason}")));
                }
                // `stop()` 主动结束 → 终态 Disconnected，`Ok(())` 退出。
                // （区别于循环顶端的初始 Disconnected：那里会发起 StartConnect。）
                ConnState::Disconnected => {
                    self.emit(SyncStatus::Idle);
                    return Ok(());
                }
                _ => {
                    self.sm.on_event(Ev::TransportError);
                    self.emit_state(); // → Reconnecting
                    self.sleep_backoff().await;
                }
            }
        }
    }

    async fn sleep_backoff(&self) {
        let attempt = self.sm.attempt().saturating_sub(1);
        let d = backoff(attempt, self.jitter());
        tracing::debug!("[sync-client] 退避 {d:?} 后重连（attempt={attempt}）");
        tokio::time::sleep(d).await;
    }

    /// 一次完整的「已连接」生命周期：握手 → outbox 重放 → SyncReq → select 循环。
    async fn connected_once(&mut self) {
        let stream = match T::connect(&self.addr).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("[sync-client] 连接 {} 失败：{e}", self.addr);
                self.sm.on_event(Ev::ConnectFailed);
                return;
            }
        };
        let (reader, writer) = tokio::io::split(stream);
        let mut r = FramedRead::new(reader, FrameCodec);
        let mut w = FramedWrite::new(writer, FrameCodec);

        // ⚠️ TCP 建连成功后必须把状态机推进到 `Handshake`：
        // 状态机里 `AuthFailed → Fatal` / `HandshakeOk → Connected` 都只在
        // `Handshake` 态成立，`Connecting` 态下这些事件都是 no-op——
        // 漏掉这步会导致「未配对致命错误」不生效、客户端无限重连。
        self.sm.on_event(Ev::ConnectOk);

        // ── 握手 + 认证 ──
        if let Err(e) = self.handshake(&mut r, &mut w).await {
            tracing::warn!("[sync-client] 握手失败：{e}");
            if is_fatal_auth(&e) {
                self.sm.on_event(Ev::AuthFailed(e.to_string()));
            } else {
                self.sm.on_event(Ev::ConnectFailed);
            }
            return;
        }
        self.sm.on_event(Ev::HandshakeOk);
        self.emit_state(); // Handshake → Connected

        // ── 1) outbox 重放（必须在 SyncReq 之前，规格 §8） ──
        {
            let mut sink = FramedSink { w: &mut w };
            match self.outbox.replay(&mut sink, 64).await {
                Ok(rep) if rep.sent > 0 => tracing::info!(
                    "[sync-client] outbox 重放：发 {s} / 失败 {f} / 剩 {r}",
                    s = rep.sent, f = rep.failed, r = rep.remaining),
                Ok(_) => {}
                Err(e) => tracing::warn!("[sync-client] outbox 重放出错：{e}"),
            }
        }

        // ── 2) SyncReq ──
        self.sm.on_event(Ev::SyncStarted);
        self.emit_state(); // Connected → Syncing
        if let Err(e) = w
            .send(Msg::SyncReq {
                since_seq: self.seq.applied_seq(),
                // ⚠️ 占位：服务端**忽略**此字段，只用已认证会话的 teacher_id（规格 §6）
                teacher_id: 0,
            })
            .await
        {
            tracing::warn!("[sync-client] 发 SyncReq 失败：{e}");
            return;
        }

        // ── 3) select!{读帧 / 心跳 / Ack 超时} ──
        let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
        heartbeat.tick().await; // 跳过首个立即触发
        let mut ack_deadline: Option<tokio::time::Instant> = None;

        loop {
            tokio::select! {
                frame = r.next() => {
                    match frame {
                        Some(Ok(msg)) => {
                            if let Err(e) = self.on_msg(&msg, &mut w).await {
                                tracing::debug!("[sync-client] 处理消息失败：{e}");
                                return;
                            }
                        }
                        Some(Err(e)) => { tracing::debug!("[sync-client] 解码失败：{e}"); return; }
                        None => { tracing::debug!("[sync-client] 对端关闭"); return; }
                    }
                }
                _ = heartbeat.tick() => {
                    // 发 Ping 并记下「等 Pong」的截止时刻
                    if let Err(e) = w.send(Msg::Ping { ts: crate::auth::now_millis() }).await {
                        tracing::debug!("[sync-client] 发 Ping 失败：{e}");
                        return;
                    }
                    ack_deadline = Some(tokio::time::Instant::now() + HEARTBEAT_ACK_TIMEOUT);
                }
                // 心跳 Ack 超时 → 判死（规格 §4.2 的正解）
                _ = wait_ack_deadline(ack_deadline) => {
                    tracing::warn!("[sync-client] 心跳 Ack 超时，判定断线");
                    self.sm.on_event(Ev::HeartbeatAckTimeout);
                    return;
                }
            }
        }
    }

    /// 在已有连接上完成握手，返回服务端查出的 `teacher_id`。
    async fn handshake(
        &self,
        r: &mut ReadHalf<T::Stream>,
        w: &mut WriteHalf<T::Stream>,
    ) -> Result<i32, SyncError> {
        w.send(Msg::Hello {
            version: self.auth.version(),
            pubkey: self.auth.pubkey_bytes(),
        })
        .await
        .map_err(|e| SyncError::Send(format!("send hello: {e}")))?;

        let nonce = match recv(r).await? {
            Msg::Challenge { nonce } => nonce,
            other => return Err(SyncError::Send(format!("期望 Challenge，得到 {other:?}"))),
        };

        let (sig, _pubkey) = self
            .auth
            .sign_nonce(&nonce)
            .await
            .map_err(|e| SyncError::Send(format!("sign nonce: {e}")))?;
        w.send(Msg::Auth { sig })
            .await
            .map_err(|e| SyncError::Send(format!("send auth: {e}")))?;

        match recv(r).await? {
            Msg::AuthOk { teacher_id } => Ok(teacher_id),
            Msg::AuthFail { reason } => Err(SyncError::Send(format!("认证被拒：{reason}"))),
            other => Err(SyncError::Send(format!("期望 AuthOk，得到 {other:?}"))),
        }
    }

    /// 处理一条收到的消息。
    async fn on_msg(
        &mut self,
        msg: &Msg,
        w: &mut WriteHalf<T::Stream>,
    ) -> Result<(), SyncError> {
        match msg {
            Msg::SyncResp { events, last_seq } => {
                for e in events.iter() {
                    // seq 幂等：重复静默丢弃；乱序进缓冲等齐
                    if self.seq.offer(e.clone()) == OfferResult::Duplicate {
                        continue;
                    }
                    self.local.apply(e).await?;
                }
                // Ack 到 last_seq（服务端可据此裁剪历史）
                w.send(Msg::Ack { seq: *last_seq })
                    .await
                    .map_err(|e| SyncError::Send(format!("send ack: {e}")))?;
                self.sm.on_event(Ev::SyncDone);
                self.emit_state(); // Syncing → Connected
            }
            Msg::EventPush { event } => {
                if self.seq.offer((**event).clone()) == OfferResult::Duplicate {
                    return Ok(());
                }
                self.local.apply(event).await?;
            }
            Msg::Pong { .. } => { /* 心跳成功；ack_deadline 由 select 分支自然失效 */ }
            Msg::Ping { ts } => {
                w.send(Msg::Pong {
                    ts: *ts,
                    echoed: crate::auth::now_millis(),
                })
                .await
                .map_err(|e| SyncError::Send(format!("send pong: {e}")))?;
            }
            other => tracing::debug!("[sync-client] 忽略消息 {other:?}"),
        }
        Ok(())
    }
}

/// 收一帧。
async fn recv<R: AsyncRead + Unpin>(r: &mut FramedRead<R, FrameCodec>) -> Result<Msg, SyncError> {
    match r.next().await {
        Some(Ok(m)) => Ok(m),
        Some(Err(e)) => Err(SyncError::Send(format!("decode: {e}"))),
        None => Err(SyncError::Send("对端关闭".into())),
    }
}

/// 把 `FramedWrite` 包装成 `EventSink`，供 outbox 重放使用。
struct FramedSink<'a, W: AsyncWrite + Unpin> {
    w: &'a mut FramedWrite<W, FrameCodec>,
}

#[async_trait]
impl<'a, W: AsyncWrite + Unpin + Send + Sync> EventSink for FramedSink<'a, W> {
    async fn send(&mut self, event: &SyncEvent) -> Result<(), SyncError> {
        self.w
            .send(Msg::EventPush {
                event: Box::new(event.clone()),
            })
            .await
            .map_err(|e| SyncError::Send(format!("send eventpush: {e}")))
    }
}

/// 等到 Ack 截止时刻；没有 deadline 就永久挂起（`select!` 的该分支不触发）。
async fn wait_ack_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(d).await,
        None => std::future::pending::<()>().await,
    }
}

/// 是否是致命认证错误（不该重试）。
fn is_fatal_auth(e: &SyncError) -> bool {
    let s = e.to_string();
    s.contains("认证被拒") || s.contains("版本") || s.contains("version")
}

/// 客户端声明的协议版本（与服务端比对，不一致即致命）。
pub const CLIENT_PROTOCOL_VERSION: u32 = PROTOCOL_VERSION;

/// 默认状态回调：什么都不做。
///
/// `SyncClient::new` 用它兜底，调用方（移动端 binding）再通过
/// [`SyncClient::with_status_callback`] 换成真正刷新 UI 的回调。
struct NoopStatusCallback;

impl SyncStatusCallback for NoopStatusCallback {
    fn on_status(&self, _status: SyncStatus) {}
}
