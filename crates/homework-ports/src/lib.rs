//! # homework-ports
//!
//! 平台无关的**端口**（trait 定义）与**跨 FFI 稳定 DTO**。
//! 这是「一份内核、两套桥接」架构的中间层：Android 走 UniFFI、鸿蒙走 napi-ohos，
//! 两端共用本 crate 的同一份 trait 与同一份 DTO，只有 `bindings/` 下的薄适配层不同。
//!
//! ## 分层红线（违反即破坏跨端复用）
//! - 本 crate **不得**依赖 `android` / `jni` / `napi` / `napi-derive-ohos` / `ohos`。
//!   任何一端的 FFI 框架进来，另一端就再也编不过——这正是提示词 §0 要避免的
//!   「同一 `.so` 混用两套 FFI 体系」的前置条件。
//! - 本 crate **不得**做 I/O：不连数据库、不读文件、不开网络、不取墙上时钟。
//!   需要这些能力时由调用方注入 `Arc<dyn Trait + Send + Sync>`。
//! - 本 crate **不得** panic 穿越 FFI 边界：所有会失败的入口返回 [`CoreError`]。
//!
//! ## 为什么端口层是「预警双判定源」的结构性防线
//!
//! 判定流程是三段：**读快照（I/O）→ 判定（纯计算）→ 回写（I/O）**。
//! 只有中间那段是领域逻辑，两端必须共用；两端各自写一份判定就是「双判定源」，
//! 而双判定源是本项目历史上真实出现过的故障（见 `homework-core` 的
//! `normalized_percentage` 对拍单测）。本 crate 用 [`SnapshotRepository`]
//! 把「读」和「回写」两侧都收敛成 trait，于是两端能 differing 的只剩驱动实现，
//! 判定函数在类型层面就只有一份。

pub mod clock;
pub mod dto;
pub mod error;
pub mod ffi;
/// 成绩单读端口（`GradeStore`）：导出链从具体 driver 解耦的接缝
pub mod grade;
pub mod limits;
pub mod logger;
pub mod snapshot;
/// 同步链路的传输端口（`homework-sync` 只依赖它，不依赖具体传输实现）
pub mod transport;
/// 写路径的共享模型（归并/幂等口径，见模块文档）
pub mod writes;

pub use clock::{BusinessTz, Clock, FixedClock, SharedClock, SystemClock};
pub use dto::{
    AlertCursor, AlertDto, AlertPage, AlertStatus, CoreConfig, CoreEvent, DtoSeverity, EventKind,
    HubStudentId, JobId, Record,
};
pub use error::{CoreError, CoreResult, Secret};
pub use ffi::{Command, JobIdAllocator, JobOutcome};
pub use grade::{
    GradeAssignmentRow, GradeSnapshot, GradeStore, GradeStudentRow, GradeSubmissionRow,
};
pub use limits::{
    MAX_EVENT_BATCH, MAX_EVENT_TEXT_LEN, MAX_LIST_ITEMS, MAX_PAGE_LIMIT, MAX_RECORD_BYTES,
};
pub use logger::{LogLevel, LogRecord, Logger, NoopLogger, Redacted};
pub use snapshot::{
    ClassRow, ClassSnapshot, RemoteEventRow, ScoreRecord, SnapshotRepository, StudentRow,
    StudentSnapshot, SubjectSnapshot, SubmissionRow, WarningDecision, WarningSnapshot, WarningWrite,
};
pub use transport::{Transport, TransportError};
