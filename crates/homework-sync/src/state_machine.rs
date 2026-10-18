//! # 客户端重连状态机
//!
//! 规格 §4 的实现。核心是两件事：
//!
//! 1. **断线判定不靠 `is_connected()`** —— 规格 §4.2 特别警告：TCP 上
//!    `is_connected()` 基本是谎言（僵尸连接读写都不报错但数据不通）。
//!    本模块只暴露「心跳 Ack 超时」这类**可观测事件**，由调用方喂进来。
//! 2. **致命错误不重试** —— 认证失败 / 协议版本不匹配 / 签名错误 → `Fatal`，
//!    不再重连，直接提示用户重新配对（规格 §4.1、§10）。
//!
//! ## 为什么退避要拆成纯函数
//!
//! 规格的 `backoff()` 带 `jitter(±25%)`。若把随机数藏在函数内部，单测就只能
//! 断言「落在某个区间」，无法精确验证曲线。所以这里把随机性提成参数
//! `rand01 ∈ [0,1)`：`backoff(attempt, rand01)` 是**纯函数**，给定同样的
//! (attempt, rand01) 必然得到同样的时长，测试可以逐档精确断言。

use std::time::Duration;

/// 单帧/握手的默认超时由调用方定；这里只放同步语义相关的常量。
/// 心跳周期建议 20~30s（NAT 超时通常 60~120s，必须比它短，规格 §4.1）。
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(25);
/// 心跳 Ack 超时：超过它就判定断线（**不用 `is_connected()`**）。
pub const HEARTBEAT_ACK_TIMEOUT: Duration = Duration::from_secs(10);
/// 握手超时（规格 §5：10s，防半开连接占资源）。
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// 退避基数与封顶（规格 §4.1）。
const BACKOFF_BASE: Duration = Duration::from_secs(1);
const BACKOFF_CAP: Duration = Duration::from_secs(30);

/// 连接状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnState {
    /// 未连接（启动态 / 主动停止后）。
    Disconnected,
    /// 正在建连。
    Connecting,
    /// 已建连，正在握手 + 认证。
    Handshake,
    /// 已连接，可拉取/推送。
    Connected,
    /// 正在拉取增量。
    Syncing,
    /// 连接断了，等待退避后重连。
    Reconnecting,
    /// 致命错误：不重试，提示用户（携带原因）。
    Fatal(String),
}

impl ConnState {
    /// 是否处于「活着」的状态（Connected / Syncing）。
    pub fn is_alive(&self) -> bool {
        matches!(self, ConnState::Connected | ConnState::Syncing)
    }

    /// 是否应当继续重连（Fatal 与 Disconnected 都不该自动重连）。
    pub fn should_retry(&self) -> bool {
        !matches!(self, ConnState::Fatal(_) | ConnState::Disconnected)
    }
}

/// 喂给状态机的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ev {
    /// 开始连接（前台进入 / 用户点「连接」）。
    StartConnect,
    /// TCP 建连成功（还未认证）。
    ConnectOk,
    /// 建连失败（对端不在 / 拒绝 / 超时）——可重试。
    ConnectFailed,
    /// 握手 + 认证通过。
    HandshakeOk,
    /// 认证失败（未配对 / 签名错 / token 失效）——**致命，不重试**。
    AuthFailed(String),
    /// 协议版本不匹配 —— **致命，不重试**（规格 §10）。
    ProtocolMismatch,
    /// 发出 SyncReq。
    SyncStarted,
    /// 收到 SyncResp 并应用完。
    SyncDone,
    /// 心跳 Ack 超时 —— 判定断线（规格 §4.2 的正解）。
    HeartbeatAckTimeout,
    /// 读写报错 / 对端关闭 —— 可重试。
    TransportError,
    /// 主动断开（App 进后台 / 用户点「断开」）。
    Stop,
}

/// 客户端重连状态机。
#[derive(Debug)]
pub struct ClientStateMachine {
    state: ConnState,
    /// 连续重连次数（退避档位用）。成功后归零。
    attempt: u32,
    /// 已连续应用到的 seq（`SyncReq.since_seq` 取它）。
    last_seen_seq: u64,
    /// 进入当前状态的次数（观测用）。
    transitions: u64,
}

impl Default for ClientStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientStateMachine {
    pub fn new() -> Self {
        Self {
            state: ConnState::Disconnected,
            attempt: 0,
            last_seen_seq: 0,
            transitions: 0,
        }
    }

    pub fn state(&self) -> &ConnState {
        &self.state
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// `SyncReq.since_seq`。
    pub fn since_seq(&self) -> u64 {
        self.last_seen_seq
    }

    /// 记录「已应用到的 seq」（由调用方在应用完 SyncResp 后调用）。
    pub fn observe_seq(&mut self, seq: u64) {
        if seq > self.last_seen_seq {
            self.last_seen_seq = seq;
        }
    }

    /// 状态迁移次数（测试/监控用）。
    pub fn transitions(&self) -> u64 {
        self.transitions
    }

    /// 处理一个事件，返回迁移后的状态。
    pub fn on_event(&mut self, ev: Ev) -> &ConnState {
        let next = match (&self.state, ev) {
            // ── 未连接 → 建连 ──
            (ConnState::Disconnected, Ev::StartConnect) => ConnState::Connecting,

            // ── 建连成功 → 握手 ──
            (ConnState::Connecting, Ev::ConnectOk) => ConnState::Handshake,
            // 建连失败 → 退避后重连
            (ConnState::Connecting, Ev::ConnectFailed) => {
                self.attempt += 1;
                ConnState::Reconnecting
            }
            // 握手中就断了/出错 → 同样退避
            (ConnState::Handshake, Ev::TransportError) => {
                self.attempt += 1;
                ConnState::Reconnecting
            }

            // ── 认证通过 → 已连接（清零重连计数） ──
            (ConnState::Handshake, Ev::HandshakeOk) => {
                self.attempt = 0;
                ConnState::Connected
            }
            // 认证失败 → 致命，不重试
            (ConnState::Handshake, Ev::AuthFailed(reason)) => {
                ConnState::Fatal(format!("认证失败：{reason}"))
            }
            // 协议版本不匹配 → 致命，不重试
            (ConnState::Handshake, Ev::ProtocolMismatch) => {
                ConnState::Fatal("协议版本不匹配，请升级两端到同一版本".into())
            }

            // ── 已连接：拉取 / 心跳 / 断线 ──
            (ConnState::Connected, Ev::SyncStarted) => ConnState::Syncing,
            (ConnState::Syncing, Ev::SyncDone) => ConnState::Connected,
            // 心跳 Ack 超时或传输错误 → 重连（不用 is_connected()）
            (ConnState::Connected, Ev::HeartbeatAckTimeout)
            | (ConnState::Syncing, Ev::HeartbeatAckTimeout) => {
                self.attempt += 1;
                ConnState::Reconnecting
            }
            (ConnState::Connected, Ev::TransportError) | (ConnState::Syncing, Ev::TransportError) => {
                self.attempt += 1;
                ConnState::Reconnecting
            }

            // ── 重连：退避到点后由调用方再次 StartConnect ──
            (ConnState::Reconnecting, Ev::StartConnect) => ConnState::Connecting,

            // ── 主动停止 ──
            (_, Ev::Stop) => {
                self.attempt = 0;
                ConnState::Disconnected
            }

            // 其它组合：不迁移（幂等，避免意外跳转）
            _ => self.state.clone(),
        };
        if next != self.state {
            self.state = next;
            self.transitions += 1;
        }
        &self.state
    }
}

/// 退避时长（**纯函数**，`rand01` 由调用方注入 `[0,1)` 的随机数）。
///
/// 曲线：attempt 0→1s，1→2s，2→4s，3→8s，4→16s，≥5→30s 封顶。
/// 每档再叠加 `±25%` 的 jitter（防惊群：多台手机同时掉线不会同秒重连）。
pub fn backoff(attempt: u32, rand01: f64) -> Duration {
    let base = backoff_base(attempt);
    apply_jitter(base, rand01)
}

/// 退避基数（不含 jitter）——单测直接断言这条曲线。
///
/// 曲线：`1s → 2s → 4s → 8s → 16s → 30s(封顶)`。
///
/// ⚠️ 规格 §4.1 的注释写「1s / 2s / 4s / 8s / 16s → 30s 封顶」，但它给的公式
/// `base * 2u32.pow(attempt.min(4))` 最大只到 16s，**永远撞不到 30s 封顶**——
/// 规格自身的公式与注释矛盾。这里按**注释意图**实现（16s 之后再翻倍到 32s，
/// 被 30s 截断），因为封顶值才是「避免重连风暴」的关键。
///
/// ⚠️ 用 `checked_mul` 逐次翻倍而非 `1u32 << attempt`：后者在 attempt ≥ 32 时
/// 会 shift overflow（debug 下直接 panic），而故障场景下 attempt 可能很大。
pub fn backoff_base(attempt: u32) -> Duration {
    let doubled = (0..attempt)
        .try_fold(BACKOFF_BASE, |acc, _| acc.checked_mul(2))
        .unwrap_or(BACKOFF_CAP);
    doubled.min(BACKOFF_CAP)
}

/// 在 `d` 上叠加 `±25%` 的 jitter。
///
/// `rand01 = 0.0` → 下限 `0.75d`；`0.5` → 原值；`1.0` → 上限 `1.25d`。
/// 纯函数：同样输入必然同样输出，测试可精确断言。
pub fn apply_jitter(d: Duration, rand01: f64) -> Duration {
    // 夹紧到 [0,1)，防止调用方传飞
    let r = rand01.clamp(0.0, 1.0);
    // r ∈ [0,1) → 系数 ∈ [0.75, 1.25)
    let factor = 0.75 + 0.5 * r;
    Duration::from_secs_f64(d.as_secs_f64() * factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_reaches_connected() {
        let mut sm = ClientStateMachine::new();
        assert_eq!(sm.state(), &ConnState::Disconnected);
        sm.on_event(Ev::StartConnect);
        assert_eq!(sm.state(), &ConnState::Connecting);
        sm.on_event(Ev::ConnectOk);
        assert_eq!(sm.state(), &ConnState::Handshake);
        sm.on_event(Ev::HandshakeOk);
        assert_eq!(sm.state(), &ConnState::Connected);
        assert!(sm.state().is_alive());
        assert_eq!(sm.attempt(), 0, "连接成功后重连计数应清零");
    }

    #[test]
    fn auth_failure_is_fatal_no_retry() {
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::AuthFailed("未配对设备".into()));
        assert!(
            matches!(sm.state(), ConnState::Fatal(_)),
            "认证失败必须进 Fatal，实际 {:?}",
            sm.state()
        );
        assert!(!sm.state().should_retry(), "Fatal 不得重试");

        // 再喂 StartConnect 也不该离开 Fatal
        sm.on_event(Ev::StartConnect);
        assert!(
            matches!(sm.state(), ConnState::Fatal(_)),
            "Fatal 后不得被 StartConnect 唤醒，实际 {:?}",
            sm.state()
        );
    }

    #[test]
    fn protocol_mismatch_is_fatal() {
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::ProtocolMismatch);
        assert!(matches!(sm.state(), ConnState::Fatal(_)));
        assert!(!sm.state().should_retry());
    }

    #[test]
    fn connect_failure_backs_off_then_reconnects() {
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectFailed);
        assert_eq!(sm.state(), &ConnState::Reconnecting);
        assert_eq!(sm.attempt(), 1);
        // 退避到点，调用方再次发起
        sm.on_event(Ev::StartConnect);
        assert_eq!(sm.state(), &ConnState::Connecting);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::HandshakeOk);
        assert_eq!(sm.state(), &ConnState::Connected);
        assert_eq!(sm.attempt(), 0, "成功后清零");
    }

    #[test]
    fn heartbeat_ack_timeout_reconnects() {
        // 规格 §4.2 的正解：靠 Ack 超时判定，不靠 is_connected()
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::HandshakeOk);
        sm.on_event(Ev::HeartbeatAckTimeout);
        assert_eq!(sm.state(), &ConnState::Reconnecting);
        assert_eq!(sm.attempt(), 1);
    }

    #[test]
    fn syncing_timeout_also_reconnects() {
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::HandshakeOk);
        sm.on_event(Ev::SyncStarted);
        assert_eq!(sm.state(), &ConnState::Syncing);
        sm.on_event(Ev::HeartbeatAckTimeout);
        assert_eq!(sm.state(), &ConnState::Reconnecting);
    }

    #[test]
    fn sync_roundtrip_returns_to_connected() {
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::HandshakeOk);
        sm.on_event(Ev::SyncStarted);
        sm.on_event(Ev::SyncDone);
        assert_eq!(sm.state(), &ConnState::Connected);
    }

    #[test]
    fn stop_resets_attempt() {
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectFailed);
        assert_eq!(sm.attempt(), 1);
        sm.on_event(Ev::Stop);
        assert_eq!(sm.state(), &ConnState::Disconnected);
        assert_eq!(sm.attempt(), 0);
        assert!(!sm.state().should_retry(), "Disconnected 不自动重连");
    }

    #[test]
    fn unknown_transition_is_noop() {
        // Connected 状态收到 ConnectOk（不该发生）→ 不迁移
        let mut sm = ClientStateMachine::new();
        sm.on_event(Ev::StartConnect);
        sm.on_event(Ev::ConnectOk);
        sm.on_event(Ev::HandshakeOk);
        let t = sm.transitions();
        sm.on_event(Ev::ConnectOk);
        assert_eq!(sm.state(), &ConnState::Connected, "意外事件不得改状态");
        assert_eq!(sm.transitions(), t, "也不得计入迁移");
    }

    // ── 退避曲线（纯函数，逐档精确断言） ──

    #[test]
    fn backoff_curve_doubles_then_caps() {
        assert_eq!(backoff_base(0), Duration::from_secs(1));
        assert_eq!(backoff_base(1), Duration::from_secs(2));
        assert_eq!(backoff_base(2), Duration::from_secs(4));
        assert_eq!(backoff_base(3), Duration::from_secs(8));
        assert_eq!(backoff_base(4), Duration::from_secs(16));
        // 16s 之后再翻倍是 32s，被 30s 封顶截断（规格注释的「→ 30s 封顶」）
        assert_eq!(backoff_base(5), Duration::from_secs(30), "≥5 档封顶");
        assert_eq!(backoff_base(100), Duration::from_secs(30), "超大 attempt 不溢出");
        assert_eq!(backoff_base(u32::MAX), Duration::from_secs(30), "u32::MAX 也不 panic");
    }

    #[test]
    fn jitter_bounds_are_plus_minus_25_percent() {
        let d = Duration::from_secs(8);
        assert_eq!(apply_jitter(d, 0.0), Duration::from_secs_f64(6.0), "下限 0.75x");
        assert!((apply_jitter(d, 0.5) - d).as_millis() < 5, "中值≈原值");
        let hi = apply_jitter(d, 0.999);
        assert!(hi > d && hi < Duration::from_secs_f64(10.0), "上限约 1.25x，实际 {hi:?}");
    }

    #[test]
    fn backoff_is_pure_same_input_same_output() {
        // 纯函数性：同样 (attempt, rand01) 必须得到完全相同的时长
        for attempt in [0u32, 1, 3, 7] {
            for rand in [0.0f64, 0.25, 0.5, 0.75, 0.999] {
                assert_eq!(backoff(attempt, rand), backoff(attempt, rand));
            }
        }
    }

    #[test]
    fn backoff_jitter_spreads_thundering_herd() {
        // 同一 attempt 下不同 rand01 应产生不同时长（否则 jitter 没起作用）
        let a = backoff(3, 0.0);
        let b = backoff(3, 0.9);
        assert_ne!(a, b, "jitter 必须让同时掉线的设备错开重连");
    }

    #[test]
    fn heartbeat_constants_are_shorter_than_nat_timeout() {
        // 规格 §4.1：心跳必须比 NAT 超时（通常 60~120s）短
        assert!(HEARTBEAT_INTERVAL < Duration::from_secs(60));
        assert!(HEARTBEAT_ACK_TIMEOUT < HEARTBEAT_INTERVAL, "Ack 超时必须小于心跳周期");
    }
}
