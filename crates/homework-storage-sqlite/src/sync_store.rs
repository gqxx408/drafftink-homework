//! # 移动端同步适配器：把 fjall 存储接入 `homework-sync` 的客户端端口
//!
//! 手机端 [`SyncClient`] 需要两个存储端口的具体实现：
//! - [`OutboxStore`]：断网/杀后台不丢数据——本地先落 outbox，有连接再重放（规格 §8）。
//! - [`LocalSink`]：收到服务端增量后本地落库——**双写**（保真 + UI 可读，用户定的口径）。
//!
//! ## 双写口径（`LocalSink::apply`）
//!
//! 收到一条 [`SyncEvent`]：
//! 1. **保真**：整条 `SignedEvent`（含签名、公钥、trace_id）原样写进 `sync_inbox`
//!    keyspace，键 = `event_id`。这是权威真相，任何后续重处理/重放都基于它。
//! 2. **UI 可读**：把成绩/缺交事件展平成 `p2p_remote_events` 行（与桌面端
//!    `hub-core` 的 `insert_remote_event` 同字段、同口径），供预警引擎合并。
//!    班级/学号用跨机器复合键 `hw-{班级键}-{学号}` 反解——逻辑与桌面端
//!    `parse_wire_student_id` 完全一致（最长前缀匹配），保证两端路由不串档。
//!
//! ## 信任边界
//!
//! 写入前不重复验签：会话已通过 Ed25519 签名挑战认证（规格 §6），且 P2P 层负责
//! 验签；这里与桌面端 `hub-core` 的 `apply_remote_event` 同口径，不在此加一层。
//!
//! ⚠️ 班级尚未同步到手机时，事件路由不到本机班级 → 该条**不展平**（保真副本已在
//! `sync_inbox`，等班级就位后可重处理）。其它类别（白板/批注/上线宣告）本机不消费，
//! 只留保真副本。`AckWarning` 额外把本机同 id 的 Open 预警翻成 Acknowledged。

use async_trait::async_trait;
use fjall::KeyspaceCreateOptions;
use homework_sync::client::LocalSink;
use homework_sync::outbox::{OutboxItem, OutboxStore, SyncError};
use homework_sync::protocol::{EventPayload, SignedEvent, SyncEvent};
use homework_ports::snapshot::SnapshotRepository;
use serde::{Deserialize, Serialize};

use crate::{int_err, map_err, CoreError, CoreResult, FjallRepo, CLASSES, SYNC_INBOX, SYNC_OUTBOX};

/// 把本 crate 的 `CoreError` 转成 homework-sync 端口的 [`SyncError::Store`]
///（端口层不认识 `CoreError`，但 `SyncError::Store` 能装任意诊断信息）。
fn sev(e: CoreError) -> SyncError {
    SyncError::Store(e.to_string())
}

/// `fjall::Error` → [`SyncError`]（端口层只认 `SyncError`）。
fn fj(e: fjall::Error) -> SyncError {
    sev(map_err(e))
}

/// `serde_json::Error` → [`SyncError`]。
fn js(e: serde_json::Error) -> SyncError {
    sev(int_err(e))
}

/// outbox 行：自增 id + 完整 `SyncEvent` 的 JSON + 重放计数。
#[derive(Serialize, Deserialize)]
struct SyncOutboxValue {
    id: i64,
    /// 完整 `SyncEvent` 的 JSON（重放时需还原成 `&SyncEvent` 推给传输层）。
    event_json: String,
    attempts: u32,
    last_error: Option<String>,
}

// ───────────────────────────── OutboxStore ─────────────────────────────

#[async_trait]
impl OutboxStore for FjallRepo {
    async fn enqueue(&self, event: &SyncEvent) -> Result<i64, SyncError> {
        let event_json = serde_json::to_string(event).map_err(|e| sev(int_err(e)))?;
        // 自增 id = max(现有) + 1（与 `insert_assignment` 同口径；outbox 量小可接受）。
        // 整段在 serial executor 的锁内，保证「读 max → +1 → 写」原子（不出重号）。
        let db = self.db().map_err(sev)?;
        let ks = db
            .keyspace(SYNC_OUTBOX, KeyspaceCreateOptions::default)
            .map_err(fj)?;
        let mut max_id: i64 = 0;
        for g in ks.range::<&str, _>(..) {
            let kv = g.into_inner().map_err(fj)?;
            if let Ok(id) = std::str::from_utf8(&kv.0)
                .map_err(|e| SyncError::Store(e.to_string()))?
                .parse::<i64>()
            {
                if id > max_id {
                    max_id = id;
                }
            }
        }
        let id = max_id + 1;
        let v = SyncOutboxValue {
            id,
            event_json,
            attempts: 0,
            last_error: None,
        };
        ks.insert(id.to_string(), serde_json::to_string(&v).map_err(js)?)
            .map_err(fj)?;
        Ok(id)
    }

    async fn mark_sent(&self, id: i64) -> Result<(), SyncError> {
        // 成功一批删一批（规格 §8）。
        let db = self.db().map_err(sev)?;
        let ks = db
            .keyspace(SYNC_OUTBOX, KeyspaceCreateOptions::default)
            .map_err(fj)?;
        ks.remove(id.to_string()).map_err(fj)?;
        Ok(())
    }

    async fn mark_failed(&self, id: i64, reason: &str) -> Result<(), SyncError> {
        // 读-改-写：outbox 重放是单线程顺序调用（`SyncClient::replay` 的 for 循环），
        // 无并发竞争，因此不必锁住整段。
        match self.get_json(SYNC_OUTBOX, &id.to_string()).map_err(sev)? {
            Some(json) => {
                let mut v: SyncOutboxValue = serde_json::from_str(&json).map_err(js)?;
                v.attempts += 1;
                v.last_error = Some(reason.to_string());
                self.put_value(SYNC_OUTBOX, &id.to_string(), &v).map_err(sev)?;
            }
            None => {}
        }
        Ok(())
    }

    async fn pending(&self, limit: usize) -> Result<Vec<OutboxItem>, SyncError> {
        let rows = self.scan_json(SYNC_OUTBOX).map_err(sev)?;
        let mut items: Vec<OutboxItem> = Vec::with_capacity(rows.len());
        for (_, v) in rows {
            let ov: SyncOutboxValue = serde_json::from_str(&v).map_err(js)?;
            let event: SyncEvent = serde_json::from_str(&ov.event_json).map_err(js)?;
            items.push(OutboxItem {
                id: ov.id,
                event,
                attempts: ov.attempts,
                last_error: ov.last_error,
            });
        }
        // 按 id 升序（重放顺序稳定，规格 §8：按本地 id 升序逐条发）
        items.sort_by_key(|i| i.id);
        Ok(items.into_iter().take(limit).collect())
    }

    async fn pending_count(&self) -> Result<usize, SyncError> {
        Ok(self.scan_json(SYNC_OUTBOX).map_err(sev)?.len())
    }
}

// ───────────────────────────── LocalSink ─────────────────────────────

#[async_trait]
impl LocalSink for FjallRepo {
    async fn apply(&self, event: &SyncEvent) -> Result<(), SyncError> {
        // 1) 保真：整条 SignedEvent 原样写进 sync_inbox（键 = event_id，幂等 upsert）。
        //    用 put_value_raw 直接存 JSON 字符串，避免被 serde 二次转义。
        let raw = serde_json::to_string(&event.event).map_err(|e| sev(int_err(e)))?;
        self.put_value_raw(SYNC_INBOX, &event.event.event_id.to_string(), &raw)
            .map_err(sev)?;

        // 2) UI 可读：把成绩/缺交展平成 p2p_remote_events 行（与桌面端同口径）。
        self.flatten_to_remote(event).map_err(sev)?;

        // 3) AckWarning：把本机同 id 的 Open 预警翻 Acknowledged（与桌面端 apply_ack 同口径）。
        if let EventPayload::AckWarning { warning_id, .. } = &event.event.payload {
            self.acknowledge_warning(warning_id).await.map_err(sev)?;
        }
        Ok(())
    }
}

impl FjallRepo {
    /// 把成绩/缺交事件展平成 `p2p_remote_events` 行（与桌面端 `insert_remote_event`
    /// 同字段同口径）。班级/学号用跨机器复合键 `hw-{班级键}-{学号}` 反解；班级尚未
    /// 同步到手机（路由不到本机）则跳过——保真副本已在 `sync_inbox`，可重处理。
    ///
    /// 返回是否成功写了一条 UI 可读行（用于测试/诊断观测）。
    fn flatten_to_remote(&self, event: &SyncEvent) -> CoreResult<bool> {
        let ev = &event.event;
        let known = self.local_class_keys()?;
        let student_id = match &ev.payload {
            EventPayload::Grade { student_id, .. } | EventPayload::Missing { student_id, .. } => {
                student_id
            }
            // 白板/批注/上线宣告本机不消费，只留保真副本。
            _ => return Ok(false),
        };
        let Some((class_key, number)) = parse_wire_student_id(student_id, &known) else {
            // 路由不到本机班级（多半班级还没同步到手机）→ 不展平。
            return Ok(false);
        };

        let (kind, assignment_id, subject, work_type, score, max_score) = match &ev.payload {
            EventPayload::Grade {
                assignment_id,
                subject,
                work_type,
                score,
                max_score,
                ..
            } => (
                "grade",
                assignment_id.clone(),
                subject.clone(),
                work_type.clone(),
                Some(*score as f64),
                Some(*max_score as f64),
            ),
            EventPayload::Missing {
                assignment_id,
                subject,
                work_type,
                ..
            } => (
                "missing",
                assignment_id.clone(),
                subject.clone(),
                work_type.clone().unwrap_or_else(|| "regular".to_string()),
                None,
                None,
            ),
            _ => return Ok(false),
        };

        // teacher_name：手机端暂无同事名册，留空（不影响预警合并）。
        self.seed_remote_event(
            &ev.event_id.to_string(),
            &class_key,
            &number,
            &assignment_id,
            &subject,
            &work_type,
            kind,
            score,
            max_score,
            &ev.author,
            "",
            &ev.timestamp.to_rfc3339(),
        )?;
        Ok(true)
    }

    /// 本机已同步班级的 `class_uid` 列表（= 跨机器班级键集，供 `parse_wire_student_id` 匹配）。
    fn local_class_keys(&self) -> CoreResult<Vec<String>> {
        let rows = self.scan_json(CLASSES)?;
        let mut keys = Vec::new();
        for (_, v) in rows {
            if let Ok(c) = serde_json::from_str::<crate::ClassValue>(&v) {
                if !c.class_uid.is_empty() {
                    keys.push(c.class_uid);
                }
            }
        }
        Ok(keys)
    }

    /// 读一条保真副本（诊断/重处理用）。
    pub fn read_inbox_event(&self, event_id: &str) -> CoreResult<Option<SignedEvent>> {
        match self.get_json(SYNC_INBOX, event_id)? {
            Some(json) => Ok(Some(serde_json::from_str(&json).map_err(int_err)?)),
            None => Ok(None),
        }
    }
}

/// 反解跨机器学号复合键 `hw-{班级键}-{学号}` → `(班级键, 学号)`。
///
/// 与桌面端 `hub-core::p2p::sync::parse_wire_student_id` **同口径**（最长前缀匹配，
/// 班级键本身可能含 `-`，故按已知班级键逐一前缀匹配取最长者——避免把
/// `hw-cls-1-数学-0001` 误断成班级 `cls-1` + 学号 `数学-0001`）。
fn parse_wire_student_id(sid: &str, known_keys: &[String]) -> Option<(String, String)> {
    let rest = sid.strip_prefix("hw-")?;
    let mut best: Option<(String, String)> = None;
    for key in known_keys {
        if let Some(after) = rest.strip_prefix(key.as_str()) {
            if let Some(num) = after.strip_prefix('-') {
                match &best {
                    Some((bk, _)) if bk.len() >= key.len() => {}
                    _ => best = Some((key.clone(), num.to_string())),
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use homework_ports::snapshot::SnapshotRepository;
    use libp2p_identity::Keypair;

    /// 造一条 Grade 类型的 `SyncEvent`（seq=0 = 客户端离线态，与 outbox 测试同约定）。
    fn grade_event(seq: u64, student_id: &str, assignment_id: &str) -> SyncEvent {
        let kp = Keypair::generate_ed25519();
        let ev = SignedEvent::new(
            EventPayload::Grade {
                student_id: student_id.into(),
                assignment_id: assignment_id.into(),
                score: 92.0,
                max_score: 100.0,
                subject: "数学".into(),
                work_type: "quiz".into(),
            },
            &kp,
        )
        .expect("签名应成功");
        SyncEvent {
            seq,
            teacher_id: 1,
            event: ev,
        }
    }

    fn open_repo() -> FjallRepo {
        let backend = crate::FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        FjallRepo::new(Arc::new(backend))
    }

    // ── OutboxStore ──

    #[tokio::test]
    async fn outbox_enqueue_then_pending_then_sent() {
        let repo = open_repo();
        let e = grade_event(0, "hw-cls-1-0001", "2026-10-01|a");
        let id = repo.enqueue(&e).await.unwrap();
        assert_eq!(id, 1, "首个 outbox id 应为 1");
        assert_eq!(repo.pending_count().await.unwrap(), 1);
        let items = repo.pending(10).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 1);
        assert_eq!(items[0].event, e, "pending 还原出的事件必须一致");
        // 成功发送 → 删条目
        repo.mark_sent(id).await.unwrap();
        assert_eq!(repo.pending_count().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn outbox_auto_increment_ids() {
        let repo = open_repo();
        let a = grade_event(0, "hw-cls-1-0001", "2026-10-01|a");
        let b = grade_event(0, "hw-cls-1-0002", "2026-10-01|b");
        let id_a = repo.enqueue(&a).await.unwrap();
        let id_b = repo.enqueue(&b).await.unwrap();
        assert_eq!((id_a, id_b), (1, 2));
    }

    #[tokio::test]
    async fn outbox_mark_failed_accumulates_attempts() {
        let repo = open_repo();
        let e = grade_event(0, "hw-cls-1-0001", "2026-10-01|a");
        let id = repo.enqueue(&e).await.unwrap();
        repo.mark_failed(id, "boom").await.unwrap();
        let items = repo.pending(10).await.unwrap();
        assert_eq!(items.len(), 1, "失败的条目必须保留");
        assert_eq!(items[0].attempts, 1);
        assert_eq!(items[0].last_error.as_deref(), Some("boom"));
        // 再次失败累计
        repo.mark_failed(id, "again").await.unwrap();
        let items = repo.pending(10).await.unwrap();
        assert_eq!(items[0].attempts, 2);
        assert_eq!(items[0].last_error.as_deref(), Some("again"));
    }

    #[tokio::test]
    async fn outbox_pending_is_id_ordered() {
        let repo = open_repo();
        // 乱序 enqueue，pending 必须按 id 升序
        let e2 = grade_event(0, "hw-cls-1-0002", "x");
        let e1 = grade_event(0, "hw-cls-1-0001", "y");
        repo.enqueue(&e2).await.unwrap();
        repo.enqueue(&e1).await.unwrap();
        let items = repo.pending(10).await.unwrap();
        assert_eq!(items[0].id, 1);
        assert_eq!(items[1].id, 2);
    }

    // ── LocalSink ──

    #[tokio::test]
    async fn local_sink_apply_writes_inbox_and_remote() {
        let repo = open_repo();
        // 种一个本机班级（class_uid = "cls-1"）+ 一名学生 0001
        repo.seed_class(1, 1, "初三(2)班", "cls-1").unwrap();
        repo.seed_student(1, 1, "0001", "张三").unwrap();

        // 该学生本机无预警 → AckWarning 测试前置无关；先验证成绩展平
        let e = grade_event(1, "hw-cls-1-0001", "2026-10-01|a");
        repo.apply(&e).await.unwrap();

        // 1) 保真：inbox 里有这条
        let raw = repo.read_inbox_event(&e.event.event_id.to_string()).unwrap();
        assert!(raw.is_some(), "保真副本必须在");
        assert_eq!(raw.unwrap().event_id, e.event.event_id);

        // 2) UI 可读：p2p_remote_events 里有该生该班一条 grade
        let remotes = repo.remote_events("cls-1", "0001", "").await.unwrap();
        assert_eq!(remotes.len(), 1, "应展平出一条远端成绩");
        assert_eq!(remotes[0].kind, "grade");
        assert_eq!(remotes[0].score, Some(92.0));
        assert_eq!(remotes[0].max_score, Some(100.0));
        assert_eq!(remotes[0].assignment_key, "2026-10-01|a");
    }

    #[tokio::test]
    async fn local_sink_apply_without_local_class_keeps_only_inbox() {
        let repo = open_repo();
        // 不种班级 → 事件路由不到本机
        let e = grade_event(1, "hw-cls-9-0001", "2026-10-01|a");
        repo.apply(&e).await.unwrap();

        let raw = repo.read_inbox_event(&e.event.event_id.to_string()).unwrap();
        assert!(raw.is_some(), "保真副本必须在");

        // 没有本机班级 → remote_events 查不到（没展平）
        let remotes = repo.remote_events("cls-9", "0001", "").await.unwrap();
        assert!(remotes.is_empty(), "班级未同步不应展平");
    }

    #[tokio::test]
    async fn local_sink_missing_event_flattens_as_missing() {
        let repo = open_repo();
        repo.seed_class(1, 1, "初三(2)班", "cls-1").unwrap();
        repo.seed_student(1, 1, "0001", "张三").unwrap();

        let kp = Keypair::generate_ed25519();
        let se = SignedEvent::new(
            EventPayload::Missing {
                student_id: "hw-cls-1-0001".into(),
                assignment_id: "2026-10-02|b".into(),
                subject: "语文".into(),
                work_type: Some("homework".into()),
            },
            &kp,
        )
        .unwrap();
        let e = SyncEvent {
            seq: 2,
            teacher_id: 1,
            event: se,
        };
        repo.apply(&e).await.unwrap();
        let remotes = repo.remote_events("cls-1", "0001", "").await.unwrap();
        assert_eq!(remotes.len(), 1);
        assert_eq!(remotes[0].kind, "missing");
        assert_eq!(remotes[0].score, None);
        assert_eq!(remotes[0].work_type, "homework");
    }

    #[tokio::test]
    async fn local_sink_ack_warning_flips_local() {
        let repo = open_repo();
        repo.seed_warning(7, "p2p-cls-1-0001-drop", "下滑", "High", "Open").unwrap();

        let kp = Keypair::generate_ed25519();
        let se = SignedEvent::new(
            EventPayload::AckWarning {
                warning_id: "p2p-cls-1-0001-drop".into(),
                by: "peer-x".into(),
            },
            &kp,
        )
        .unwrap();
        let e = SyncEvent {
            seq: 3,
            teacher_id: 1,
            event: se,
        };
        repo.apply(&e).await.unwrap();

        // 该预警应从 Open 翻成 Acknowledged
        let warns = repo.scan_json(crate::LOCAL_WARNINGS).unwrap();
        assert_eq!(warns.len(), 1);
        let w: crate::WarningValue = serde_json::from_str(&warns[0].1).unwrap();
        assert_eq!(w.status, "Acknowledged");
    }

    #[test]
    fn parse_wire_student_id_longest_prefix() {
        let known: Vec<String> = vec!["cls-1".into(), "cls-1-数学".into()];
        // 班级键含 '-'，应取最长匹配 "cls-1-数学"
        let r = parse_wire_student_id("hw-cls-1-数学-0001", &known).unwrap();
        assert_eq!(r, ("cls-1-数学".to_string(), "0001".to_string()));
        // 普通班级键
        let r2 = parse_wire_student_id("hw-cls-1-0002", &known).unwrap();
        assert_eq!(r2, ("cls-1".to_string(), "0002".to_string()));
        // 未知班级 → None
        assert!(parse_wire_student_id("hw-cls-9-0001", &known).is_none());
        // 非 hw- 前缀 → None（裸学号不是合法 id）
        assert!(parse_wire_student_id("cls-1-0001", &known).is_none());
    }
}
