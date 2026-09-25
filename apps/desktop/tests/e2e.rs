//! 多容器端到端测试入口（模拟多台电脑同时操作中枢）。
//!
//! 编译目标：`cargo test --test e2e`。
//! 这里只有模块声明；每个测试场景放在 `tests/e2e/` 下的同名文件里：
//!   - `test_teacher_isolation`：多老师数据隔离（A 看不到 B 的班/人）
//!   - `test_concurrent_grades`  ：并发成绩提交不丢不重
//!   - `test_warning_isolation`  ：预警引擎触发且隔离（无权老师看不到别人预警）
//!   - `test_network_recovery`   ：断网(docker stop hub)后重连恢复、数据不丢
//!
//! 依赖已就绪的真实环境（见 `docker-compose.e2e.yml`）：
//!   - hub-api 在 `HUB_ADDR`（默认 http://localhost:8080）提供 REST；
//!   - 其 SQLite 库位于 `HUB_E2E_DB_PATH`（测试直接开同一份播种/清理）。
//!
//! 若没有中枢可用，测试会在开头打印 ❌ 并失败，便于一眼定位环境问题。

// 注意：integration test 的子模块默认在 `tests/` 平级查找（不是按测试名建目录）。
// 这里用 `#[path]` 显式指回 `tests/e2e/`，既保住用户要的目录结构，又能被 rustc 正确解析。
#[path = "e2e/shared.rs"]
mod shared;
#[path = "e2e/test_concurrent_grades.rs"]
mod test_concurrent_grades;
#[path = "e2e/test_network_recovery.rs"]
mod test_network_recovery;
#[path = "e2e/test_teacher_isolation.rs"]
mod test_teacher_isolation;
#[path = "e2e/test_warning_isolation.rs"]
mod test_warning_isolation;