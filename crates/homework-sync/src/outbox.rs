//! # Outbox：断网/杀后台不丢数据（规格 §8）
//!
//! 手机标记「已交 / 已订正」时**不假设有网**：先落本地 outbox（pending），
//! 有连接再发；重连后 `SyncReq` 之前先重放 pending 项。
//!
//! ## ⚠️ 两个方向的幂等键**不同**（本模块最重要的设计决定）
//!
//! | 方向 | 幂等键 | 理由 |
//! |---|---|---|
//! | 服务端 → 客户端（`SyncResp`）| `seq` | 服务端单调分配，客户端按 `applied+1` 判 |
//! | 客户端 → 服务端（outbox 重放）| `event_id`（`SignedEvent` 的 Uuid）| 客户端离线时**还没有**服务端分配的 `seq`，用 seq 判重会撞车 |
//!
//! 所以 `OutboxItem.seq` 在事件被服务端接收前保持 `0`（占位），
//! 服务端接收后才回填真实 seq。去重靠 `event_id`。
//!
//! ## 不引 rusqlite
//!
//! 规格 §8 写 `rusqlite::Connection`，但 rusqlite 拉 `libsqlite3-sys`，
//! 与桌面端 sqlx 的 `libsqlite3-sys 0.26` **符号冲突**（同一二进制不能共存
//! `sqlite3` 符号，本项目历史上真实踩过）。所以存储走 [`OutboxStore`] 端口，
//! 实现方用 fjall（移动）或 sqlx（桌面）。

use async_trait::async_trait;

use crate::protocol::SyncEvent;

/// Outbox 里的一条待发事件。
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxItem {
    /// 本地自增 id（重放顺序的依据：**按 id 升序**，规格 §8「不重复不漏」）。
    pub id: i64,
    /// 事件本体。`event.seq == 0` 表示服务端尚未分配真实 seq。
    pub event: SyncEvent,
    /// 已尝试次数（观测用；也可用于「失败太多次告警」）。
    pub attempts: u32,
    /// 最近一次失败原因（诊断用，不参与逻辑）。
    pub last_error: Option<String>,
}

/// 重放结果统计。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayReport {
    /// 本次成功发出的条数。
    pub sent: usize,
    /// 本次失败的条数（**保留在 outbox 里**，下次重试）。
    pub failed: usize,
    /// 重放后仍 pending 的条数。
    pub remaining: usize,
}

/// Outbox 存储端口。
///
/// 实现方负责持久化；本模块只管「写入优先、按序重放、失败保留」的语义。
#[async_trait]
pub trait OutboxStore: Send + Sync {
    /// 入队一条 pending 事件，返回本地 id。
    async fn enqueue(&self, event: &SyncEvent) -> Result<i64, SyncError>;

    /// 标记已成功发送（**删除**该条——规格 §8「成功一批删一批」）。
    async fn mark_sent(&self, id: i64) -> Result<(), SyncError>;

    /// 记录一次失败（ attempts + 1，记下原因），条目**保留**。
    async fn mark_failed(&self, id: i64, reason: &str) -> Result<(), SyncError>;

    /// 取 pending 条目，按 id 升序（保证重放顺序稳定）。
    async fn pending(&self, limit: usize) -> Result<Vec<OutboxItem>, SyncError>;

    /// pending 条数（UI 显示「有 N 条待同步」）。
    async fn pending_count(&self) -> Result<usize, SyncError>;
}

/// 发送出口：重放时把事件推给传输层。
#[async_trait]
pub trait EventSink: Send + Sync {
    /// 发送一条事件。失败即代表「没发出去」，调用方会保留该条目。
    ///
    /// ⚠️ 用 `&mut self`：发送出口通常需要可变状态（如 `FramedWrite`），
    /// 共享引用无法重借出 `&mut`。
    async fn send(&mut self, event: &SyncEvent) -> Result<(), SyncError>;
}

/// Outbox 错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("outbox store error: {0}")]
    Store(String),

    #[error("send failed: {0}")]
    Send(String),
}

/// Outbox：写本地优先 + 按序重放。
///
/// `S: ?Sized` 允许 `Outbox<dyn OutboxStore>`（`Arc<dyn OutboxStore>` 持有）。
pub struct Outbox<S: ?Sized + OutboxStore> {
    store: S,
}

impl<S: ?Sized + OutboxStore> Outbox<S> {
    /// 构造器：按值取 `store`，故要求 `S: Sized`（与 `?Sized` 的 struct 不冲突——
    /// `Outbox<dyn OutboxStore>` 只能经 `Arc` 持有，不走这个构造器，而是直接包装）。
    pub fn new(store: S) -> Self
    where
        S: Sized,
    {
        Self { store }
    }

    /// 入队（**写本地优先**，规格 §8）。
    ///
    /// 调用方（UI/Repository）应在「用户点了标记」时立刻调这个，
    /// **不等网络**。返回本地 id 供后续追踪。
    pub async fn enqueue(&self, event: SyncEvent) -> Result<i64, SyncError> {
        self.store.enqueue(&event).await
    }

    /// 当前 pending 条数。
    pub async fn pending_count(&self) -> Result<usize, SyncError> {
        self.store.pending_count().await
    }

    /// 当前 pending 条目（UI「有 N 条待同步」列表 + 测试观测用）。
    pub async fn pending_items(&self, limit: usize) -> Result<Vec<OutboxItem>, SyncError> {
        self.store.pending(limit).await
    }

    /// 重放 pending 项（规格 §8：重连后、`SyncReq` 之前调）。
    ///
    /// 语义：
    /// - **按 id 升序**逐条发（顺序稳定，服务端收到的事件序才稳定）
    /// - 成功一条删一条；失败一条保留一条并 `attempts + 1`
    /// - **不因单条失败中断**：尽力多发，失败的留到下次
    /// - 发完返回报告，调用方据此刷新 UI
    pub async fn replay<K: EventSink>(&self, sink: &mut K, limit: usize) -> Result<ReplayReport, SyncError> {
        let items = self.store.pending(limit).await?;
        let mut report = ReplayReport::default();

        for item in items {
            match sink.send(&item.event).await {
                Ok(()) => {
                    self.store.mark_sent(item.id).await?;
                    report.sent += 1;
                }
                Err(e) => {
                    // 保留条目，只记失败；下次重连再试
                    self.store.mark_failed(item.id, &e.to_string()).await?;
                    report.failed += 1;
                }
            }
        }

        report.remaining = self.store.pending_count().await?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SyncEvent;
    use hub_p2p_types::{EventPayload, SignedEvent};

    /// 内存 Outbox 存储（测试用）。
    #[derive(Default)]
    struct MemStore {
        items: tokio::sync::Mutex<Vec<OutboxItem>>,
        next_id: tokio::sync::Mutex<i64>,
    }

    #[async_trait]
    impl OutboxStore for MemStore {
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
            g.sort_by_key(|i| i.id); // 按 id 升序
            Ok(g.iter().take(limit).cloned().collect())
        }
        async fn pending_count(&self) -> Result<usize, SyncError> {
            Ok(self.items.lock().await.len())
        }
    }

    /// 可控 sink：按 event_id 决定成功/失败。
    struct ScriptedSink {
        fail_ids: Vec<String>,
        sent: tokio::sync::Mutex<Vec<String>>,
    }

    #[async_trait]
    impl EventSink for ScriptedSink {
        async fn send(&mut self, event: &SyncEvent) -> Result<(), SyncError> {
            let id = event.event.event_id.to_string();
            if self.fail_ids.contains(&id) {
                return Err(SyncError::Send("scripted failure".into()));
            }
            self.sent.lock().await.push(id);
            Ok(())
        }
    }

    fn ev(label: &str) -> SyncEvent {
        let kp = libp2p_identity::Keypair::generate_ed25519();
        SyncEvent {
            // ⚠️ seq = 0：客户端离线时服务端还没分配
            seq: 0,
            teacher_id: 1,
            event: SignedEvent::new(
                EventPayload::Missing {
                    student_id: label.into(),
                    assignment_id: "1".into(),
                    subject: "数学".into(),
                    work_type: Some("quiz".into()),
                },
                &kp,
            )
            .expect("签名应成功"),
        }
    }

    #[tokio::test]
    async fn enqueue_then_replay_all_success_deletes_all() {
        let store = MemStore::default();
        let ob = Outbox::new(store);
        ob.enqueue(ev("a")).await.unwrap();
        ob.enqueue(ev("b")).await.unwrap();
        ob.enqueue(ev("c")).await.unwrap();
        assert_eq!(ob.pending_count().await.unwrap(), 3);

        let mut sink = ScriptedSink {
            fail_ids: vec![],
            sent: Default::default(),
        };
        let r = ob.replay(&mut sink, 100).await.unwrap();
        assert_eq!(r.sent, 3);
        assert_eq!(r.failed, 0);
        assert_eq!(r.remaining, 0, "成功一批删一批");
        assert_eq!(sink.sent.lock().await.len(), 3);
    }

    #[tokio::test]
    async fn partial_failure_keeps_failed_items_only() {
        let store = MemStore::default();
        let ob = Outbox::new(store);
        let a = ev("a");
        let b = ev("b");
        let c = ev("c");
        ob.enqueue(a.clone()).await.unwrap();
        ob.enqueue(b.clone()).await.unwrap();
        ob.enqueue(c.clone()).await.unwrap();

        // 只让 b 失败
        let mut sink = ScriptedSink {
            fail_ids: vec![b.event.event_id.to_string()],
            sent: Default::default(),
        };
        let r = ob.replay(&mut sink, 100).await.unwrap();
        assert_eq!(r.sent, 2, "a/c 应成功");
        assert_eq!(r.failed, 1, "b 失败");
        assert_eq!(r.remaining, 1, "只留 b");

        // 重试：这次全放行
        let mut sink2 = ScriptedSink {
            fail_ids: vec![],
            sent: Default::default(),
        };
        let r2 = ob.replay(&mut sink2, 100).await.unwrap();
        assert_eq!(r2.sent, 1, "只剩 b 待发");
        assert_eq!(r2.remaining, 0);
    }

    #[tokio::test]
    async fn replay_is_in_id_order() {
        let store = MemStore::default();
        let ob = Outbox::new(store);
        // 记录 enqueue 顺序（= 本地 id 升序）
        let e1 = ev("first");
        let e2 = ev("second");
        let e3 = ev("third");
        let id1 = e1.event.event_id.to_string();
        let id2 = e2.event.event_id.to_string();
        let id3 = e3.event.event_id.to_string();
        // 乱序 enqueue（id 仍按入队顺序自增）
        ob.enqueue(e2).await.unwrap();
        ob.enqueue(e1).await.unwrap();
        ob.enqueue(e3).await.unwrap();

        let mut sink = ScriptedSink {
            fail_ids: vec![],
            sent: Default::default(),
        };
        ob.replay(&mut sink, 100).await.unwrap();
        // sent 必须按本地 id 升序（即 enqueue 顺序），而非字母序
        assert_eq!(*sink.sent.lock().await, vec![id2, id1, id3]);
    }

    #[tokio::test]
    async fn attempts_increments_on_repeated_failure() {
        let store = MemStore::default();
        let ob = Outbox::new(store);
        let e = ev("a");
        ob.enqueue(e.clone()).await.unwrap();

        let mut sink = ScriptedSink {
            fail_ids: vec![e.event.event_id.to_string()],
            sent: Default::default(),
        };
        for _ in 0..3 {
            ob.replay(&mut sink, 100).await.unwrap();
        }
        let pending = ob.pending_items(10).await.unwrap();
        assert_eq!(pending.len(), 1, "失败的条目必须保留");
        assert_eq!(pending[0].attempts, 3, "attempts 应累计");
        assert!(pending[0].last_error.is_some(), "应记下失败原因");
    }

    #[tokio::test]
    async fn limit_caps_single_replay_batch() {
        let store = MemStore::default();
        let ob = Outbox::new(store);
        for i in 0..10 {
            ob.enqueue(ev(&format!("s{i}"))).await.unwrap();
        }
        let mut sink = ScriptedSink {
            fail_ids: vec![],
            sent: Default::default(),
        };
        let r = ob.replay(&mut sink, 3).await.unwrap();
        assert_eq!(r.sent, 3, "limit 应限制单批大小");
        assert_eq!(r.remaining, 7);
    }
}
