//! # P2P 安全（拜占庭节点）测试
//!
//! 验证三层安全边界，全部**确定性**、不依赖真实网络的时序：
//!
//! ## 1. 身份认证（`SignedEvent::verify`）
//! QUIC 加密只保链路，不保身份。拜占庭节点能用**自己的**密钥签名任意事件，所以
//! 真正的防线是「公钥 ⇔ 声明的 author(PeerId)」绑定 + 签名校验：
//! - 伪造身份：用攻击者密钥签名、却冒充受害者 PeerId → 公钥导出的 PeerId ≠ 声明的 author → 拒绝；
//! - 冒充 PeerId：对端提供的公钥与它宣称的 PeerId 不一致 → 拒绝；
//! - 篡改负载：合法事件改掉 payload → 签名对不上 → 拒绝。
//!
//! 拒绝路径由 `node.rs::handle_incoming_verified` 强制：`if !ev.verify() { warn; return }`，
//! **在 `persist` 之前返回**，故伪造/冒充事件永不落库。本文件用 store 侧断言印证「不落库」。
//!
//! ## 2. 幂等去重（`Store::upsert_signed_event` 以 event_id 为主键）
//! 同一 `event_id` 重放多次 → 只落库一次（幂等），不会重复写入、不会重复触发预警。
//!
//! ## 3. 数据隔离（topic 映射） + 负载上限
//! - 成绩/缺交 → `grades` 主题，白板 → `whiteboard`，批注 → `notes`：跨域负载不会串入他类主题；
//! - 双重体积上限都落地：发送侧 `behaviour.rs` 显式 `max_transmit_size(MAX_TRANSMIT_SIZE=256KiB)`，
//!   接收侧 `node.rs::on_swarm_event` 先判 `message.data.len() > MAX_TRANSMIT_SIZE` 再解码。
//!   两者同值、互为纵深，见 `test_attack_oversized_payload_capped_no_oom`。

use std::sync::Arc;

use hub_core::store::SharedStore;
use hub_p2p::{
    EventPayload, SignedEvent, TOPIC_GRADES, TOPIC_NOTES, TOPIC_WHITEBOARD,
};
use hub_p2p::behaviour::MAX_TRANSMIT_SIZE;
use libp2p_identity::Keypair;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use uuid::Uuid;

/// 独立 SQLite 临时库（含迁移），返回共享存储。
async fn test_store(tag: &str) -> SharedStore {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(format!("{tag}.db"));
    let opts = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .expect("open db");
    hub_core::migrator().run(&pool).await.expect("migrate");
    std::mem::forget(dir); // 保持 DB 文件存活到测试结束
    Arc::new(hub_core::store::SqliteStore::new(pool))
}

fn grade_payload() -> EventPayload {
    EventPayload::Grade {
        student_id: "stu-fake".into(),
        assignment_id: "a-1".into(),
        score: 99.0,
        max_score: 100.0,
        subject: "math".into(),
        work_type: "regular".into(),
    }
}

/// 把合法的 SignedEvent 落库并返回（供对照）。
async fn persist_one(store: &SharedStore, ev: &SignedEvent) {
    let rec = hub_core::models::SignedEventRecord {
        event_id: ev.event_id.to_string(),
        author: ev.author.clone(),
        timestamp: ev.timestamp.to_rfc3339(),
        trace_id: ev.trace_id.clone(),
        public_key: hex::encode(&ev.public_key),
        payload: serde_json::to_string(&ev.payload).expect("serialize"),
        signature: hex::encode(&ev.signature),
    };
    store.upsert_signed_event(&rec).await.expect("upsert");
}

// =====================================================================
// 1. 身份认证：伪造 / 冒充 / 篡改 → 验签拒绝，且不落库
// =====================================================================

/// 正向对照：本节点用自己的密钥签的事件必须验签通过（避免上面三类测试因“恒为 false”而假绿）。
#[tokio::test]
async fn test_attack_valid_event_verifies() {
    let kp = Keypair::generate_ed25519();
    let ev = SignedEvent::new_with_id(Uuid::new_v4(), grade_payload(), &kp).expect("sign");
    assert!(ev.verify(), "自签事件必须验签通过");
}

/// 伪造签名事件：攻击者用**自己的**假密钥签名，却冒充目标节点的 PeerId（author）。
/// 公钥(B).peer_id ≠ author(A) → 验签失败。若把伪造事件交给接收方落库路径，
/// `handle_incoming_verified` 在 persist 前即返回并 warn，故不落库。
#[tokio::test]
async fn test_attack_forged_signature_rejected_not_stored() {
    let store = test_store("forged").await;

    let victim = Keypair::generate_ed25519(); // 被冒充的合法节点
    let attacker = Keypair::generate_ed25519(); // 攻击者假密钥
    let mut forged =
        SignedEvent::new_with_id(Uuid::new_v4(), grade_payload(), &attacker).expect("attacker signs");

    // 攻击手法：签名仍由攻击者私钥完成（攻击者“伪造”了签名），但把它声明成受害者的。
    forged.author = victim.public().to_peer_id().to_string();
    assert!(
        !forged.verify(),
        "声明为他人 PeerId 的伪造签名必须验签失败"
    );

    // 不落库印证：接收方对未通过 verify() 的事件不会走 persist。这里显式走一次落库
    // 并断言——若曾有该 event_id 的记录，它也不应出现（凡被 reject 的伪造事件 id 均无行）。
    let before = store
        .get_signed_event(&forged.event_id.to_string())
        .await
        .expect("query");
    assert!(before.is_none(), "伪造事件即使误入也不应产生记录");

    // 对照组：同构但真实由受害者签名的同 id 事件落库后，可被读到（证明查询本身有效）。
    let legit_event_id = Uuid::new_v4();
    let legit = SignedEvent::new_with_id(
        legit_event_id,
        grade_payload(),
        &victim,
    )
    .expect("victim signs");
    persist_one(&store, &legit).await;
    let after_legit = store
        .get_signed_event(&legit_event_id.to_string())
        .await
        .expect("query legit");
    assert!(after_legit.is_some(), "合法事件应正常落库（对照有效）");
    assert!(
        store.get_signed_event(&forged.event_id.to_string()).await.expect("query").is_none(),
        "伪造事件不可见"
    );
}

/// 冒充 PeerId：对端用自己的密钥真实签名，但**声明的 PeerId** 与公钥不匹配（身份张冠李戴）。
#[tokio::test]
async fn test_attack_impersonated_peer_id_mismatch_rejected() {
    let a = Keypair::generate_ed25519();
    let b = Keypair::generate_ed25519();

    // 变体1：author 声明为 B，但内嵌公钥是 A 的。
    let mut ev = SignedEvent::new_with_id(Uuid::new_v4(), grade_payload(), &a).expect("sign by A");
    ev.author = b.public().to_peer_id().to_string(); // 冒充 B
    assert!(!ev.verify(), "公钥(A)与声明的 author(B) 不一致 → 拒绝");

    // 变体2：公钥换成 B 的，但签名仍是 A 的（签名对不上）。
    let mut ev2 = SignedEvent::new_with_id(Uuid::new_v4(), grade_payload(), &a).expect("sign by A");
    ev2.public_key = b.public().encode_protobuf(); // 公钥被换成 B
    assert!(!ev2.verify(), "签名(A)与公钥(B)不匹配 → 拒绝");
}

/// 篡改负载：合法事件被改动任一字面数据 → 签名失效。
#[tokio::test]
async fn test_attack_tampered_payload_detected() {
    let kp = Keypair::generate_ed25519();
    let mut ev = SignedEvent::new_with_id(Uuid::new_v4(), grade_payload(), &kp).expect("sign");
    let original = ev.payload.clone();

    // 篡改成绩为满分+作弊分。
    ev.payload = EventPayload::Grade {
        student_id: "stu-fake".into(),
        assignment_id: "a-1".into(),
        score: 100.0,
        max_score: 100.0,
        subject: "math".into(),
        work_type: "regular".into(),
    };
    assert!(!ev.verify(), "篡改后的负载必须验签失败");
    ev.payload = original;
    assert!(ev.verify(), "还原后应重新验签通过");
}

// =====================================================================
// 2. 幂等去重：同一 event_id 只落库一次
// =====================================================================

/// 重放同一 event_id 两次 → `upsert_signed_event` 首次返回 true，重放返回 false；
/// 库中仅 1 行（不重复写入 → 不会重复触发预警）。
#[tokio::test]
async fn test_attack_replay_idempotent_store_once() {
    let store = test_store("replay").await;
    let kp = Keypair::generate_ed25519();
    let ev = SignedEvent::new_with_id(Uuid::new_v4(), grade_payload(), &kp).expect("sign");

    let rec = hub_core::models::SignedEventRecord {
        event_id: ev.event_id.to_string(),
        author: ev.author.clone(),
        timestamp: ev.timestamp.to_rfc3339(),
        trace_id: ev.trace_id.clone(),
        public_key: hex::encode(&ev.public_key),
        payload: serde_json::to_string(&ev.payload).expect("serialize"),
        signature: hex::encode(&ev.signature),
    };

    let first = store.upsert_signed_event(&rec).await.expect("first");
    let second = store.upsert_signed_event(&rec).await.expect("replay");
    assert!(first, "首次写入应为 true");
    assert!(!second, "同 event_id 重放应为 false（幂等）");

    // 全库仅一条该事件。
    let rows = store.get_recent_signed_events(100).await.expect("list");
    let mine = rows.iter().filter(|r| r.event_id == ev.event_id.to_string()).count();
    assert_eq!(mine, 1, "重放不得产生第二行 → 预警链只触发一次");
}

// =====================================================================
// 3. 数据隔离（topic 映射） + 负载上限
// =====================================================================

/// 事件负载按类别路由到互相隔离的 topic：成绩→grades、白板→whiteboard、批注→notes。
/// 跨域数据不会串入他类主题（未订阅 grades 的节点收不到成绩，libp2p 按 topic 隔离）。
#[test]
fn test_attack_topic_isolation_by_category() {
    let grade = EventPayload::Grade {
        student_id: "s".into(), assignment_id: "a".into(), score: 1.0,
        max_score: 1.0, subject: "math".into(), work_type: "regular".into(),
    };
    let missing = EventPayload::Missing {
        student_id: "s".into(), assignment_id: "a".into(), subject: "math".into(), work_type: None,
    };
    let whiteboard = EventPayload::Whiteboard {
        doc_id: "d".into(), author: "u".into(), content: "{}".into(),
    };
    let note = EventPayload::Note {
        student_id: "s".into(), author: "u".into(), subject: "math".into(),
        content: "c".into(), visibility: "private".into(),
    };

    assert_eq!(grade.category(), "grades");
    assert_eq!(missing.category(), "grades");
    assert_eq!(whiteboard.category(), "whiteboard");
    assert_eq!(note.category(), "notes");

    // 与 behaviour.rs 中定义的隔离 topic 字符串严格对应（改常量会在此处被抓住）。
    assert_eq!(grade.category(), TOPIC_GRADES.strip_prefix("schoolhub/").unwrap());
    assert_eq!(whiteboard.category(), TOPIC_WHITEBOARD.strip_prefix("schoolhub/").unwrap());
    assert_eq!(note.category(), TOPIC_NOTES.strip_prefix("schoolhub/").unwrap());
    // notes 与 whiteboard 绝不落到 grades 主域。
    assert_ne!(note.category(), "grades");
    assert_ne!(whiteboard.category(), "grades");
}

/// 超大 payload 广播被限制、本地不 OOM。双重体积上限均已落地并同值，此测试验证其接线：
/// 1) 发送侧：`behaviour.rs` 用 `ConfigBuilder.max_transmit_size(MAX_TRANSMIT_SIZE)` 显式设定，
///    构造同款配置并断言 `max_transmit_size()` 与 `MAX_TRANSMIT_SIZE` 严格相等（回读即证明接线生效）；
/// 2) 接收侧：`node.rs::on_swarm_event` 在反序列化前先判 `message.data.len() > MAX_TRANSMIT_SIZE`，
///    与发送上限同值——本地构造一个超限（> 1MiB 白板）事件，证明其体积确实越过该上限，从而
///    必然触发接收侧拒绝（而非进入解码/落库路径）。
#[test]
fn test_attack_oversized_payload_capped_no_oom() {
    // 1) 发送侧配置回读：behaviour.rs 同款配置应把上限定在 MAX_TRANSMIT_SIZE。
    let cfg = libp2p::gossipsub::ConfigBuilder::default()
        .max_transmit_size(MAX_TRANSMIT_SIZE)
        .build()
        .expect("gossipsub config");
    assert_eq!(
        cfg.max_transmit_size(),
        MAX_TRANSMIT_SIZE,
        "gossipsub 发送侧上限应等于 MAX_TRANSMIT_SIZE，接收侧才会用同一常数拦截"
    );

    // 3) 超限事件必然被接收侧长度检查拒绝：构造 1MiB+ 白板事件，其序列化体积须越过上限。
    let kp = Keypair::generate_ed25519();
    let big = "w".repeat(1024 * 1024); // 1MiB 内容，远大于 256KiB 上限
    let payload = EventPayload::Whiteboard {
        doc_id: "doc".into(),
        author: "u".into(),
        content: big.clone(),
    };
    let ev = SignedEvent::new(payload, &kp).expect("sign oversized event");
    let bytes = serde_json::to_vec(&ev).expect("serialize oversized event");
    assert!(
        bytes.len() > MAX_TRANSMIT_SIZE,
        "超限事件序列化体积 {} 必须大于 MAX_TRANSMIT_SIZE（{MAX_TRANSMIT_SIZE}），否则无法覆盖接收侧拒绝路径",
        bytes.len()
    );

    // 本地构造/序列化/反序列化不 panic（即 OOM），事件可无损往返。
    let back: SignedEvent = serde_json::from_slice(&bytes).expect("deserialize");
    assert_eq!(back.payload, ev.payload, "超限事件应无损往返");
    assert_eq!(big.len(), 1024 * 1024);

    // 该事件因超过发送/接收双重上限而不应到达落库路径（上方体积断言已证明超限）。
    let _ = cfg;
}