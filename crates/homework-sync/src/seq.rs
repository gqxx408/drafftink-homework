//! # seq：单调递增序号 + 幂等判重 + 乱序缓冲
//!
//! 规格 §3：「`seq` + `since_seq` 是断线重连不丢数据的关键」——
//! 断线重连后只拉 `seq > last_seen` 的增量，天然幂等；重复 `seq` 客户端**静默丢弃**。
//!
//! ## 三个语义，一个结构搞定
//!
//! | 情况 | 处理 |
//! |---|---|
//! | `seq == applied + 1` | 立即应用，并顺手把缓冲里连续的后续一起应用 |
//! | `seq > applied + 1` | **乱序**：进缓冲，等中间的到达（规格 §11.1 `test_out_of_order_buffered`）|
//! | `seq <= applied` | **重复**：静默丢弃，不报错、不产生副作用（规格 §10「重复 seq → 幂等判重」）|
//!
//! ## 为什么用 `BTreeMap` 而不是 `Vec`
//!
//! 需要「按 seq 升序取出连续的一段」，`BTreeMap` 的 `range` 天生有序，
//! 且缓冲通常很小（只装乱序缺口），没必要上 `HashMap` + 排序。

use std::collections::BTreeMap;

use crate::protocol::SyncEvent;

/// 乱序/重复的处置结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferResult {
    /// 已应用（`seq == applied + 1`，或补齐缺口后顺带应用）。
    Applied,
    /// 乱序，已进缓冲等中间的到达。
    Buffered,
    /// 重复（`seq <= applied`），静默丢弃。
    Duplicate,
}

/// seq 追踪器。
///
/// `applied` 是「已**连续**应用到的最大 seq」——刻意不用「见过的最大 seq」：
/// 后者会把乱序缺口掩盖掉，导致 `since_seq` 跨过一个没拿到的空洞，数据永久丢失。
#[derive(Debug, Default)]
pub struct SeqTracker {
    /// 已连续应用到的 seq。`0` = 还没应用任何事件。
    applied: u64,
    /// 乱序缓冲：`seq -> event`，只装 `seq > applied + 1` 的。
    buffer: BTreeMap<u64, SyncEvent>,
    /// 已应用条数（测试断言 / 监控用）。
    applied_count: u64,
    /// 静默丢弃的重复条数（观测「对端是否在重放」）。
    duplicate_count: u64,
}

impl SeqTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注入「已连续应用到 `seq`」（测试 / 客户端冷启带历史基线用）。
    ///
    /// 落库层已存有 `seq > 0` 的历史时，客户端启动后应先 `seed(applied_seq)`，
    /// 否则首次 `SyncReq.since_seq` 会是 `0`，把整份历史再拉一遍
    /// （虽幂等不丢数据，但浪费带宽）。`applied_count` 不清零——它统计的是
    /// 「本次会话应用了多少」，基线不计入。
    pub fn seed(&mut self, seq: u64) {
        self.applied = seq;
        // 低于基线的缓冲项直接清掉（它们已不可达）
        self.buffer.retain(|&k, _| k > seq + 1);
    }

    /// 已连续应用到的 seq —— `SyncReq.since_seq` 就取它。
    pub fn applied_seq(&self) -> u64 {
        self.applied
    }

    /// 已应用条数。
    pub fn applied_count(&self) -> u64 {
        self.applied_count
    }

    /// 静默丢弃的重复条数。
    pub fn duplicate_count(&self) -> u64 {
        self.duplicate_count
    }

    /// 缓冲里还压着多少条乱序事件（>0 说明有缺口没补上）。
    pub fn buffered_len(&self) -> usize {
        self.buffer.len()
    }

    /// 喂入一个事件。
    ///
    /// 返回值只说明**这一个**事件的去向；补齐缺口时被顺带应用的后续事件
    /// 计入 `applied_count`，不单独返回（调用方要的是「现在能安全提交到哪」）。
    pub fn offer(&mut self, ev: SyncEvent) -> OfferResult {
        let seq = ev.seq;

        // ── 首个事件：无先验知识，直接作为基线 ──
        //
        // 规格 §11.1 的 `test_duplicate_seq_ignored` 先喂 `seq=100` 也期望
        // `Applied`：客户端刚连上时并不知道服务端 seq 从几开始（可能是全新
        // 同步，也可能是接了条被裁剪过的历史），所以第一条无论 seq 是多少都
        // 收下当基线，之后才按 applied+1 严格判。
        if self.applied_count == 0 {
            self.applied = seq;
            self.applied_count += 1;
            return OfferResult::Applied;
        }

        if seq <= self.applied {
            // 重复：静默丢弃。规格 §10 明确「不报错」。
            self.duplicate_count += 1;
            return OfferResult::Duplicate;
        }
        if seq > self.applied + 1 {
            // 乱序：进缓冲等中间缺口
            self.buffer.insert(seq, ev);
            return OfferResult::Buffered;
        }
        // seq == applied + 1：直接应用，然后把缓冲里连续的也一起应用
        self.applied = seq;
        self.applied_count += 1;
        while let Some((&next, _)) = self.buffer.iter().next() {
            if next == self.applied + 1 {
                self.buffer.remove(&next);
                self.applied = next;
                self.applied_count += 1;
            } else {
                break;
            }
        }
        OfferResult::Applied
    }

    /// 缓冲里**最早**的缺口 seq（`applied + 1`）。
    ///
    /// 用于诊断：非空缓冲且 `gap_seq()` 一直不变，说明对端漏发，应告警。
    pub fn gap_seq(&self) -> u64 {
        self.applied + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{EventPayload, SyncEvent};
    use hub_p2p_types::SignedEvent;

    fn ev(seq: u64) -> SyncEvent {
        let kp = libp2p_identity::Keypair::generate_ed25519();
        SyncEvent {
            seq,
            teacher_id: 1,
            event: SignedEvent::new(
                EventPayload::Missing {
                    student_id: "20260101".into(),
                    assignment_id: "1".into(),
                    subject: "数学".into(),
                    work_type: Some("quiz".into()),
                },
                &kp,
            )
            .expect("签名应成功"),
        }
    }

    #[test]
    fn duplicate_seq_ignored() {
        let mut sm = SeqTracker::new();
        assert_eq!(sm.offer(ev(100)), OfferResult::Applied);
        assert_eq!(sm.offer(ev(100)), OfferResult::Duplicate);
        assert_eq!(sm.applied_count(), 1, "重复不得计入应用数");
        assert_eq!(sm.duplicate_count(), 1);
        assert_eq!(sm.applied_seq(), 100);
    }

    #[test]
    fn out_of_order_buffered_then_applied_together() {
        let mut sm = SeqTracker::new();
        // 先建立基线 100（客户端连上时不知道服务端从几开始，第一条直接收下）
        assert_eq!(sm.offer(ev(100)), OfferResult::Applied);
        assert_eq!(sm.offer(ev(101)), OfferResult::Applied);
        // 103 先于 102 → 缓存
        assert_eq!(sm.offer(ev(103)), OfferResult::Buffered);
        assert_eq!(sm.buffered_len(), 1, "103 应被缓存");
        assert_eq!(sm.applied_seq(), 101, "applied 不得跳过缺口");
        // 104 也缓存
        assert_eq!(sm.offer(ev(104)), OfferResult::Buffered);
        assert_eq!(sm.buffered_len(), 2);
        // 102 到达 → 102/103/104 一起应用
        assert_eq!(sm.offer(ev(102)), OfferResult::Applied);
        assert_eq!(sm.buffered_len(), 0, "缓冲应被清空");
        assert_eq!(sm.applied_seq(), 104);
        assert_eq!(sm.applied_count(), 5, "100+101+102+103+104 共 5 条");
    }

    #[test]
    fn gap_stays_open_until_filled() {
        let mut sm = SeqTracker::new();
        sm.offer(ev(1));
        sm.offer(ev(3));
        sm.offer(ev(4));
        assert_eq!(sm.applied_seq(), 1, "缺口 2 没到，不能推进");
        assert_eq!(sm.buffered_len(), 2);
        assert_eq!(sm.gap_seq(), 2, "缺口 seq 应可诊断");
        sm.offer(ev(2));
        assert_eq!(sm.applied_seq(), 4, "补齐后一次推到 4");
        assert_eq!(sm.buffered_len(), 0);
    }

    #[test]
    fn first_event_any_seq_becomes_baseline() {
        // 客户端刚连上时不知道服务端 seq 从几开始（全新库？被裁剪过的历史？），
        // 所以第一条无论 seq 是多少都收下当基线——规格 §11.1 的
        // test_duplicate_seq_ignored 就是先喂 seq=100 也期望 Applied。
        let mut sm = SeqTracker::new();
        assert_eq!(sm.offer(ev(100)), OfferResult::Applied);
        assert_eq!(sm.applied_seq(), 100);
        // 基线之后恢复严格判定：101 连续 → 应用
        assert_eq!(sm.offer(ev(101)), OfferResult::Applied);
        assert_eq!(sm.applied_seq(), 101);
    }

    #[test]
    fn since_seq_is_applied_seq() {
        let mut sm = SeqTracker::new();
        sm.offer(ev(1));
        sm.offer(ev(2));
        assert_eq!(sm.applied_seq(), 2, "SyncReq.since_seq 取 applied");
    }

    #[test]
    fn large_gap_does_not_explode() {
        // 故障注入：对端从 1 跳到 10000，中间全缺
        let mut sm = SeqTracker::new();
        sm.offer(ev(1));
        assert_eq!(sm.offer(ev(10000)), OfferResult::Buffered);
        assert_eq!(sm.buffered_len(), 1, "只缓存一条，不预分配中间空洞");
        assert_eq!(sm.applied_seq(), 1);
    }
}
