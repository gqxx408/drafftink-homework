//! 登录限流：进程内、按 (IP, 用户名) 的滑动窗口失败计数。
//!
//! 防御密码爆破：同一键在窗口内失败的登录次数达到上限后，后续请求直接以 `429 Too Many
//! Requests` 拒绝，不再执行昂贵的密码校验。仅统计**失败**，正常登录不会把用户锁死。
//!
//! 纯内存实现、每个 `AppState` 独立，跨节点不共享（本套件单机部署即可覆盖主要风险）。

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DEFAULT_MAX_FAILURES: usize = 5;
const DEFAULT_WINDOW: Duration = Duration::from_secs(60);

/// 按 `(ip, username)` 维度的滑动窗口限流器。
#[derive(Default)]
pub struct LoginLimiter {
    inner: Mutex<HashMap<String, VecDeque<Instant>>>,
    max_failures: usize,
    window: Duration,
}

impl LoginLimiter {
    /// 带默认阈值（60s 内 5 次失败）的限流器。
    pub fn new() -> Self {
        Self::with_config(DEFAULT_MAX_FAILURES, DEFAULT_WINDOW)
    }

    /// 可配置阈值/窗口的限流器（测试可收紧窗口或调大阈值）。
    pub fn with_config(max_failures: usize, window: Duration) -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            max_failures,
            window,
        }
    }

    /// 当前是否应拒绝该键的请求：窗口内失败次数已达上限。
    pub fn is_blocked(&self, key: &str) -> bool {
        let mut inner = self.inner.lock().expect("limiter lock");
        let cutoff = Instant::now() - self.window;
        let deq = inner.entry(key.to_string()).or_default();
        deq.retain(|t| *t > cutoff);
        deq.len() >= self.max_failures
    }

    /// 记录一次失败的登录尝试（用于后续拒绝）。
    pub fn record_failure(&self, key: &str) {
        let mut inner = self.inner.lock().expect("limiter lock");
        let cutoff = Instant::now() - self.window;
        let deq = inner.entry(key.to_string()).or_default();
        deq.retain(|t| *t > cutoff);
        deq.push_back(Instant::now());
    }
}