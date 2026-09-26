//! 旧的中心化 REST e2e（多容器打 hub-api）已删除。
//!
//! 删除的 4 个用例（合并前就常红，且 P2P 路线下桌面端不依赖 hub-api 运行）：
//!   - test_teacher_isolation：多老师数据隔离
//!   - test_concurrent_grades ：并发成绩提交
//!   - test_warning_isolation ：预警引擎隔离
//!   - test_network_recovery  ：断网恢复
//!
//! 它们全部依赖 docker 起 hub-api 连 e2e-hub.db（中心化 C/S 假设），
//! 由 **P2P 双容器端到端** 取代：`crates/hub-p2p/tests/p2p_e2e.rs`
//! （7 个场景：发现 / 同步+预警 / 班级隔离 / 离线追赶 / 幂等 / 拜占庭 / 通道 B 兜底，
//!   运行方式见 `docker-compose.e2e.yml`）。
//!
//! hub-api 与 hub-sdk 仍在 workspace 内：hub-api 仅作测试/验证用，
//! hub-sdk 被 `full_pipeline.rs` 继续使用。
