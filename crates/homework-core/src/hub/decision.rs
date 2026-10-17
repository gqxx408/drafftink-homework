//! # 判定层已迁至 `homework-domain`
//!
//! 判定与快照合并是 **driver 无关**的领域逻辑，而本 crate 带 sqlx 依赖，
//! 于是移动端（rusqlite）根本用不上它——只能把判定再抄一份，就是「双判定源」。
//! 所以它们被抽到干净的 [`homework_domain`] crate，两个互斥 driver 共用同一份。
//!
//! 本模块只做 re-export，让现有调用方（`local_engine` / tests）不必改。
//! ⚠️ **新代码请直接依赖 `homework-domain`**，不要在这里加判定逻辑——
//! 加在这里等于又造一份移动端用不了的实现。

pub use homework_domain::{ClassDecision, Thresholds, decide_class};
