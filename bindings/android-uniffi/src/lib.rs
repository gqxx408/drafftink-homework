//! # android-uniffi —— Android/Kotlin 的 FFI 绑定层
//!
//! 这是提示词 §4「统一门面」的 Android 侧实现。职责**只有三件**：
//!
//! 1. **翻译**：Rust 内部类型 ↔ UniFFI 可导出的 DTO（见 [`types`]）。
//! 2. **调度**：把命令派到单例 tokio runtime，暴露 `JobId` 与订阅。
//! 3. **兜底**：不让 panic 穿过 FFI 边界。
//!
//! ## 它**不**做什么（这比「做什么」更重要）
//!
//! - **不含判定逻辑**。预警判定只有一份，在 `homework_domain::decide_class`。
//!   在这里写第二份= 双判定源，两端预警等级会分叉。
//! - **不直接写 SQL**。读写都经`SnapshotRepository` 端口。
//! - **不让 ports 依赖 uniffi**。`homework-ports` 必须保持 FFI 框架无关
//!   （提示词 §8：core 依赖树不含 android/jni/napi/ohos），
//!   所以镜像类型与转换全部留在本 crate——这正是「bridge」该干的事。
//!
//! ## 模块
//!
//! - [`types`]：UniFFI 镜像类型 + 与端口层的 `From` 转换
//! - [`core`]：Core 门面（七方法）

mod core;
pub mod types;

/// 核心事件回调。
///
/// 提示词 §4：`callback_interface`，Kotlin 侧实现它并 `subscribe`。
/// 回调在**专用的 core 线程**上被调用，不是 UI 线程——
/// Kotlin 侧必须自己切回主线程（生成的绑定不会替你做）。
///
/// ⚠️ uniffi 0.32 的 `callback_interface` 只为 **`Box<dyn Trait>`**
/// 生成 `Lift` 实现（我查了 `uniffi_macros-0.32.0/src/export/
/// callback_interface.rs` 的 `ffi_converter_callback_interface_impl`：
/// `let box_dyn_trait = Box<dyn Trait>`）。
/// 写`Arc<dyn Trait>` 会报 `FfiConverterArc` 未实现。
/// 所以 `subscribe` 的参数是 `Box`，内部再 `Arc::new` 转成共享句柄。
#[uniffi::export(callback_interface)]
pub trait CoreEventCallback: Send + Sync {
    /// 状态变化。
    fn on_event(&self, event: CoreEvent);
    /// 错误（与 `on_event` 的 `Error` 事件**不重复**：这里只走严重错误）。
    fn on_error(&self, error: CoreError);
}


pub use core::{create_core, Core};
// `CoreEventCallback` **不**在这里导出：它定义在本文件（crate 根），
// 见上方说明——放子模块会让 uniffi 元数据的 module_path 变成
// `homework_android_uniffi::types`，bindgen 报 Unknown namespace。
pub use types::{
    AlertCursor, AlertDto, AlertPage, AssignmentInput, Command, CoreConfig, CoreError,
    CoreEvent, EventKind, JobId, Record, SubmissionDelta, SubmissionInput,
    SubmissionStatus, SubscriptionId, WorkType,
};

// ─────────────────────── UniFFI scaffolding ───────────────────────
// `uniffi::setup_scaffolding!()` 是 **proc-macro 模式的必需项**（官方文档
// 「Procedural Macros → Build workflow」：纯 proc-macro 定义接口时必须调它）。
//
// 漏掉它会导致生成的元数据里**没有 `Namespace` 项**，而 `uniffi_bindgen`
// 的 `group_metadata`（uniffi_meta-0.32.2/src/group.rs:53）靠 Namespace 项
// 建立分组，于是报：
//     Unknown namespace for CallbackInterface(...)
//
// 那个报错完全看不出是这个宏漏了——我为此绕了很久才定位到。
//
// ⚠️ 不可与 `uniffi::include_scaffolding!()` 同时使用。
//
// 它顺带定义了 crate 根的 `UniFfiTag`（宏内部生成），
// 所以**不要**自己手写那个类型——会报 `defined multiple times`。
uniffi::setup_scaffolding!();
