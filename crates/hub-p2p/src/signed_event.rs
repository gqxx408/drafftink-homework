//! # 事件类型（向后兼容 re-export）
//!
//! `SignedEvent` / `EventPayload` 的物理定义已迁至 [`hub_p2p_types`]，本模块仅保留
//! re-export，以维持以下旧路径不破：
//!
//! - `use hub_p2p::{EventPayload, SignedEvent};`（crate 根 re-export，见 `lib.rs`）
//! - `use crate::signed_event::{EventPayload, SignedEvent};`（hub-p2p 内部）
//!
//! 新代码请直接 `use hub_p2p_types::{EventPayload, SignedEvent};`。

pub use hub_p2p_types::{EventPayload, SignedEvent};
