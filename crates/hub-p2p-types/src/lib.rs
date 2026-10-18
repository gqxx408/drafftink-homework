//! # hub-p2p-types —— 轻量 P2P 事件类型与溯源 id（零 sqlx / 零 libp2p / 零网络）
//!
//! 把 `SignedEvent` / `EventPayload` / `TraceId` 从 `hub-p2p`（它依赖 libp2p 网络栈 +
//! 经 `hub-core` 间接拉进 sqlx）里拆出来，放进这个**只含类型、不含任何传输/存储实现**
//! 的 crate。
//!
//! ## 为什么要独立
//!
//! 手机端 TCP 同步（`homework-sync`）与桌面端 P2P（`hub-p2p`）共享同一套事件语义，
//! 但手机端二进制**绝不能**拉进 libp2p（QUIC/gossipsub/tcp 等 30+ crate）和 sqlx /
//! `libsqlite3-sys`——那正是 fjall 迁移要消除的 C 符号冲突与体积膨胀。把事件类型独立
//! 出来后，`homework-sync` 只依赖本 crate + `homework-ports`，其 `Cargo.toml` 里不再出现
//! sqlx / libp2p，红线可被工具锁死（见仓库根 `deny.toml` + `scripts/check-sync-deps.sh`）。
//!
//! ## 与 `hub-p2p` 的关系（向后兼容）
//!
//! `hub-p2p` 继续 `pub use hub_p2p_types::{EventPayload, SignedEvent};` 作为 re-export，
//! 桌面端代码无需改动；`hub-core::TraceId` 同理 re-export 自本 crate。新代码请直接
//! `use hub_p2p_types::{EventPayload, SignedEvent, TraceId};`。

use chrono::{DateTime, Utc};
use libp2p_identity::PublicKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 本 crate 的错误类型（仅签名失败一种）。实现 `std::error::Error`，
/// 因此可被 `anyhow::Error::from` 自动转换，桌面端 `?` 无需改动。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("ed25519 signing failed: {0}")]
    Signing(String),
}

/// 便捷别名：本 crate 内 `SignedEvent::new` 的返回类型。
pub type Result<T> = std::result::Result<T, Error>;

// ───────────────────────────── 溯源 id ─────────────────────────────

/// 一条溯源链的唯一标识。本质是 UUID v4 的薄封装。
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct TraceId(String);

impl TraceId {
    /// 生成一个新的随机 `trace_id`。
    pub fn new() -> Self {
        TraceId(Uuid::new_v4().to_string())
    }

    /// 从已有字符串构造（跨节点继承溯源链用）。
    pub fn from_string(s: String) -> Self {
        TraceId(s)
    }

    /// 原始字符串引用。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for TraceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Debug for TraceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("TraceId").field(&self.0).finish()
    }
}

// ───────────────────────────── 事件负载 ─────────────────────────────

/// 事件负载：成绩 / 缺交 / 白板 / 教师批注（subject 用字符串，跨节点协议稳定）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EventPayload {
    /// 一次作业/考核已批改（score 为原始分）。
    Grade {
        student_id: String,
        assignment_id: String,
        score: f32,
        max_score: f32,
        subject: String,
        work_type: String, // "homework"/"quiz"/"regular"/"mock"/"final"/"competition"
    },
    /// 一次作业缺交。
    Missing {
        student_id: String,
        assignment_id: String,
        subject: String,
        work_type: Option<String>,
    },
    /// 白板快照（content 为快照 JSON）。
    Whiteboard {
        doc_id: String,
        author: String,
        content: String,
    },
    /// 教师批注。
    Note {
        student_id: String,
        author: String,
        subject: String,
        content: String,
        visibility: String,
    },
    /// 教师上线宣告：让同事知道"这台机器是谁、教哪些班"。
    ///
    /// 身份认证靠 `author`(PeerId) + 签名，但 PeerId 不是人话；昵称与班级随负载广播，
    /// 对端把它记进本机名册（状态栏显示"张老师"、按班级过滤），**不参与任何数据事实**。
    Presence {
        teacher_name: String,
        /// 本机参与同步的班级 key（`class-{key}` 里的 `key`）。
        class_keys: Vec<String>,
        sent_at: String,
    },
    /// 预警确认广播：一方确认了某条预警，别的老师那边同一条也该变绿。
    ///
    /// `warning_id` 是**跨机器稳定**的（homework 侧按 `班级key-学号-类型` 生成），
    /// 所以对端拿它直接翻状态即可，不需要再做映射。
    AckWarning {
        warning_id: String,
        /// 谁确认的（老师昵称/PeerId，审计用）。
        by: String,
    },
}

impl EventPayload {
    /// 大致分类，用于选择发布到哪个 topic（成绩/缺交→grades，白板→whiteboard，批注→notes）。
    pub fn category(&self) -> &'static str {
        match self {
            EventPayload::Grade { .. } | EventPayload::Missing { .. } => "grades",
            EventPayload::Whiteboard { .. } => "whiteboard",
            EventPayload::Note { .. } => "notes",
            EventPayload::Presence { .. } => "presence",
            EventPayload::AckWarning { .. } => "acks",
        }
    }
}

// ───────────────────────────── 已签名事件 ─────────────────────────────

/// 一条已签名的同步事件。
///
/// - `event_id`：全局唯一，幂等去重键（重复收到直接丢弃）;
/// - `author`：作者 PeerId，验签后必须与 `public_key` 导出的 PeerId 一致；
/// - `trace_id`：**全链路溯源 id**（见 [`TraceId`]）。事件在节点间传递时
///   下游**继承来源节点的 trace_id**，而非各自新建，从而把"谁发出、经过哪几台
///   机器、最终在哪落库触发预警"串成一条链。**刻意不参与签名**（`signable`
///   未包含它）：它是可观测性元数据而非事实数据，允许中转节点读取/透传，不因签名
///   改动而失效。旧节点广播的旧格式事件（无此字段）经 `#[serde(default)]` 反序列化
///   为 ""，对端在溯源时视作新建即可。
/// - `public_key`：作者的 Ed25519 公钥（protobuf 编码），供对端验签（身份绑定）;
/// - 签名覆盖除 `signature`/`public_key`/`trace_id` 外的全部字段。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedEvent {
    pub event_id: Uuid,
    pub author: String,
    pub timestamp: DateTime<Utc>,
    #[serde(default)]
    pub trace_id: String,
    pub payload: EventPayload,
    pub public_key: Vec<u8>, // PublicKey as_protobuf_encoding
    pub signature: Vec<u8>,  // Ed25519 签名
}

impl SignedEvent {
    /// 构造并签名一条新事件（`event_id` 自动生成、时间戳取当前）。
    pub fn new(payload: EventPayload, keypair: &libp2p_identity::Keypair) -> Result<Self> {
        Self::new_with_id(Uuid::new_v4(), payload, keypair)
    }

    /// 构造并签名；`event_id` 由调用方指定（测试/补齐场景复用）。
    pub fn new_with_id(
        event_id: Uuid,
        payload: EventPayload,
        keypair: &libp2p_identity::Keypair,
    ) -> Result<Self> {
        let author = keypair.public().to_peer_id().to_string();
        let timestamp = Utc::now();
        // 本节点新产生的事件是这条溯源链的源头，分配一条全新的 trace_id。
        let trace_id = TraceId::new().as_str().to_string();
        let mut ev = Self {
            event_id,
            author,
            timestamp,
            trace_id,
            payload,
            public_key: keypair.public().encode_protobuf(),
            signature: Vec::new(),
        };
        ev.signature = keypair
            .sign(&ev.signable())
            .map_err(|e| Error::Signing(e.to_string()))?;
        Ok(ev)
    }

    /// 待签名/待验证的规范字节＝除 `signature`、`public_key`、`trace_id` 外的字段序列化。
    /// `new` 与 `verify` 必须用完全相同的构造，保证签名一致性。
    ///
    /// > **为什么 `trace_id` 不含在签名里？**
    /// > 签名保护的是事实数据（谁、何时、发了什么成绩）。`trace_id` 是跨节点溯源
    /// > 的可观测性元数据；把它排除在签名外，既能保证事实不可篡改，又允许在补齐/重传
    /// > 场景下游透传同一条链而不破坏既有签名。身份认证（签名）与链路加密（QUIC/Noise）
    /// > 是正交且必须的，trace 只做日志串联、不做鉴权。
    fn signable(&self) -> Vec<u8> {
        let body = serde_json::json!({
            "event_id": self.event_id,
            "author": self.author,
            "timestamp": self.timestamp.to_rfc3339(),
            "payload": self.payload,
        });
        serde_json::to_vec(&body).unwrap_or_default()
    }

    /// 验签：还原作者公钥 → 校验公钥确实对应 `author`(PeerId) → 校验签名。
    /// 任何一步失败都返回 `false`（不 panic，调用方负责丢弃 + `tracing::warn!`）。
    pub fn verify(&self) -> bool {
        let Ok(pubkey) = PublicKey::try_decode_protobuf(&self.public_key) else {
            return false;
        };
        // 身份绑定：公钥导出的 PeerId 必须与声明的 author 一致。
        if pubkey.to_peer_id().to_string() != self.author {
            return false;
        }
        // `verify` 已返回 bool，无需再 `unwrap_or`。
        pubkey.verify(&self.signable(), &self.signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use libp2p_identity::Keypair;

    #[test]
    fn signed_event_roundtrip_sign_verify() {
        let kp = Keypair::generate_ed25519();
        let ev = SignedEvent::new(
            EventPayload::Grade {
                student_id: "20260101".into(),
                assignment_id: "1".into(),
                score: 92.0,
                max_score: 100.0,
                subject: "数学".into(),
                work_type: "quiz".into(),
            },
            &kp,
        )
        .expect("签名应成功");
        assert!(ev.verify(), "刚签的事件必须验签通过");
        assert_eq!(ev.event_id.to_string().len(), 36);
    }

    #[test]
    fn verify_rejects_tampered_payload() {
        let kp = Keypair::generate_ed25519();
        let mut ev = SignedEvent::new(
            EventPayload::Missing {
                student_id: "1".into(),
                assignment_id: "1".into(),
                subject: "语文".into(),
                work_type: Some("homework".into()),
            },
            &kp,
        )
        .expect("签名应成功");
        // 篡改负载后签名必然失效（注意：真实场景负载在 signable 里是序列化后的，
        // 这里直接改内存字段即可模拟"传输中被改"）。
        ev.payload = EventPayload::Missing {
            student_id: "999".into(),
            assignment_id: "1".into(),
            subject: "语文".into(),
            work_type: Some("homework".into()),
        };
        assert!(!ev.verify(), "被篡改的事件必须验签失败");
    }

    #[test]
    fn trace_id_unique_and_from_string() {
        let a = TraceId::new();
        let b = TraceId::new();
        assert_ne!(a, b);
        assert_eq!(a.as_str().len(), 36);
        let inherited = TraceId::from_string("given-trace".into());
        assert_eq!(inherited.as_str(), "given-trace");
    }

    #[test]
    fn event_payload_category() {
        assert_eq!(
            EventPayload::Grade {
                student_id: "1".into(),
                assignment_id: "1".into(),
                score: 1.0,
                max_score: 1.0,
                subject: "s".into(),
                work_type: "w".into(),
            }
            .category(),
            "grades"
        );
        assert_eq!(
            EventPayload::Whiteboard {
                doc_id: "d".into(),
                author: "a".into(),
                content: "c".into()
            }
            .category(),
            "whiteboard"
        );
    }
}
