//! # 全链路溯源：`trace_id`
//!
//! 每个事件/请求分配一个全局唯一的 `trace_id`，让"老师点保存 → 事件广播到节点 →
//! 落库 → 触发预警"整条链路的所有日志带着同一个 id，便于端到端排查。
//!
//! ## 跨节点继承（P2P 全链路溯源的关键）
//! 事件在节点间传递时，负载里携带 `trace_id`：**来源节点的 trace 一旦入库/广播，
//! 下游所有节点都继承同一个 id**，而不是各自新建。这样只看日志就能把"谁发出的
//! 事件、经过哪几个节点、最终在哪落地触发预警"串成一条链，而非一堆孤立的日志碎片。
//!
//! ## 两种携带机制
//! 1. **tracing span**（主要）：`#[macro_export] macro_rules! trace_span` 生成的
//!    `info_span!` 把 `trace_id/event_id/peer_id` 作为字段，span 内所有 `tracing::*`
//!    日志自动继承。宏（而非函数）保证 `module_path!()` 解析为**调用方模块**，
//!    从而被日志系统按 target 正确路由到 p2p / 业务日志文件。
//! 2. **tokio task-local**（辅助）：`CURRENT_TRACE` 在异步任务内传递，配合
//!    `current_trace_id()` 供审计日志等同步调用点取用。

use std::fmt;

use uuid::Uuid;

/// 一条溯源链的唯一标识。本质是 UUID v4 的薄封装。
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct TraceId(String);

impl TraceId {
    /// 生成一个新的随机 `trace_id`。
    pub fn new() -> Self {
        TraceId(Uuid::new_v4().to_string())
    }

    /// 原始字符串引用。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TraceId").field(&self.0).finish()
    }
}

// 当前异步任务的溯源 id。用 `CURRENT_TRACE.scope(id, fut)` 包裹一段代码即可在此作用域内生效；
// 未被显式包裹时 `current_trace_id()` 返回 `"unknown"`（不会 panic）。
// 注意：task_local! 是宏展开，`///` 文档注释会落到内部生成项上并在宏调用点报
// `unused_doc_comments`，故此处用普通 `//` 注释。
tokio::task_local! {
    pub static CURRENT_TRACE: TraceId;
}

/// 返回当前异步任务作用域内的 `trace_id`（未设置则回退 `"unknown"`）。
pub fn current_trace_id() -> String {
    CURRENT_TRACE
        .try_with(|t| t.as_str().to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

/// 从事件负载继承 `trace_id`：跨节点溯源的关键。
///
/// - 传入非空的 `payload_trace`（来源节点的 trace）→ 原样继承，串起跨节点链路；
/// - 传入 `None`/空串（该事件是本地新产生的源头）→ 新建一个 `trace_id`。
pub fn trace_from_event(payload_trace: Option<&str>) -> TraceId {
    match payload_trace {
        Some(t) if !t.trim().is_empty() => TraceId(t.trim().to_string()),
        _ => TraceId::new(),
    }
}

/// 生成一个带 `trace_id/event_id/peer_id` 字段的 `info_span!`，供事件处理全程使用。
///
/// 必须用**宏**而非普通函数：宏在调用点展开，`module_path!()` 解析为调用方模块，
/// 使生成的 span 真正属于调用方 target，从而被日志系统按 target 路由到正确的
/// 文件（P2P 事件 → p2p.log，业务处理 → hub.log），并在 p2p.log 里保留字段继承。
///
/// 用法：
/// ```ignore
/// let span = hub_core::trace_span!("event_received", &tid, &event_id, &peer_id);
/// async { /* 处理 */ }.instrument(span).await;
/// ```
#[macro_export]
macro_rules! trace_span {
    ($name:expr, $trace_id:expr, $event_id:expr, $peer_id:expr) => {{
        let __tid: &$crate::trace::TraceId = &$trace_id;
        ::tracing::info_span!(
            $name,
            trace_id = %__tid.as_str(),
            event_id = %$event_id,
            peer_id = %$peer_id,
        )
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trace_id_unique() {
        let a = TraceId::new();
        let b = TraceId::new();
        assert_ne!(a, b);
        // 且两串均非空、形状为 UUID。
        assert_eq!(a.as_str().len(), 36);
        assert_eq!(b.as_str().len(), 36);
    }

    #[test]
    fn test_trace_from_event_inherits() {
        // 传入已有 trace_id → 继承（跨节点溯源）。
        let given = TraceId::new();
        let inherited = trace_from_event(Some(given.as_str()));
        assert_eq!(inherited, given);

        // 传入空串 → 不继承，重建新的。
        let empty = trace_from_event(Some("  "));
        assert_ne!(empty, inherited);
        assert_eq!(empty.as_str().len(), 36);

        // 传 None → 新建。
        let fresh = trace_from_event(None);
        assert_ne!(fresh, empty);
        assert_eq!(fresh.as_str().len(), 36);
    }
}