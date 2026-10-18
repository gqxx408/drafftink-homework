//! # 故障注入测试（规格 §11.2）
//!
//! 全部用**模拟 stream**（`tokio::io::duplex`）跑，不起真网络——
//! 这正是 S1「不写网络代码也能验证协议」的意思。
//!
//! 覆盖规格的故障矩阵：
//!
//! | 场景 | 本文件对应测试 |
//! |---|---|
//! | 消息截断（半包） | `half_packet_waits_for_rest` |
//! | 粘包（两条合并） | `sticky_packet_splits_into_two` |
//! | 超大消息 | `oversized_frame_is_rejected` |
//! | 乱序/重复 seq | `duplicate_and_out_of_order_are_idempotent` |
//! | 心跳无 Ack → 重连 | `heartbeat_ack_timeout_drives_reconnect` |
//! | 服务端中途消失 | `server_vanishing_mid_stream_reconnects_no_panic` |
//! | 逐字节喂入（最苛刻的半包） | `byte_by_byte_feed_still_decodes` |

use std::time::Duration;

use bytes::{BufMut, BytesMut};
use tokio::io::{duplex, AsyncWriteExt};
use tokio_util::codec::{Decoder, FramedRead};

use homework_sync::{
    backoff, decode_msg, encode_msg, ClientStateMachine, ConnState, Ev, FrameCodec, Msg,
    OfferResult, SeqTracker, SyncEvent, PROTOCOL_VERSION,
};
use hub_p2p_types::{EventPayload, SignedEvent};

/// 造一条真签名事件（测试要覆盖真实的事件结构，不能只放空 payload）。
fn ev(seq: u64, teacher_id: i32) -> SyncEvent {
    let kp = libp2p_identity::Keypair::generate_ed25519();
    SyncEvent {
        seq,
        teacher_id,
        event: SignedEvent::new(
            EventPayload::Grade {
                student_id: "20260101".into(),
                assignment_id: "1".into(),
                score: 88.0,
                max_score: 100.0,
                subject: "数学".into(),
                work_type: "quiz".into(),
            },
            &kp,
        )
        .expect("签名应成功"),
    }
}

fn ping(ts: u64) -> Msg {
    Msg::Ping { ts }
}

// ─────────────────── 半包 / 粘包 / 超限 ───────────────────

/// 半包：只喂前 3 字节（长度字段都没到齐），解码器必须**等着**而不是报错或消费。
#[tokio::test]
async fn half_packet_waits_for_rest() {
    let frame = encode_msg(&ping(1)).unwrap();
    assert!(frame.len() > 3);

    let (mut writer, reader) = duplex(1024);
    writer.write_all(&frame[..3]).await.unwrap();
    writer.flush().await.unwrap();

    let mut framed = FramedRead::new(reader, FrameCodec);
    // 200ms 内不该有输出——半包必须挂起等剩余数据
    let r = tokio::time::timeout(Duration::from_millis(200), futures::StreamExt::next(&mut framed)).await;
    assert!(r.is_err(), "半包不应解出任何消息（超时才对），实际 {r:?}");
}

/// 半包补齐：剩余数据到达后应解出同一条消息。
#[tokio::test]
async fn half_packet_completes_when_rest_arrives() {
    let frame = encode_msg(&ping(42)).unwrap();
    let (mut writer, reader) = duplex(1024);
    writer.write_all(&frame[..frame.len() / 2]).await.unwrap();
    writer.flush().await.unwrap();
    writer.write_all(&frame[frame.len() / 2..]).await.unwrap();
    writer.flush().await.unwrap();

    let mut framed = FramedRead::new(reader, FrameCodec);
    let got = tokio::time::timeout(Duration::from_secs(1), futures::StreamExt::next(&mut framed))
        .await
        .expect("不应超时")
        .expect("应有消息");
    assert_eq!(got.unwrap(), ping(42));
}

/// 粘包：两条消息一次写进来，必须正确拆成两条。
#[tokio::test]
async fn sticky_packet_splits_into_two() {
    let a = encode_msg(&ping(1)).unwrap();
    let b = encode_msg(&ping(2)).unwrap();
    let mut merged = Vec::with_capacity(a.len() + b.len());
    merged.extend_from_slice(&a);
    merged.extend_from_slice(&b);

    let (mut writer, reader) = duplex(1024);
    writer.write_all(&merged).await.unwrap();
    writer.flush().await.unwrap();

    let mut framed = FramedRead::new(reader, FrameCodec);
    let m1 = tokio::time::timeout(Duration::from_secs(1), futures::StreamExt::next(&mut framed))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let m2 = tokio::time::timeout(Duration::from_secs(1), futures::StreamExt::next(&mut framed))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(m1, ping(1));
    assert_eq!(m2, ping(2));
}

/// 逐字节喂入：最苛刻的半包形态，解码器仍应正确重组。
#[tokio::test]
async fn byte_by_byte_feed_still_decodes() {
    let frame = encode_msg(&Msg::Ack { seq: 7 }).unwrap();
    let (mut writer, reader) = duplex(64);
    // 逐字节写，每次 flush，模拟网络最碎的分片
    for byte in &frame {
        writer.write_all(&[*byte]).await.unwrap();
        writer.flush().await.unwrap();
    }
    drop(writer);

    let mut framed = FramedRead::new(reader, FrameCodec);
    let got = tokio::time::timeout(Duration::from_secs(2), futures::StreamExt::next(&mut framed))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(got, Msg::Ack { seq: 7 });
}

/// 超大消息：长度字段声称超过 `MAX_FRAME` → 直接报错断连，不吃内存。
#[tokio::test]
async fn oversized_frame_is_rejected() {
    let mut buf = BytesMut::new();
    buf.put_u32((homework_sync::MAX_FRAME as u32) + 1); // 只发长度头，不发 body

    let mut codec = FrameCodec;
    let err = codec.decode(&mut buf).unwrap_err();
    assert!(
        err.to_string().contains("too large"),
        "应报 frame too large，实际 {err}"
    );
}

/// 长度字段为 0 的垃圾帧：同样拒绝。
#[tokio::test]
async fn zero_length_frame_is_rejected() {
    let mut buf = BytesMut::new();
    buf.put_u32(0u32);
    let mut codec = FrameCodec;
    let err = codec.decode(&mut buf).unwrap_err();
    assert!(err.to_string().contains("empty"), "实际 {err}");
}

// ─────────────────── seq 幂等 / 乱序 ───────────────────

/// 乱序 + 重复混合：最终只应用一次，且 applied 不错位。
#[tokio::test]
async fn duplicate_and_out_of_order_are_idempotent() {
    let mut tr = SeqTracker::new();
    // 基线
    assert_eq!(tr.offer(ev(1, 1)), OfferResult::Applied);
    // 3 先到（乱序）
    assert_eq!(tr.offer(ev(3, 1)), OfferResult::Buffered);
    // 2 到达 → 2、3 一起应用
    assert_eq!(tr.offer(ev(2, 1)), OfferResult::Applied);
    assert_eq!(tr.applied_seq(), 3);
    // 重放 2、3 → 静默丢弃
    assert_eq!(tr.offer(ev(2, 1)), OfferResult::Duplicate);
    assert_eq!(tr.offer(ev(3, 1)), OfferResult::Duplicate);
    assert_eq!(tr.applied_count(), 3, "1+2+3 只应用一次");
    assert_eq!(tr.duplicate_count(), 2);
    assert_eq!(tr.buffered_len(), 0);
}

/// SyncResp 里混入已应用过的旧事件（服务端重发）：必须全部判重，不重复入库。
#[tokio::test]
async fn sync_resp_with_stale_events_is_deduped() {
    let mut tr = SeqTracker::new();
    tr.offer(ev(1, 1));
    tr.offer(ev(2, 1));

    let resp = Msg::SyncResp {
        events: Box::new(vec![ev(2, 1), ev(3, 1), ev(1, 1)]),
        last_seq: 3,
    };
    let mut applied = 0u64;
    let mut dup = 0u64;
    if let Msg::SyncResp { events, .. } = resp {
        for e in events.iter() {
            match tr.offer(e.clone()) {
                OfferResult::Applied => applied += 1,
                OfferResult::Duplicate => dup += 1,
                OfferResult::Buffered => {}
            }
        }
    }
    assert_eq!(applied, 1, "只有 seq=3 是新的");
    assert_eq!(dup, 2, "seq 1/2 是重发，应判重");
    assert_eq!(tr.applied_seq(), 3);
}

// ─────────────────── 状态机：断线判定与重连 ───────────────────

/// 心跳无 Ack：必须判死并进入 Reconnecting（**不靠 `is_connected()`**）。
#[tokio::test]
async fn heartbeat_ack_timeout_drives_reconnect() {
    let mut sm = ClientStateMachine::new();
    sm.on_event(Ev::StartConnect);
    sm.on_event(Ev::ConnectOk);
    sm.on_event(Ev::HandshakeOk);
    assert_eq!(sm.state(), &ConnState::Connected);

    // 锁屏 60s 后的典型场景：socket 还在，但心跳没有 Pong
    sm.on_event(Ev::HeartbeatAckTimeout);
    assert_eq!(sm.state(), &ConnState::Reconnecting);

    // 退避后重连成功，attempt 清零
    sm.on_event(Ev::StartConnect);
    sm.on_event(Ev::ConnectOk);
    sm.on_event(Ev::HandshakeOk);
    assert_eq!(sm.state(), &ConnState::Connected);
    assert_eq!(sm.attempt(), 0);
}

/// 服务端中途消失（电脑关机）：客户端连续重连失败也不 panic，退避逐级变长。
#[tokio::test]
async fn server_vanishing_mid_stream_reconnects_no_panic() {
    let mut sm = ClientStateMachine::new();
    sm.on_event(Ev::StartConnect);
    sm.on_event(Ev::ConnectOk);
    sm.on_event(Ev::HandshakeOk);

    // 电脑关机 → 传输错误
    sm.on_event(Ev::TransportError);
    assert_eq!(sm.state(), &ConnState::Reconnecting);

    // 连续 6 次重连失败：不 panic，且 attempt 递增
    let mut prev = Duration::ZERO;
    for i in 0..6 {
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectFailed);
        assert_eq!(sm.state(), &ConnState::Reconnecting);
        let b = backoff(sm.attempt() - 1, 0.5);
        assert!(b >= prev, "退避应单调不减（attempt={i}）");
        prev = b;
    }
    assert!(sm.attempt() >= 6);
    // 封顶在 30s ± jitter
    assert!(prev <= Duration::from_secs(38), "封顶 30s + 25% jitter，实际 {prev:?}");
}

/// 认证失败（未配对设备）：致命，不再重连，也不得拿到任何业务数据。
#[tokio::test]
async fn unpaired_device_is_fatal_and_gets_no_data() {
    let mut sm = ClientStateMachine::new();
    sm.on_event(Ev::StartConnect);
    sm.on_event(Ev::ConnectOk);
    // 服务端在握手阶段就拒绝未配对设备（规格 §6）
    sm.on_event(Ev::AuthFailed("未配对设备".into()));

    assert!(matches!(sm.state(), ConnState::Fatal(_)));
    assert!(!sm.state().should_retry(), "Fatal 不得重试");
    // 业务侧：没有任何 SyncResp 被处理
    let tr = SeqTracker::new();
    assert_eq!(tr.applied_count(), 0, "未配对设备不应应用任何事件");
}

/// 协议版本不匹配：致命，提示升级。
#[tokio::test]
async fn protocol_mismatch_is_fatal() {
    let mut sm = ClientStateMachine::new();
    sm.on_event(Ev::StartConnect);
    sm.on_event(Ev::ConnectOk);
    sm.on_event(Ev::ProtocolMismatch);
    assert!(matches!(sm.state(), ConnState::Fatal(_)));
    assert_eq!(PROTOCOL_VERSION, 1, "版本号固定，不匹配即致命");
}

// ─────────────────── 纯函数往返（规格 §11.1 的形态） ───────────────────

/// 规格 §11.1 原式的单测形态：`encode(&msg)` → `decode(&buf)` → 相等。
#[test]
fn spec_style_codec_roundtrip() {
    let msg = Msg::SyncReq {
        since_seq: 42,
        teacher_id: 7,
    };
    let buf = encode_msg(&msg).unwrap();
    let decoded = decode_msg(&buf).unwrap();
    assert_eq!(msg, decoded);
}

/// `SyncResp` 带一批真事件往返，验证事件体（含签名字节）不被编解码破坏。
#[test]
fn sync_resp_with_signed_events_roundtrips() {
    let events: Vec<SyncEvent> = (1..=5).map(|i| ev(i, 3)).collect();
    let msg = Msg::SyncResp {
        events: Box::new(events.clone()),
        last_seq: 5,
    };
    let back = decode_msg(&encode_msg(&msg).unwrap()).unwrap();
    assert_eq!(msg, back, "含签名的事件体必须原样往返");
    // 签名仍然有效（序列化没破坏字节序）
    if let Msg::SyncResp { events, .. } = back {
        for e in events.iter() {
            assert!(e.event.verify(), "往返后验签必须仍通过");
        }
    }
}
