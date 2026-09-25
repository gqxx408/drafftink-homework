//! # hub-api（库目标）
//!
//! 项目同时构建 `lib` 与 `bin` 两种制品：
//! - `bin`（`main.rs`）：真实服务入口，负责迁移建表、初始化 admin、启动事件总线消费者与 TCP 监听；
//! - `lib`（本文件）：把路由/处理逻辑导出为库，供 `tests/` 集成测试**同进程引用**，
//!   复用同一套逻辑而无需走网络端口（`tower::ServiceExt::oneshot` 直接发请求）。

pub mod handlers;
pub mod middleware;
pub mod rate_limit;
pub mod routes;

pub use routes::AppState;