//! # 桌面端 [`EventSource`] 实现（手机↔桌面 TCP 同步的服务端数据出口）
//!
//! 把 `homework_sync::server::EventSource` 端口接到本机 hw.db：
//!
//! - [`events_since`] / [`last_seq`]：分页 `sync_event_log`（桌面每条本地发布事件都经
//!   `P2pSync::publish_dual_channel` 落库，seq 单调自增），反序列化出 `SignedEvent`
//!   包成 `SyncEvent` 推给手机增量拉取；
//! - [`ingest`]：手机上行事件（outbox 重放来的）复用 [`P2pSync::apply_incoming`]
//!   投影进 `p2p_remote_events`（与桌面↔桌面收端同一条路径，幂等闸门/验签都在里面）。

use std::sync::Arc;

use async_trait::async_trait;
use hub_p2p::SignedEvent;
use sqlx::{Row, SqlitePool};

use crate::p2p::sync::P2pSync;

use homework_sync::outbox::SyncError;
use homework_sync::protocol::SyncEvent;
use homework_sync::server::EventSource;

/// 桌面端事件源：serve 本机 `teacher_id` 的 seq 日志，并复用本机投影逻辑接收手机上行。
///
/// 单教师桌面 + 手机 1:1 配对下，`events_since` 忽略入参 `teacher_id`（始终服务本机
/// 教师），等价于"整张表即本机事件"——避免把 `teacher_id` 透传进 P2pSync 构造链。
///
/// `p2p` 仅在 `ingest`（手机上行事件投影）时需要；纯读取路径可传 `None`。
pub struct DesktopEventSource {
    pool: SqlitePool,
    teacher_id: i32,
    p2p: Option<Arc<P2pSync>>,
}

impl DesktopEventSource {
    pub fn new(pool: SqlitePool, teacher_id: i32, p2p: Option<Arc<P2pSync>>) -> Arc<Self> {
        Arc::new(Self {
            pool,
            teacher_id,
            p2p,
        })
    }
}

#[async_trait]
impl EventSource for DesktopEventSource {
    async fn events_since(
        &self,
        _teacher_id: i32,
        since_seq: u64,
        limit: usize,
    ) -> Result<Vec<SyncEvent>, SyncError> {
        let rows = sqlx::query(
            "SELECT seq, payload_json \
             FROM sync_event_log \
             WHERE teacher_id = ? AND seq > ? \
             ORDER BY seq ASC LIMIT ?",
        )
        .bind(self.teacher_id)
        .bind(since_seq as i64)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| SyncError::Store(format!("读 seq 日志失败：{e}")))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let seq: i64 = row
                .try_get("seq")
                .map_err(|e| SyncError::Store(format!("读 seq 日志列失败：{e}")))?;
            let json: String = row
                .try_get("payload_json")
                .map_err(|e| SyncError::Store(format!("读 seq 日志列失败：{e}")))?;
            let event: SignedEvent = serde_json::from_str(&json)
                .map_err(|e| SyncError::Store(format!("解析 SignedEvent 失败：{e}")))?;
            out.push(SyncEvent {
                seq: seq as u64,
                teacher_id: self.teacher_id,
                event,
            });
        }
        Ok(out)
    }

    async fn last_seq(&self, _teacher_id: i32) -> Result<u64, SyncError> {
        let m: Option<i64> = sqlx::query_scalar(
            "SELECT MAX(seq) FROM sync_event_log WHERE teacher_id = ?",
        )
        .bind(self.teacher_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| SyncError::Store(format!("读 last_seq 失败：{e}")))?
        .flatten();
        Ok(m.unwrap_or(0) as u64)
    }

    async fn ingest(&self, event: SyncEvent) -> Result<(), SyncError> {
        // 复用本机投影逻辑：验签 → 幂等闸门 → 写入 p2p_remote_events（apply_incoming 已含）。
        let p2p = self
            .p2p
            .as_ref()
            .ok_or_else(|| SyncError::Store("桌面事件源未绑定 P2pSync，无法 ingest".into()))?;
        p2p.apply_incoming(&event.event)
            .await
            .map(|_| ())
            .map_err(|e| SyncError::Store(format!("ingest 失败：{e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::SqlitePool;
    use std::str::FromStr;

    /// 起一个内存 sqlite 池并跑全部迁移（含本次新增的 sync_event_log）。
    async fn test_pool() -> SqlitePool {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(opts).await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    fn signed_event(seq_label: &str) -> SignedEvent {
        use hub_p2p::EventPayload;
        use libp2p_identity::Keypair;
        let kp = Keypair::generate_ed25519();
        SignedEvent::new(
            EventPayload::Grade {
                student_id: format!("hw-cls-1-{seq_label}"),
                assignment_id: "2026-10-01|a".to_string(),
                score: 88.0,
                max_score: 100.0,
                subject: "数学".to_string(),
                work_type: "quiz".to_string(),
            },
            &kp,
        )
        .expect("签名应成功")
    }

    #[tokio::test]
    async fn events_since_pages_by_seq_and_filters_teacher() {
        let pool = test_pool().await;
        // 直接灌 3 条不同 teacher 的 seq 日志（绕过发布路径，确定性）。
        for (t, n) in [(1, "001"), (1, "002"), (2, "003")] {
            let ev = signed_event(n);
            sqlx::query(
                "INSERT INTO sync_event_log (teacher_id, event_id, payload_json, author, ts) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(t)
            .bind(ev.event_id.to_string())
            .bind(serde_json::to_string(&ev).unwrap())
            .bind(&ev.author)
            .bind(ev.timestamp.to_rfc3339())
            .execute(&pool)
            .await
            .unwrap();
        }

        // 没有 P2pSync 也能构造 EventSource：本测试只验读取路径（ingest 在集成测试覆盖）。
        let src = DesktopEventSource {
            pool: pool.clone(),
            teacher_id: 1,
            p2p: None,
        };

        // seq 是全局 AUTOINCREMENT：三行依次为 1/2/3（teacher=1 拿 1/2，teacher=2 拿 3）。
        // last_seq **忽略入参**（桌面单教师设计，永远服务本机 teacher_id=1），
        // 故无论传 1 还是 999，返回的都是本机末 seq = 2（teacher=2 的 seq=3 不算进本机）。
        assert_eq!(src.last_seq(1).await.unwrap(), 2);
        assert_eq!(
            src.last_seq(999).await.unwrap(),
            2,
            "last_seq 忽略入参，恒为本机末 seq"
        );

        // 增量：since_seq=0 拉本机（teacher=1）全量（2 条），按 seq 升序。
        let all = src.events_since(1, 0, 100).await.unwrap();
        assert_eq!(all.len(), 2, "必须按本机 teacher 过滤，teacher=2 的 seq=3 不进增量");
        assert_eq!(all[0].seq, 1);
        assert_eq!(all[1].seq, 2);

        // 增量：since_seq=1 只拉到 seq=2。
        let inc = src.events_since(1, 1, 100).await.unwrap();
        assert_eq!(inc.len(), 1);
        assert_eq!(inc[0].seq, 2);

        // 反序列化出的 payload 与写入一致（Grade 的 category 恒为 "grades"，
        // 见 hub-p2p-types::EventPayload::category）。
        assert_eq!(all[0].event.payload.category(), "grades");
    }
}
