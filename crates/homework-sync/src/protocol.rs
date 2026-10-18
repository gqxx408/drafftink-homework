//! # 同步协议：消息枚举 + 帧编解码
//!
//! 规格（`TCP同步协议实施提示词.md` §3）的实现。**不写网络代码**——
//! 本模块只定义「线上跑什么」和「怎么切帧」，S1 用模拟 stream 测。
//!
//! ## 复用已有资产（规格 §0：不新造一套）
//!
//! - **事件体**直接用 [`hub_p2p_types::SignedEvent`] / [`hub_p2p_types::EventPayload`]：
//!   Ed25519 签名、作者身份绑定、`work_type`（= 规格说的 `exam_type`）全都在里面，
//!   所以同步协议**不需要**自己定义事件结构，也不需要依赖重量级的 `hub_p2p`——
//!   `homework-sync` 只依赖轻量的 `hub_p2p-types`（零 sqlx / 零 libp2p），保证手机端
//!   二进制不拉进 libp2p 网络栈与 sqlx / `libsqlite3-sys`。
//! - 同步层只加两个信封字段：`seq`（幂等键）与 `teacher_id`（数据隔离）。
//!
//! ## ⚠️ 与规格的一处偏差：`HubId` 不存在
//!
//! 规格写 `teacher_id: HubId`，但代码库里**没有 `HubId` 这个类型**
//! （`HubStudentId` 是*学生*复合键 `class_id + 学号索引`，不是老师 id）。
//! 现有约定是 `teacher_id: i32`（见 `homework-core` 的 `DbCommand::AddClass`）。
//! 本模块沿用 `i32`；将来若真有 `HubId`，改这一个字段即可，协议其余部分不受影响。

use bytes::{BufMut, BytesMut};
use serde::{Deserialize, Serialize};
use tokio_util::codec::{Decoder, Encoder};

pub use hub_p2p_types::{EventPayload, SignedEvent};

/// 协议版本。握手时不匹配 → **致命错误不重试**（规格 §10）。
pub const PROTOCOL_VERSION: u32 = 1;

/// 单帧最大字节数（规格 §3.1：超限直接断连并记错）。
///
/// 4MB 足够装一批事件；再大就是异常或攻击，宁可断连也不吃内存。
pub const MAX_FRAME: usize = 4 * 1024 * 1024;

/// 长度字段宽度：`u32` 大端。
const LEN_PREFIX: usize = 4;

// ───────────────────────────── 消息 ─────────────────────────────

/// 线上消息（规格 §3）。
///
/// 每个变体都是「一个来回」的原子单位；`seq` 语义见 [`crate::seq`]。
///
/// ⚠️ `SyncResp.events` 用 `Box<Vec<_>>`：不装箱的话这个变体把整个枚举撑到
/// 32 字节，而 `Ping` 只要 8 字节——`clippy::large_enum_variant` 会拦
/// （`-D warnings` 下直接失败）。装箱只多一次分配，换来所有变体都小巧。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Msg {
    /// 客户端：拉取增量。首次同步传 `0`。
    SyncReq { since_seq: u64, teacher_id: i32 },
    /// 服务端：增量事件批次 + 当前最新 seq。
    SyncResp {
        events: Box<Vec<SyncEvent>>,
        last_seq: u64,
    },
    /// 服务端：在线时主动推送单条（客户端可忽略并自行 SyncReq）。
    ///
    /// ⚠️ `event` 也装箱：`SyncEvent` 内含 `SignedEvent`（Uuid + 两个 String +
    /// 两个 Vec<u8> + payload），轻松破百字节；不装箱的话 `clippy::large_enum_variant`
    /// 会拿它和 8 字节的 `Ping` 对比而报错。
    EventPush { event: Box<SyncEvent> },
    /// 客户端：确认已消费到某 seq（服务端可据此裁剪历史）。
    Ack { seq: u64 },
    /// 心跳（双向）。
    Ping { ts: u64 },
    /// 心跳应答。
    Pong { ts: u64, echoed: u64 },

    // ── 握手 + 认证（规格 §5、§6） ──
    //
    // 规格 §3 的 Msg 枚举没列这些，但 §5 明确要求「帧编解码握手 + 认证」，
    // 所以握手也走同一套帧（而不是另开一条明文通道）。

    /// 客户端：打招呼 + 报协议版本 + 自己的公钥。
    Hello { version: u32, pubkey: Vec<u8> },
    /// 服务端：下发挑战 nonce（防重放，规格 §6 第 3 步）。
    Challenge { nonce: Vec<u8> },
    /// 客户端：对 nonce 的 Ed25519 签名。
    Auth { sig: Vec<u8> },
    /// 服务端：认证通过，附带 **服务端从配对表查出的** teacher_id。
    ///
    /// ⚠️ 这个 teacher_id **不是**客户端给的——规格 §6：「teacher_id 绝不来自
    /// 手机端传入，服务端从已认证会话取」。
    AuthOk { teacher_id: i32 },
    /// 服务端：认证失败（未配对 / 签名错 / 版本不匹配）。
    ///
    /// 未配对设备收到这个后，服务端**只接受握手、不返回任何业务数据**（规格 §6）。
    AuthFail { reason: String },
}

/// 一条带同步序号的事件。
///
/// - `seq`：服务端单调递增、全局唯一，**幂等键**（规格 §3：重复 seq 客户端静默丢弃）
/// - `teacher_id`：数据隔离。服务端只吐该老师的事件，绝不串老师
///   （规格 §5：「老师 A 的事件绝不推给老师 B」）
/// - `event`：复用 P2P 的已签名事件本体
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncEvent {
    pub seq: u64,
    pub teacher_id: i32,
    pub event: SignedEvent,
}

impl Msg {
    /// 是否是心跳类消息（不计入业务统计，也不触发 seq 推进）。
    pub fn is_heartbeat(&self) -> bool {
        matches!(self, Msg::Ping { .. } | Msg::Pong { .. })
    }

    /// 消息里携带的最大 seq（用于客户端更新 `last_seen`）。
    ///
    /// 心跳类返回 `None`——它们不承载事件。
    pub fn max_seq(&self) -> Option<u64> {
        match self {
            Msg::SyncResp { events, last_seq } => Some(
                events
                    .iter()
                    .map(|e| e.seq)
                    .chain(std::iter::once(*last_seq))
                    .max()
                    .unwrap_or(*last_seq),
            ),
            Msg::EventPush { event } => Some(event.seq),
            Msg::Ack { seq } => Some(*seq),
            _ => None,
        }
    }
}

// ───────────────────────────── 编解码错误 ─────────────────────────────

/// 编解码错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    /// 序列化失败（理论上不该发生：事件体都是可序列化类型）。
    #[error("serialize failed: {0}")]
    Serialize(String),

    /// 反序列化失败（对端发了不认识的东西 → 协议版本不匹配的常见表现）。
    #[error("deserialize failed: {0}")]
    Deserialize(String),

    /// 帧超过 [`MAX_FRAME`] —— 规格要求**直接断连**，不尝试读完。
    #[error("frame too large: {len} > {max}")]
    FrameTooLarge { len: usize, max: usize },

    /// 长度字段为 0（无意义的空帧，视为对端异常）。
    #[error("empty frame (length prefix = 0)")]
    EmptyFrame,
}

// ───────────────────────────── 纯函数（单测/故障注入用） ─────────────────────────────

/// 把一条消息编码成完整的一帧（`[u32 BE length][body]`）。
///
/// 保留这个纯函数是因为规格 §11.1 的单测就长这样：
/// `let buf = encode(&msg); let decoded = decode(&buf).unwrap();`
pub fn encode_msg(msg: &Msg) -> Result<Vec<u8>, CodecError> {
    let body =
        serde_json::to_vec(msg).map_err(|e| CodecError::Serialize(e.to_string()))?;
    if body.is_empty() {
        return Err(CodecError::EmptyFrame);
    }
    if body.len() > MAX_FRAME {
        return Err(CodecError::FrameTooLarge {
            len: body.len(),
            max: MAX_FRAME,
        });
    }
    let mut out = Vec::with_capacity(LEN_PREFIX + body.len());
    out.put_u32(body.len() as u32); // 大端
    out.put_slice(&body);
    Ok(out)
}

/// 从**完整的一帧**解码出一条消息。
///
/// ⚠️ 只接受完整帧；半包/粘包请用 [`FrameCodec`]（它内部维护跨 read 的缓冲）。
pub fn decode_msg(frame: &[u8]) -> Result<Msg, CodecError> {
    if frame.len() < LEN_PREFIX {
        return Err(CodecError::Deserialize(format!(
            "frame too short: {} < {LEN_PREFIX}",
            frame.len()
        )));
    }
    let mut len_buf = [0u8; LEN_PREFIX];
    len_buf.copy_from_slice(&frame[..LEN_PREFIX]);
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 {
        return Err(CodecError::EmptyFrame);
    }
    if len > MAX_FRAME {
        return Err(CodecError::FrameTooLarge {
            len,
            max: MAX_FRAME,
        });
    }
    let body = &frame[LEN_PREFIX..];
    if body.len() < len {
        return Err(CodecError::Deserialize(format!(
            "truncated body: {} < {len}",
            body.len()
        )));
    }
    serde_json::from_slice(&body[..len]).map_err(|e| CodecError::Deserialize(e.to_string()))
}

// ───────────────────────────── tokio codec（真实链路用） ─────────────────────────────

/// 帧编解码器：两端同一套代码（规格 §3.1）。
///
/// **断帧缓冲跨 `read` 调用保留**——这是 tokio codec 的 `BytesMut` 天然做到的：
/// 数据不够时 `decode` 返回 `Ok(None)` 且**不消费** `src`，下一次 read 到的数据
/// 会追加到同一块 buffer。禁止自己每次新建 buffer（会把半包冲掉）。
#[derive(Debug, Default, Clone, Copy)]
pub struct FrameCodec;

impl Encoder<Msg> for FrameCodec {
    type Error = std::io::Error;

    fn encode(&mut self, item: Msg, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let frame = encode_msg(&item).map_err(std::io::Error::other)?;
        dst.put_slice(&frame);
        Ok(())
    }
}

impl Decoder for FrameCodec {
    type Item = Msg;
    type Error = std::io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        // 1) 长度字段还没到齐 → 等（不消费，保留半包）
        if src.len() < LEN_PREFIX {
            return Ok(None);
        }
        let mut len_buf = [0u8; LEN_PREFIX];
        len_buf.copy_from_slice(&src[..LEN_PREFIX]);
        let len = u32::from_be_bytes(len_buf) as usize;

        // 2) 超限 → 直接报错断连（规格 §3.1），不尝试把 body 读完
        if len == 0 {
            return Err(std::io::Error::other(CodecError::EmptyFrame));
        }
        if len > MAX_FRAME {
            return Err(std::io::Error::other(CodecError::FrameTooLarge {
                len,
                max: MAX_FRAME,
            }));
        }

        // 3) body 还没到齐 → 等（同样不消费）
        if src.len() < LEN_PREFIX + len {
            return Ok(None);
        }

        // 4) 完整帧：切出来解码
        let body = src.split_to(LEN_PREFIX + len);
        let msg = serde_json::from_slice(&body[LEN_PREFIX..])
            .map_err(|e| std::io::Error::other(CodecError::Deserialize(e.to_string())))?;
        Ok(Some(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_event(seq: u64) -> SyncEvent {
        // 复用 P2P 的签名事件：真签一个，保证编解码覆盖真实结构
        let kp = libp2p_identity::Keypair::generate_ed25519();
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
        SyncEvent {
            seq,
            teacher_id: 7,
            event: ev,
        }
    }

    #[test]
    fn frame_codec_roundtrip() {
        let msgs = vec![
            Msg::SyncReq {
                since_seq: 42,
                teacher_id: 7,
            },
            Msg::SyncResp {
                events: Box::new(vec![sample_event(1), sample_event(2)]),
                last_seq: 2,
            },
            Msg::EventPush {
                event: Box::new(sample_event(3)),
            },
            Msg::Ack { seq: 3 },
            Msg::Ping { ts: 123 },
            Msg::Pong { ts: 123, echoed: 456 },
        ];
        for m in msgs {
            let buf = encode_msg(&m).expect("编码应成功");
            let back = decode_msg(&buf).expect("解码应成功");
            assert_eq!(m, back, "往返必须一致");
        }
    }

    #[test]
    fn length_prefix_is_big_endian_u32() {
        let buf = encode_msg(&Msg::Ping { ts: 1 }).unwrap();
        assert!(buf.len() > LEN_PREFIX);
        let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        assert_eq!(len, buf.len() - LEN_PREFIX, "长度字段必须等于 body 长度");
    }

    #[test]
    fn decode_rejects_truncated_frame() {
        let buf = encode_msg(&Msg::Ping { ts: 1 }).unwrap();
        // 只给前 3 字节（长度字段都没到齐）
        let err = decode_msg(&buf[..3]).unwrap_err();
        assert!(matches!(err, CodecError::Deserialize(_)), "实际 {err:?}");
    }

    #[test]
    fn decode_rejects_oversized_length_prefix() {
        // 手搓一个声称 5MB 的帧头（> MAX_FRAME）
        let mut buf = Vec::new();
        buf.put_u32((MAX_FRAME as u32) + 1);
        let err = decode_msg(&buf).unwrap_err();
        assert!(
            matches!(err, CodecError::FrameTooLarge { .. }),
            "超限必须报 FrameTooLarge，实际 {err:?}"
        );
    }

    #[test]
    fn decode_rejects_zero_length() {
        let mut buf = Vec::new();
        buf.put_u32(0u32);
        let err = decode_msg(&buf).unwrap_err();
        assert!(matches!(err, CodecError::EmptyFrame), "实际 {err:?}");
    }

    #[test]
    fn max_seq_extracts_highest() {
        let m = Msg::SyncResp {
            events: Box::new(vec![sample_event(5), sample_event(9), sample_event(7)]),
            last_seq: 9,
        };
        assert_eq!(m.max_seq(), Some(9));
        assert_eq!(Msg::Ping { ts: 1 }.max_seq(), None, "心跳不承载 seq");
    }
}
