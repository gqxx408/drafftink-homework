//! # homework-harmony-napi —— 鸿蒙 NEXT（ArkTS）的 NAPI 绑定层
//!
//! 职责**只有三件**（与 `android-uniffi` 一致）：
//!
//! 1. **翻译**：Rust 内部类型 ↔ NAPI 可导出的 DTO（见 [`types`]）。
//! 2. **调度**：把命令派到单例 tokio runtime，暴露 `JobId` 与订阅。
//! 3. **兜底**：不让 panic 穿过 FFI 边界。
//!
//! ## 它**不**做什么
//!
//! - **不含判定逻辑**。预警判定只有一份，在 `homework_domain::decide_class`。
//!   在这里写第二份 = 双判定源，两端预警等级会分叉（§8 最高优先级）。
//! - **不直接写 SQL**。读写都经 `SnapshotRepository` 端口。
//! - **不让 ports 依赖 napi**。`homework-ports` 必须保持 FFI 框架无关，
//!   所以镜像类型与转换全部留在本 crate——这正是「bridge」该干的事。
//!
//! ## 与 uniffi 的区别
//!
//! uniffi 需要 `uniffi::setup_scaffolding!()` 生成元数据；NAPI **不需要**
//! 这个宏——`#[napi]` proc-macro + `build.rs` 里的 `napi_build_ohos::setup()`
//! 负责生成 `libhomework.so` 与 `index.d.ts`。所以本文件没有 scaffolding 调用。
//!
//! ## 模块
//!
//! - [`types`]：NAPI 镜像类型 + 与端口层的 `From` 转换
//! - [`core`]：HomeworkCore 门面（创建/启停/命令/取消/4 个只读查询/订阅/释放）

mod core;
pub mod types;

/// 鸿蒙门面（NAPI 导出）。
pub use core::HomeworkCore;
/// 镜像 DTO 与错误（ArkTS 侧构造配置/命令、解析预警/事件/概览/作业/学生用）。
pub use types::{
    AlertCursor, AlertDto, AlertPage, AssignmentCursor, AssignmentInput, AssignmentPage,
    AssignmentSummary, ClassOverview, Command, CoreConfig, CoreError, CoreEvent, EventKind, JobId,
    Record, StudentHistory, StudentRecord, SubmissionDelta, SubmissionDetail, SubmissionInput,
    SubmissionStatus, WorkType,
};
