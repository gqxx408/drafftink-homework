# drafftink-homework 项目长期备忘

## 架构定位（2026-09-19 起）
- **没有集中服务器**：学校不提供常开机器，废弃 Host/Client(HTTP 中枢)模式。
  运行模式只有两种：`Standalone`（单机）/ `P2P`（局域网同步，默认），写在 `./data/config.json`。
- **两本库分离，不共库**：
  - `./data/hw.db`：老师自己的教务账（users/classes/students/assignments/submissions/local_warnings
    + P2P 的幂等表与远端投影），迁移在 `migrations/`；
  - `./data/hub.db`：hub-core 的领域库（聚合档案 / warnings / warning_rules / signed_events），
    hub-p2p 的节点直接写它，迁移由 hub-core 自带。
- **P2P 主线**：复用 `drafftink-hub/school-hub/crates/hub-p2p`（libp2p 0.54 + gossipsub + mDNS +
  Ed25519 签名事件）。homework 侧只补班级隔离与稳定班级键。
- **UI 契约**：`HubCommand` 变体保持稳定；`HubEvent::WarningsUpdated` 是画圆点的唯一来源。
  唯一的 UI 侧新增是 `HubEvent::PeersUpdated`（状态栏"已连 N 位同事"）。

## 关键约定（改代码前必读）
- **班级同步键 `class_uid`**：本机 `classes.id` 是自增的，跨机器不可比；P2P 用 `class_uid`
  （默认=班级名，归一化：去空白、全角括号转半角、ASCII 小写）认班。同事之间把这一列对齐即为同一个班。
- **学生标识复合键**：`hub_student_id(class_id, number) = "hw-{class_id}-{number}"`（本机维度，
  防跨班串档）；跨机器用 `wire_student_id(class_key, number) = "hw-{key}-{number}"`。
  学号只在班内唯一，**任何情况下都不能拿裸学号当跨班标识**。
- **主题命名**：`schoolhub/class-{class_key}`（成绩/缺交）、`schoolhub/class-{class_key}/notes`、
  `schoolhub/presence`（上线宣告）。前缀常量在 `hub_p2p::TOPIC_CLASS_PREFIX`。
- **预警判定只有一套**：`hub_core::warning_model`（难度归一化 / z-score / 斜率 / 缺交率 / 一致性检测）。
  业务阈值不在代码里，读 `hub.db` 的 `warning_rules`（播种：ScoreDrop{threshold:10}、MissingCount{count:2}）。
- **降级即常态**：连不上同事、广播失败，都走同一条降级分支（状态栏 ⚠️ + 本地照算），
  **绝不静默 continue**，也绝不拦启动。

## 工程习惯
- 离线构建：`cargo --offline`（网络受限）。libp2p 版本必须与 hub-p2p 一致（0.54）。
- 验证门槛：`cargo clippy --all-targets -- -D warnings` 零警告 + `cargo test --lib` +
  `cargo test --test p2p_sync`；跨仓改动还要跑 school-hub 的 `cargo test --workspace`。
- `src/lib.rs` 是集成测试的入口（`tests/p2p_sync.rs` 需要 crate 内部件），`main.rs` 只做启动编排。
- clippy 1.97 对历史代码也有新 lint（doc_lazy_continuation / needless_question_mark /
  manual_is_multiple_of / too_many_arguments），提交前必跑。

## 已知边界（不要误以为已解决）
1. 远端事件的 `assignment_id` 是对端本机自增 id，不能跨机对账；同一份作业两端都录会各算一次。
2. hub-core 的 `StudentProfile.class_id` 由事件链路写入时为空 → hub.db 侧模型的 z 分量不生效
   （不影响力本机预警，本机用 hw.db 的班级分布）。
3. 旧的中心化 REST e2e（`tests/e2e.rs`、`tests/full_pipeline.rs`）仍依赖真跑的 hub-api
   （`docker-compose.e2e.yml`），不属于 P2P 主线。

## 发现层（2026-09-20 起）
- **发现 = 自研 TCP 扫描**（学校拦 UDP/组播，mDNS 已在运行时关闭）：握手端口 **4001**（明文 JSON，
  只说"我是谁"），libp2p 数据端口 **4002**（Noise，HUB_P2P_TCP_PORT 固定）。
- **信任 = TOFU**：`data/peers.json`（信任）/`pending_peers.json`（待确认）/`inactive_peers.json`
  （30 天归档）；闸门在 libp2p 层（名单外 PeerId 建连即断，入站也拦）；TOFU 确认要同时
  更新内存闸门（worker.trust_peer）。
- 复合键反查用**最长前缀匹配**（班级键可能含 `-`）：parse_wire_student_id /
  parse_class_key_from_warning_id 同一套思路。
- 无头联调：HW_HEADLESS=1（自动信任+周期打印同事数）、P2P_DISCOVERY_PORT/HUB_P2P_TCP_PORT
  错开端口 → 同机双进程；脚本 p2p_two_node_smoke.ps1。
