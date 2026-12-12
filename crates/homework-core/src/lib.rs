//! # homework-core
//!
//! 校本作业统计系统的 **UI 无关内核**。egui 桌面端（`apps/desktop`）、
//! Tauri/Vue 桌面端（`apps/desktop-tauri`）以及未来的移动端共用同一份逻辑。
//!
//! ## 硬约束（违反即破坏跨端复用）
//! - 本 crate **不得引入任何 GUI 依赖**（egui / eframe / rfd / arboard / qrcode…）。
//!   需要文件选择、剪贴板、二维码渲染等能力时，由 UI 层负责，只把结果（路径 /
//!   字节 / 字符串）传进来。
//! - 预警判定**唯一**走 `hub_core::warning_model`，不得在本 crate 新增第二套阈值。
//! - 学生 ID 一律用 `hub_student_id(class_id, student_number)` 复合键，**禁止裸学号**。
//! - 同步到中枢的事件必须带 `exam_type`（见 `commands::HubSyncItem`）。
//!
//! ## 模块
//! - `db`：SQLite 连接、迁移、dirty_matrix、增删改查。
//! - `hub`：P2P 同步、预警获取、事件签名、integration。
//! - `p2p`：libp2p 节点（gossipsub + Ed25519 + mDNS/扫描发现）。
//! - `report`：学期末总评 PDF 的**数据准备与渲染**（纯 printpdf，无 GUI）。
//! - `config`：模式配置（含 `GradeThresholds`）。
//! - `commands`：UI 无关、可测试的对外 API（`DbCommand`/`HubCommand` 通道类型 +
//!   供 Tauri 薄封装直接调用的函数式 facade）。

pub mod backup;
pub mod commands;
pub mod config;
pub mod db;
/// `GradeStore` 的 sqlx driver：成绩单读路径从具体存储解耦的本地实现
pub mod grade_store;
pub mod hub;
pub mod mistake;
pub mod p2p;
pub mod report;
pub mod subject;
