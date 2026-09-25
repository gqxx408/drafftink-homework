# 学生 ID 复合键迁移说明（P1-3）

## 规则

全链路只有**一个**学生标识出口（`src/p2p/sync.rs`，由 `src/hub/mod.rs` re-export）：

| 场景 | 函数 | 形态 |
|------|------|------|
| 本机维度（hw.db 内、本地产预警 id） | `hub_student_id(class_id, number)` | `hw-{class_id}-{学号}` |
| 跨机器事件（P2P wire） | `wire_student_id(class_key, number)` | `hw-{班级同步键}-{学号}` |
| 本机 id 反解 | `parse_hub_student_id(id)` | → `(class_id, 学号)` |
| 跨机 id 反解（班级键可能含 `-`） | `parse_wire_student_id(id, known_keys)` | → `(班级键, 学号)` |

**为什么必须带班级前缀**：`students` 表约束是 `UNIQUE(class_id, student_number)`——
同一学号在不同班是合法的。裸学号当中枢 id 时，五(3) 和四(2) 的 `20240101`
会被 hub-core 按 `student_id` 聚合成同一条档案（画像、成绩历史、预警全串档）。

## 旧数据迁移（二选一，开发期推荐 ①）

① **接受重新累积（开发期推荐）**：旧中枢数据里的学生 key 是裸学号，与复合键
天然对不上号。开发期直接删掉 `./data/hub.db`（学生档案/预警投影，不含教务账
`hw.db`），重启软件即重建；同步数据靠同事的周期重传自动补齐。

② **一次性回填**（想保留 hub.db 里的历史档案时）：对 hub.db 执行
`scripts/migrate_student_ids.sql`（把 `students.id`、`grades.student_id`、
`warnings.student_id` 按 `class_id` 批量加 `hw-{class_id}-` 前缀）。
**执行前务必备份 hub.db。**

## 防回归

- `src/p2p/sync.rs::test_student_id_composite_prevents_cross_class_bleed`：
  同学号两班 → 标识、gossipsub 主题、反解全部隔离；
- `src/p2p/sync.rs::test_same_number_two_classes_are_distinct_hub_profiles`：
  真实 hub.db 上两人各存各的档案，班级维度各 1 条；
- code review 约定：任何新代码出现"把 `student_number` 直接塞进事件的
  `student_id` 字段"即为 bug，必须走复合键出口。
