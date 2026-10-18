//! # 电脑端 `SyncServer`（规格 §5）
//!
//! 拓扑固定：**电脑端 = TCP Server**（IP 稳定、不进休眠）；手机端 = Client。
//! **不得反过来**（规格 §0）——手机 IP 常变、会休眠、会被杀后台。
//!
//! ## 每条连接的寿命
//!
//! ```text
//! accept
//!   ├─ 连接数超上限？── 是 → 直接拒（规格 §5：防恶意占用）
//!   ├─ 握手 + 认证（10s 超时）── 失败 → 回 AuthFail，**不给任何业务数据**
//!   │                              （规格 §6：未配对设备只握手）
//!   └─ 进入循环：SyncReq → SyncResp / EventPush / Ack / Ping-Pong
//!        └─ 断开 → 从 connections 移除
//! ```
//!
//! ## 不广播风暴
//!
//! 增量推送按 `teacher_id` 隔离：`connections` 是 `teacher_id → channel`，
//! 老师 A 的事件**绝不**推给老师 B（规格 §5）。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio_util::codec::{FramedRead, FramedWrite};

use async_trait::async_trait;
use futures::{SinkExt, StreamExt};

use crate::auth::{AuthError, PairingStore, ServerAuthenticator};
use crate::outbox::SyncError;
use crate::protocol::{FrameCodec, Msg, SyncEvent, PROTOCOL_VERSION};

/// 默认连接数上限（规格 §5：「如 8」）。
pub const DEFAULT_MAX_CONNECTIONS: usize = 8;

/// 握手超时（规格 §5：10s，防半开连接占资源）。
pub const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);

/// 单次 `SyncReq` 最多返回多少条事件（防一次把对端压垮）。
pub const DEFAULT_PAGE_SIZE: usize = 200;

/// 事件源端口：服务端按 `seq` 查增量、接收客户端上行事件。
///
/// 实现方接桌面端存储（sqlx）。**不引 rusqlite/sqlx 到本 crate**——
/// 与 outbox 同理，避免 `libsqlite3-sys` 符号冲突。
#[async_trait]
pub trait EventSource: Send + Sync {
    /// 取 `seq > since_seq` 的增量，按 seq 升序，最多 `limit` 条。
    async fn events_since(
        &self,
        teacher_id: i32,
        since_seq: u64,
        limit: usize,
    ) -> Result<Vec<SyncEvent>, SyncError>;

    /// 该老师当前最新 seq（`SyncResp.last_seq`）。
    async fn last_seq(&self, teacher_id: i32) -> Result<u64, SyncError>;

    /// 接收客户端上行事件（outbox 重放来的）。
    ///
    /// 实现方负责按 `event_id` 幂等去重（客户端上行没有服务端 seq，
    /// 见 `outbox` 模块文档），并分配真实 seq。
    async fn ingest(&self, event: SyncEvent) -> Result<(), SyncError>;
}

/// 同步服务器。
pub struct SyncServer<A: PairingStore + 'static> {
    listener: TcpListener,
    auth: Arc<ServerAuthenticator<A>>,
    source: Arc<dyn EventSource>,
    /// 连接数上限。
    max_conns: usize,
    /// 在线连接：`teacher_id → 推送通道`。断开时移除。
    conns: Arc<Mutex<HashMap<i32, tokio::sync::mpsc::UnboundedSender<SyncEvent>>>>,
}

impl<A: PairingStore + 'static> SyncServer<A> {
    pub fn new(
        listener: TcpListener,
        auth: ServerAuthenticator<A>,
        source: Arc<dyn EventSource>,
    ) -> Self {
        Self {
            listener,
            auth: Arc::new(auth),
            source,
            max_conns: DEFAULT_MAX_CONNECTIONS,
            conns: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 自定义连接数上限（测试里可调小）。
    pub fn with_max_connections(mut self, n: usize) -> Self {
        self.max_conns = n.max(1);
        self
    }

    /// 当前在线连接数（测试/状态栏用）。
    pub async fn online_count(&self) -> usize {
        self.conns.lock().await.len()
    }

    /// 主动推送一条事件给在线的某老师（规格 §3 的 `EventPush`）。
    ///
    /// 不在线就静默丢弃——客户端下次 `SyncReq` 会补到（同步语义，非订阅语义）。
    pub async fn push_to(&self, teacher_id: i32, event: SyncEvent) {
        let conns = self.conns.lock().await;
        if let Some(tx) = conns.get(&teacher_id) {
            let _ = tx.send(event);
        }
    }

    /// accept 循环（规格 §5 的 `run`）。
    pub async fn run(self) -> Result<(), SyncError> {
        loop {
            let (stream, addr) = self
                .listener
                .accept()
                .await
                .map_err(|e| SyncError::Send(format!("accept: {e}")))?;

            // 连接数上限：超出直接拒（防资源耗尽 / 恶意占用）
            if self.online_count().await >= self.max_conns {
                tracing::warn!("[sync-server] {addr} 连接数已达上限 {max}，拒绝", max = self.max_conns);
                drop(stream);
                continue;
            }

            let auth = self.auth.clone();
            let source = self.source.clone();
            let conns = self.conns.clone();
            tokio::spawn(async move {
                if let Err(e) = handle_conn(stream, auth, source, conns).await {
                    tracing::debug!("[sync-server] {addr} 连接结束：{e}");
                }
            });
        }
    }
}

/// 处理一条连接：握手认证 → 业务循环。
async fn handle_conn<A: PairingStore + 'static>(
    stream: TcpStream,
    auth: Arc<ServerAuthenticator<A>>,
    source: Arc<dyn EventSource>,
    conns: Arc<Mutex<HashMap<i32, tokio::sync::mpsc::UnboundedSender<SyncEvent>>>>,
) -> Result<(), SyncError> {
    // 拆成读/写两半：读循环与「主动推送」各占一半，互不阻塞
    let (reader, writer) = stream.into_split();
    let mut framed_r = FramedRead::new(reader, FrameCodec);
    let mut framed_w = FramedWrite::new(writer, FrameCodec);

    // ── 1) 握手 + 认证（10s 超时，防半开连接占资源） ──
    let teacher_id = match tokio::time::timeout(HANDSHAKE_DEADLINE, do_handshake(
        &auth,
        &mut framed_r,
        &mut framed_w,
    ))
    .await
    {
        Ok(Ok(tid)) => tid,
        Ok(Err(e)) => {
            // 认证失败：回 AuthFail，**不给任何业务数据**（规格 §6）
            let _ = framed_w.send(Msg::AuthFail { reason: e.to_string() }).await;
            return Err(SyncError::Send(format!("auth: {e}")));
        }
        Err(_) => {
            let _ = framed_w
                .send(Msg::AuthFail {
                    reason: "handshake timeout".into(),
                })
                .await;
            return Err(SyncError::Send("handshake timeout".into()));
        }
    };

    // ── 2) 注册推送通道（按 teacher_id 隔离） ──
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<SyncEvent>();
    conns.lock().await.insert(teacher_id, tx);
    tracing::info!("[sync-server] teacher={teacher_id} 已连接（在线 {n}）", n = conns.lock().await.len());

    // ── 3) 业务循环：同时等「对端来消息」与「本端要推送」 ──
    let result = loop {
        tokio::select! {
            // 对端来消息
            frame = framed_r.next() => {
                match frame {
                    Some(Ok(msg)) => {
                        if let Err(e) = serve_msg(&source, teacher_id, &msg, &mut framed_w).await {
                            break Err(e);
                        }
                    }
                    Some(Err(e)) => break Err(SyncError::Send(format!("decode: {e}"))),
                    None => break Ok(()), // 对端正常关闭
                }
            }
            // 本端要主动推送
            Some(ev) = rx.recv() => {
                if let Err(e) = framed_w.send(Msg::EventPush { event: Box::new(ev) }).await {
                    break Err(SyncError::Send(format!("push: {e}")));
                }
            }
        }
    };

    // ── 4) 清理（规格 §5：断开时从 connections 移除） ──
    conns.lock().await.remove(&teacher_id);
    tracing::info!("[sync-server] teacher={teacher_id} 断开（在线 {n}）", n = conns.lock().await.len());
    result
}

/// 服务端握手：`Hello` → `Challenge` → `Auth` → `AuthOk`/`AuthFail`。
///
/// 返回**服务端从配对表查出的** `teacher_id`（规格 §6：绝不采信客户端传入值）。
async fn do_handshake<A: PairingStore + 'static>(
    auth: &ServerAuthenticator<A>,
    r: &mut FramedRead<tokio::net::tcp::OwnedReadHalf, FrameCodec>,
    w: &mut FramedWrite<tokio::net::tcp::OwnedWriteHalf, FrameCodec>,
) -> Result<i32, AuthError> {
    // 1) Hello：版本 + 公钥
    let hello = r
        .next()
        .await
        .ok_or(AuthError::Timeout)?
        .map_err(|_| AuthError::Timeout)?;
    let (version, pubkey) = match hello {
        Msg::Hello { version, pubkey } => (version, pubkey),
        _ => return Err(AuthError::VersionMismatch { client: 0, server: PROTOCOL_VERSION }),
    };
    auth.check_version(version)?;

    // 2) 下发一次性 nonce
    let nonce = auth.new_nonce();
    w.send(Msg::Challenge { nonce: nonce.clone() })
        .await
        .map_err(|e| AuthError::Store(format!("send challenge: {e}")))?;

    // 3) 收签名并验
    let auth_msg = r
        .next()
        .await
        .ok_or(AuthError::Timeout)?
        .map_err(|_| AuthError::Timeout)?;
    let sig = match auth_msg {
        Msg::Auth { sig } => sig,
        _ => return Err(AuthError::BadSignature),
    };

    // 4) 验配对 + nonce 重放 + 签名；teacher_id 由配对表查出
    let teacher_id = auth.verify(&pubkey, &nonce, &sig).await?;
    w.send(Msg::AuthOk { teacher_id })
        .await
        .map_err(|e| AuthError::Store(format!("send authok: {e}")))?;
    Ok(teacher_id)
}

/// 处理一条业务消息。
async fn serve_msg(
    source: &Arc<dyn EventSource>,
    teacher_id: i32,
    msg: &Msg,
    w: &mut FramedWrite<tokio::net::tcp::OwnedWriteHalf, FrameCodec>,
) -> Result<(), SyncError> {
    match msg {
        // ⚠️ `teacher_id` 字段被**忽略**：服务端只用已认证会话的 teacher_id
        // （规格 §6 + 提示词 §6）。客户端传什么都不影响隔离。
        Msg::SyncReq { since_seq, .. } => {
            let events = source
                .events_since(teacher_id, *since_seq, DEFAULT_PAGE_SIZE)
                .await?;
            let last_seq = source.last_seq(teacher_id).await?;
            w.send(Msg::SyncResp {
                events: Box::new(events),
                last_seq,
            })
            .await
            .map_err(|e| SyncError::Send(format!("send syncresp: {e}")))?;
        }

        // 客户端上行事件（outbox 重放）→ 交给存储层按 event_id 幂等去重
        Msg::EventPush { event } => {
            source.ingest((**event).clone()).await?;
        }

        // 客户端确认消费到某 seq → 服务端可据此裁剪历史（当前仅记录）
        Msg::Ack { seq } => {
            tracing::debug!("[sync-server] teacher={teacher_id} ack seq={seq}");
        }

        Msg::Ping { ts } => {
            w.send(Msg::Pong { ts: *ts, echoed: crate::auth::now_millis() })
                .await
                .map_err(|e| SyncError::Send(format!("send pong: {e}")))?;
        }
        Msg::Pong { .. } => { /* 服务端发的心跳应答，忽略 */ }

        // 握手消息在业务循环里重见 → 异常，忽略（不崩）
        Msg::Hello { .. } | Msg::Challenge { .. } | Msg::Auth { .. } => {
            tracing::warn!("[sync-server] teacher={teacher_id} 业务阶段收到握手消息，忽略");
        }
        Msg::AuthOk { .. } | Msg::AuthFail { .. } | Msg::SyncResp { .. } => {
            tracing::warn!("[sync-server] teacher={teacher_id} 收到服务端专属消息，忽略");
        }
    }
    Ok(())
}

/// 绑定到本地端口（`127.0.0.1:0` = 随机端口，测试用）。
pub async fn bind_local() -> Result<TcpListener, SyncError> {
    TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| SyncError::Send(format!("bind: {e}")))
}
