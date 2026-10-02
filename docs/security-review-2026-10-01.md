# 安全审查报告 — drafftink workspace（Web 安全 + SQL 专项）

- 日期：2026-10-01
- 审查人：火眼眼（Code Reviewer）
- 范围：crates/hub-api、hub-core、homework-core、hub-p2p、hub-sdk；apps/desktop、apps/desktop-tauri、apps/desktop-vue；全部 migrations SQL
- 方法：全量通读 HTTP 处理链、鉴权中间件、存储层 SQL、P2P 信任链、Tauri IPC 能力面、前端渲染面；全仓 grep 动态 SQL 拼接 / XSS sink / 危险 TLS 配置

---

## 一、总体结论

**整体安全设计成熟，无 🔴 blocker 级问题。** 生产代码 SQL 100% 参数化（全仓 grep `format!("SELECT|INSERT|UPDATE|DELETE")` 仅命中测试文件）；鉴权-授权链路完整；P2P 信任链（签名→TOFU→幂等）设计规范。发现 5 个 🟡 建议修复项与 7 个 💭 低风险项。

---

## 二、发现清单

### 🟡 Suggestion（建议修复）

**🟡-1 bcrypt cost=4 弱哈希（最重要的发现）**
- 位置：`crates/homework-core/src/db/worker.rs:648`
- `bcrypt::hash(password, 4)` —— 注释自述"正式用可调大到 10~12"。hw.db 含学生 PII 与成绩，若库文件泄露，cost 4 的离线爆破速度是 cost 10 的约 64 倍。且与 hub-core 侧 `bcrypt::DEFAULT_COST`（`crates/hub-core/src/auth.rs:65`）不一致。
- 建议：cost ≥ 10（`bcrypt::DEFAULT_COST` 即 12）；登录成功时检测旧 cost 哈希并透明 rehash 升级，兼容存量账号。

**🟡-2 Tauri CSP 为 null**
- 位置：`apps/desktop-tauri/tauri.conf.json`（`app.security.csp: null`）
- CSP 关闭时，一旦 WebView 内容被注入脚本，即可调用全部已授权 IPC 命令（当前 capabilities 已最小化是加分项，但缺纵深）。
- 建议：`"csp": "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'"`（按 Vite 产物实际资源微调）。

**🟡-3 LoginLimiter 无界内存增长**
- 位置：`crates/hub-api/src/rate_limit.rs:39-54`
- `is_blocked`/`record_failure` 用 `entry().or_default()` 插入键后**永不清理**。攻击者以随机 username/IP 组合刷 `/api/auth/login`（匿名可达端点）可无限撑大 `HashMap` → 内存 DoS。另外 `is_blocked` 是"读"操作却也会分配条目。
- 建议：周期清扫过期键（如每小时一次后台任务）；或 `is_blocked` 改用 `get()` 只读；或设总量上限（如 10 万键 LRU）。

**🟡-4 add_note 重复 id 静默丢数据**
- 位置：`crates/hub-api/src/handlers.rs:182-184` + `crates/hub-core/src/store.rs:147`
- handler 仅在 `note.id` 为空时才服务端生成；客户端自带 id 撞库时 `ON CONFLICT(id) DO NOTHING` **静默不写入**，接口仍返回 `{status:"ok"}` —— 老师以为批注已保存，实际丢失。
- 建议：`add_note` 一律服务端生成 id（`new_id("note")`），忽略客户端 id；或冲突时返回 409。

**🟡-5 明文 HTTP 部署护栏缺失**
- 位置：`crates/hub-api/src/main.rs:102-103`
- 默认绑 `127.0.0.1:8080`（好），但 `HUB_ADDR` 一旦配成 `0.0.0.0`，Bearer JWT 与学生数据全部明文过网。当前无任何提醒或 TLS 能力。
- 建议：绑非环回地址时 `tracing::warn!` 提示必须前置反向代理 TLS；文档写明部署要求（等保场景尤其需要）。

### 💭 Nit（低风险 / 备忘）

**💭-1 登录时序侧信道（用户名枚举）** — `handlers.rs:110-138`：user_not_found 路径跳过 bcrypt 直接返回，与 bad_password 路径耗时差 ~百毫秒级。建议 miss 时做一次 dummy bcrypt verify 拉平。

**💭-2 list_warnings 无班级维度过滤** — `handlers.rs:229-244`：HeadTeacher 可看全校预警，与其它端点"按 class_ids 收敛"的口径不一致。若是有意设计（校级视图）请加注释明示；否则按 `claims.class_ids` 过滤。

**💭-3 create_rule 重复 id → 500** — `handlers.rs:313-326` + `store.rs:290-305`：客户端可自带 id，撞 `warning_rules.id` 主键时抛 UNIQUE 错误映射为 500。应回 400/409。

**💭-4 白板内容 XSS-in-waiting** — `handlers.rs:275`：任意已登录用户可写入任意 `content_json` 到 whiteboards 表；当前无读取路由故无实际 XSS 面，但未来若加 Web 端渲染路由，务必转义/白名单化。

**💭-5 测试代码 SQL 拼接** — `apps/desktop/tests/smoke.rs:289,323,360,363`：`format!` 拼 id 进 SQL（id 为测试自产，无实际注入面）。统一改 bind 参数，防止被复制进生产代码。

**💭-6 限流键设计权衡备忘** — `rate_limit.rs:95`：按 `(ip|username)` 限流，单账号可被多 IP 分布式爆破（绕过）；按账号全局限锁又会被恶意 DoS 锁死老师。当前取舍合理，建议在 README 记录该权衡。

**💭-7 xlsx 导入内存面** — `apps/desktop-tauri/src/main.rs:383-386`：IPC 传入的 base64 全量驻留内存（约 1.33 倍体积）后交给 calamine 解压解析。本地单机应用可接受；若未来走 HTTP 化，需加体积上限与 zip-bomb 防护。

---

## 三、SQL 专项审查

| 检查项 | 结果 |
|---|---|
| 参数化查询（生产代码） | ✅ `hub-core/store.rs`、`homework-core/db/worker.rs`、`commands/facade.rs`、`p2p/sync.rs` 全部 `?` bind，零拼接 |
| 动态列名/表名 | ✅ 唯一的"动态字段"`SubmissionDelta.field` 经 Rust `match` 白名单映射（`worker.rs:564-573`），未知字段忽略，绝不进 SQL |
| LIKE 注入 | ✅ `store.rs:476` `LIKE '[缺交]%'` 为硬编码常量，无用户输入参与 |
| JSON 函数查询 | ✅ `store.rs:459` `json_extract(profile_json,'$.class_id')` 参数化 |
| 约束完整性 | ✅ `users.name/username UNIQUE`；`students UNIQUE(class_id,student_number)`；`submissions UNIQUE(assignment_id,student_id)`；FK 均带 ON DELETE CASCADE 且连接时 `foreign_keys(true)` |
| 错误信息泄露 | ✅ sqlx 错误统一映射 `"internal server error"`（`handlers.rs:29`），不外泄 SQL 细节 |
| 迁移安全 | ✅ 幂等迁移 + `ensure_grade_level_column` PRAGMA 判列（`db/mod.rs:69-81`） |
| 测试覆盖 | ✅ `hub-api/tests/injection_attack.rs`、`auth_attack.rs`、`robustness.rs` 攻击用例齐备 |

## 四、Web 安全专项审查

| 面向 | 评价 |
|---|---|
| 认证 | ✅ bcrypt（hub-core 侧 DEFAULT_COST）；JWT HS256 24h；release 构建强制 `HUB_JWT_SECRET` 否则拒启（`auth.rs:37-42`）；admin 口令强制 `HUB_ADMIN_PASSWORD` 无默认值（`main.rs:127-148`） |
| 会话吊销 | ✅ 中间件每次请求反查 DB `user_exists`，被删用户 token 即刻失效（`middleware.rs:57-65`）；存储不可用时 fail-closed |
| 授权 | ✅ 分层正确：auth 外层 → 角色守卫内层（`routes.rs:49-56` 顺序注释准确）；写命令前置 `assert_class_owner`（`facade.rs:84-99`）；学生维度事件/批注前置 `require_student_scope`；Teacher 可见性双端一致（`store.rs:572-582`） |
| 防爆破 | ✅ 60s 窗口 5 次失败限流（IP+用户名）；仅计失败不误锁 |
| 输入面 | ✅ body 限 5MB（`routes.rs:72`）；`note.author/timestamp/student_id` 服务端覆写不可伪造（`handlers.rs:169-171`）；Query/Path 全部经类型解析 |
| 前端 | ✅ 无 v-html/eval/innerHTML；无 localStorage 存凭据；`teacher_id` 绝不经前端传入（`store.ts` 硬约束注释 + Tauri 会话态） |
| P2P 信任链 | ✅ Ed25519 全事件体签名 + 公钥↔PeerId 绑定（`signed_event.rs:159-169`）；离线包"验签→TOFU 信任→幂等"三闸门（`outbox.rs:167-179`）；班级隔离防串档（`sync.rs` 复合键设计 + 测试固化） |
| 日志合规 | ✅ 三路 JSON 日志按天轮转、90/180 天保留、trace_id 全链路溯源；JSON 编码天然抗日志伪造 |
| 测试专用面 | ✅ `p2p_peer` 控制 HTTP :9100 明确标注"测试专用，生产不启用"；e2e compose 不映射宿主端口 |

## 五、值得表扬

1. `middleware.rs` 的"DB 反查吊销 + fail-closed"是很多同类项目都会漏的点。
2. `routes.rs:49-56` 对 axum layer 执行顺序的注释与实现严格一致——这类"顺序依赖"最容易静默出洞。
3. `sync.rs` 用复合键 + 测试（`test_same_number_two_classes_are_distinct_hub_profiles`）把"跨班串档"这类数据完整性风险固化成回归测试。
4. 限流器"仅计失败"避免了攻击者用垃圾流量把老师锁在门外的 DoS。

## 六、建议补充的测试

1. `add_note` 带 colliding id → 期望 409 或新 id（覆盖 🟡-4）。
2. 限流器：1 万随机 (ip,username) 键后断言内存有界（覆盖 🟡-3）。
3. 登录时序：user_not_found 与 bad_password 响应时间差 < 阈值（覆盖 💭-1，较难断言，可用 dummy-verify 实现后做存在性测试）。
4. `create_rule` 重复 id → 期望 400/409 而非 500（覆盖 💭-3）。

## 七、验证命令

```bash
cargo clippy --workspace -- -D warnings
cargo test --workspace
cargo test -p hub-api --test injection_attack --test auth_attack --test robustness
```
