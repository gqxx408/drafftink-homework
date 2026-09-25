//! # hw-tracker（库目标）
//!
//! 作业统计系统的全部模块在这里对外可见，供两个使用方共用：
//! - `src/main.rs`：GUI 入口（薄壳，只做启动编排）；
//! - `tests/`：集成测试（P2P 双节点联调要能起两套 hw.db/hub.db，必须能拿到 crate 内部件）。

pub mod app;
pub mod commands;
pub mod config;
pub mod db;
pub mod hub;
pub mod p2p;
pub mod report;
pub mod ui;
