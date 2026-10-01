//! # hw-tracker（库目标）
//!
//! 作业统计系统的全部模块在这里对外可见，供两个使用方共用：
//! - `src/main.rs`：GUI 入口（薄壳，只做启动编排）；
//! - `tests/`：集成测试（P2P 双节点联调要能起两套 hw.db/hub.db，必须能拿到 crate 内部件）。

pub mod app;
pub mod ui;

// 阶段 0（egui → Vue3/Tauri 迁移）：UI 无关内核已抽到 `homework-core`。
// 这里只做兼容重导出，保证 `app.rs` / `ui/` 里所有 `crate::db` `crate::commands`
// 等引用零改动继续可用——egui 端功能完全不变。
pub use homework_core::{commands, config, db, hub, p2p, report};
