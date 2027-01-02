//! # hub-api（库目标）
//!
//! 项目同时构建 `lib` 与 `bin` 两种制品：
//! - `bin`（`main.rs`）：真实服务入口，负责迁移建表、初始化 admin、启动事件总线消费者与 TCP 监听；
//! - `lib`（本文件）：把路由/处理逻辑导出为库，供 `tests/` 集成测试**同进程引用**，
//!   复用同一套逻辑而无需走网络端口（`tower::ServiceEyt::oneshot` 直接发请求）。

/// 全局敏感读/导出审计（本地只追加 + 可选汇聚 id）
pub mod audit;
/// 认证源：PG 业务库（C/S 统一账号）或中枢库（单机兼容）
pub mod auth_source;
pub mod handlers;
/// 跨产品契约事件入口（P1，按 event_id 幂等）
pub mod integration;
/// P2 主链第一段：按引用从 examgen 拉题入库
pub mod itembank_import;
/// P3 主链：作业交换包出包与结果按包回传
pub mod homework_exchange;
/// SQLite → PG 业务数据迁移（C/S 本地数据上服务端）
pub mod migration;
/// C/S 写路径：保存成绩 / 导入名单（服务端权威库）
pub mod write_handlers;
/// `GradeStore` 的 PostgreSQL driver（服务端权威业务库）
pub mod pg_grade_store;
/// PG 业务库的幂等 DDL 补丁（如 users.role）
pub mod pg_schema;
/// PG 版预警快照仓储（与桌面版实现同一端口，共用判定源）
pub mod pg_warning_repo;
/// C/S 服务端预警重算（成绩落库后用同一份判定源刷新）
pub mod warning_recompute;
/// C/S 模式班级/学生/作业/提交/预警确认端点（阶段 B）
pub mod class_handlers;
/// C/S 模式知识点树与教师评语文案端点（阶段 C1）
pub mod kp_comment_handlers;
/// C/S 模式错题库/掌握度/复习队列/热力图端点（阶段 C2）
pub mod mistake_handlers;
pub mod middleware;
pub mod rate_limit;
pub mod routes;
/// 学期边界 / 角色时间窗
pub mod semester;

pub use routes::AppState;