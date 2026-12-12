# C/S 模式下 P2P 相关命令服务端化方案

> 状态：**提案（未实施）** · 2026-12-12
> 目标：消除「影子账号无班级归属」遗留，让 C/S 模式不再依赖本地 hw.db 的 P2P/class 数据。

## 1. 核心结论（先说判断）

**P2P 不应该"服务端化"，而应该在 C/S 模式下停用并由 PG 共享库取代。**

理由（核实所得，不是假设）：

1. **P2P 的职责已被 PG 天然取代**。P2P 同步的是「成绩/缺交事件」，目的是让同事间的 hw.db 数据合流。C/S 模式下作业/提交直接写服务端 PG，所有老师本来就看同一份数据——再跑一层 P2P 等于造第三个数据源。
2. **P2P 在当前 C/S 下已经是空转**。启动链路 `p2p_runtime::boot` 里 `load_class_keys(&pool)` 从**本地 hw.db** 读班级；而 C/S 下班级在 PG、影子账号没有班级 → 节点订阅空 topic，同步无数据可发。`teacher_id` 更是 `SELECT id FROM users ORDER BY id LIMIT 1` 随便取。
3. **class_key 天生对不上**。单机 key = `{本地 class_id}-{班级名}`（PG 无 `class_uid` 列），PG 的 class_id 与 SQLite 本地 id 不同——即使强行让 P2P 跑起来，两类 key 也无法合并。
4. 所以正确动作是：**CP 模式禁用 P2P + 停用影子账号 + 把仍走本地的命令逐个服务端化**。不是把 libp2p 搬上服务器。

## 2. 现状核实（命令盘点）

桌面共 40 个 Tauri 命令。已走服务端的只有 **3 个**（判定依据：调用 `use_server_backend()`）：

| 已服务端化 | 端点 |
|---|---|
| `get_warnings` | `GET /api/classes/:id/warnings` |
| `save_submissions_bulk` | `POST /api/classes/:id/submissions` |
| `import_students_file` | `POST /api/classes/:id/students/import` |

其余 ~37 个仍走本地 hw.db / facade。**与 P2P/影子账号直接相关、出错最明显的有 9 个**：

| 命令 | 现状 | 症状（CP 模式） |
|---|---|---|
| `list_classes` | 本地 `facade::list_classes(teacher_id)` | 影子账号无班级 → 列表空 |
| `list_students` | 本地 | 按本地 id 查，PG 班级里没数据 |
| `list_assignments` | 本地 | 同上 |
| `get_submissions` | 本地 | 成绩矩阵空（保存却走 PG） |
| `create_class` | 本地 `facade::add_class` | 班建在本地，服务端看不到 |
| `create_assignment` | 本地 | 作业建在本地 |
| `delete_class` | 本地 | 删本地班，PG 班还在 |
| `ack_warning` | 中枢库 `/api/warnings/:id/ack` | 与 PG `local_warnings` 不同源 |
| `p2p_status` + 5 个 p2p_* 命令 | 本地 P2P runtime | 空转节点，UI 显示"已连接"是假象 |

次优先（业务功能，非 P2P 直接相关，但同样读本地）：错题分析 / mastery / review queue / 知识点树 / heatmap / 教师评语 / 导出 / analyzer / 成绩分析。

## 3. 两个必须先统一的开关（否则方案落不了地）

现在存在**两套独立开关**，是最大隐患：

| 开关 | 来源 | 控制什么 |
|---|---|---|
| CP 模式 | `HUB_API_URL` 非空 | login/register 走服务端认证 |
| 服务端数据 | `HUB_GRADE_SOURCE=http` **且**有 JWT | 3 个命令走服务端读写 |

后果：只配 `HUB_API_URL` 时，认证在服务端、数据在 hw.db——「已登录」但看到的是另一套数据，正是要消灭的分裂。

**改造**：`AppState` 增加统一 `mode: Local | Server`，由 `HUB_API_URL` 单一决定；删除 `GradeSource` 与 `HUB_GRADE_SOURCE`，`use_server_backend()` 改为读 `mode`。单机（未配 URL）行为完全不变。

## 4. 分阶段实施

### 阶段 A — 止血（小改动，先让 UI 不撒谎）

1. CP 模式下 `start_p2p()` 直接跳过（不再启动空转节点），并打日志说明「C/S 模式由 PG 共享，P2P 停用」。
2. `p2p_status` 在 CP 模式返回 `state: "server"` + `boot_error: "C/S 模式：数据由服务端共享，无需 P2P"`，UI 显示"服务端同步"。
3. 其余 p2p_* 命令在 CP 模式返回明确错误或 no-op + 提示，不再操作空转节点。
4. 加集成测试：CP 模式下 P2P slot 恒为 Off；单机模式行为不变。

**验收**：CP 登录后再看不到"已连接 1 位同事"这种假状态。

### 阶段 B — 核心 9 个命令服务端化（消除影子账号依赖）

服务端新增端点（全部 JWT + teacher 归属校验，复用 `authorize`）：

| 端点 | 说明 |
|---|---|
| `GET /api/classes` | 当前教师的班（JWT sub → PG users.id） |
| `GET /api/classes/:id/students` | 学生列表 |
| `GET /api/classes/:id/assignments` | 作业列表 |
| `GET /api/classes/:id/submissions` | 成绩矩阵（复用 GradeSnapshot） |
| `POST /api/classes` | 建班 |
| `POST /api/classes/:id/assignments` | 建作业 |
| `DELETE /api/classes/:id` | 删班（服务端 CASCADE） |
| `POST /api/classes/:id/warnings/:wid/ack` | 确认 PG `local_warnings`（与 `class_warnings` 同源） |

hub-sdk 补对应 8 个方法；桌面 9 个命令加 `if mode == Server` 分支。**等这一阶段完成，`ensure_local_shadow_user()` 与 teacher_id i32 就可以删除**——这是本次迁移的真正终点。

**验收**：CP 模式下全新安装（hw.db 完全空白、只有影子账号）能完成 建班→导入名单→建作业→保存成绩→看预警→确认预警 全流程；断言 hw.db 中业务表无写入。

### 阶段 C — 次优先命令（按使用频率排）

错题/复习/知识点/heatmap/评语/导出/analyzer 逐个服务端化。这批依赖更多 PG schema（wrong_questions / knowledge_points 等是否有列要先核实），建议按「读多写少」顺序：先列表类读命令，再写入类，最后导出/报告类（可在服务端生成文件流）。

**验收**：CP 模式下所有命令都不再读 hw.db（用测试 hook 统计 SQL 来源断言）。

### 阶段 D — 收尾与清理

- 删除 `p2p_runtime` 模块、`hw-p2p` 依赖（若桌面端不再需要）、`ensure_local_shadow_user`、影子账号相关代码。
- 保留单机模式的完整 P2P 能力（未配 HUB_API_URL 时一切照旧）。
- 更新 `docs/` 与 README 的部署说明：C/S 模式只需 PG + hub-api，无需 P2P 端口/共享目录。

## 5. 数据归属原则（写进代码注释）

1. **PG 是 C/S 模式的唯一权威数据源**。hw.db 在 CP 模式下不承载业务数据，仅保留登录影子账号（阶段 B 后连它也不需要）。
2. **单机模式：本地 hw.db + P2P 照旧**，两大功能互不干扰。
3. **禁止双写**：任何命令只能走一条路径，不允许"先写本地再同步服务端"——那正是分裂的根源。
4. **身份统一**：CP 模式的 JWT sub = PG users.username（已实现）；服务端所有归属校验都从 JWT 推导 teacher_id，绝不信任请求体。

## 6. 风险与对策

| 风险 | 对策 |
|---|---|
| 阶段 B 端点多、改动面大 | 一次一个命令：端点+SDK+桌面分支+真 PG 测试，逐个合并 |
| 单机用户回归 | 每个阶段跑 desktop 全部测试 + 手工单机冒烟；`mode` 默认 Local |
| PG 缺列（wrong_questions / knowledge_points） | 沿用 `pg_schema::ensure_all` 幂等补列模式，不直接改生产库 |
| 老用户 hw.db 有数据 | 不删除、不自动迁移；提供已有的 `migrate-sqlite-to-pg` CLI 由用户显式执行 |
| 预警确认不同源 | 阶段 B 统一到 PG `local_warnings`，废弃中枢库 ack 端点在 CP 路径的调用 |

## 7. 明确不做的事

- ❌ 不把 libp2p/gossipsub 搬到服务端——PG 已解决跨机共享，服务端 P2P 无意义。
- ❌ 不做"本地+服务端双写"降级——静默分裂比明确报错更危险。
- ❌ 不在阶段 A/B 删除单机 P2P——未配 HUB_API_URL 的用户完全依赖它。
- ❌ 不在本次做数据自动迁移——沿用显式 CLI，避免"登录后数据突然不见了"。

## 8. 建议执行顺序

A（止血，1 次提交）→ B（9 命令，可分 2-3 次提交）→ D 的前半（删影子账号）→ C（按需）→ D 收尾。

阶段 A+B 做完，"影子账号无班级归属"这个遗留就彻底消失；C 属于体验完善，可另开里程碑。
