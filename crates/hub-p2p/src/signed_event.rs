//! # 同步事件：append-only + 端到端签名
//!
//! P2P 层传递的事件本体。事件是 **append-only** 的（加成绩/缺交/白板），
//! 天然适合同步：按 `event_id` 幂等去重 + 按时间戳排序，无需复杂冲突合并（类 CRDT）。
//!
//! ## ⚠️ 签名必须保留
//! QUIC/TCP 传输自带加密（QUIC=TLS1.3），mDNS 基于 UDP 组播**不加密任何东西**，
//! 且链路加密 ≠ 身份认证。`SignedEvent` 用作者 Ed25519 私钥对整个事件体签名，
//! 配合内嵌的公开密钥与 `author`(PeerId) 绑定，**任何人都无法伪造他人事件**。
//! 身份认证（事件签名）与链路加密（QUIC/Noise）是互补且都不可省略的。

use chrono::{DateTime, Utc};
use libp2p_identity::PublicKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::Result;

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

/// 一条已签名的同步事件。
///
/// - `event_id`：全局唯一，幂等去重键（重复收到直接丢弃）;
/// - `author`：作者 PeerId，验签后必须与 `public_key` 导出的 PeerId 一致；
/// - `trace_id`：**全链路溯源 id**（见 `hub_core::trace`）。事件在节点间传递时
///   下游**继承来源节点的 trace_id**，而非各自新建，从而把"谁发出、经过哪几台
///   机器、最终在哪落库触发预警"串成一条链。**刻意不参与签名**（`signable`
///   未包含它）：它是可观测性元数据而非事实数据，允许中转节点读取/透传，不因签名
///   改动而失效。旧节点广播的旧格式事件（无此字段）经 `#[serde(default)]` 反序列化
///   为 ""，对端在 `trace_from_event` 时视作新建即可。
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
    pub signature: Vec<u8>, // Ed25519 签名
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
        let trace_id = hub_core::TraceId::new().as_str().to_string();
        let mut ev = Self {
            event_id,
            author,
            timestamp,
            trace_id,
            payload,
            public_key: keypair.public().encode_protobuf(),
            signature: Vec::new(),
        };
        ev.signature = keypair.sign(&ev.signable())?;
        Ok(ev)
    }

    /// 待签名/待验证的规范字节＝除 `signature`、`public_key`、`trace_id` 外的字段序列化。
    /// `new` 与 `verify` 必须用完全相同的构造，保证签名一致性。
    ///
    /// > **为什么 `trace_id` 不含在签名里？**
    /// > 签名保护的是事实数据（谁、何时、发了什么成绩）。`trace_id` 是跨节点溯源
    /// > 的可观测性元数据；把它排除在签名外，既能保证事实不可篡改，又允许在补齐/重传
    /// > 场景下游透传同一条链而不破坏既有签名。身认证（签名）与链路加密（QUIC/Noise）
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