# 错题分析模块设计（hw-tracker · Vue3 + Tauri 2）

> 基于 2026-10-01 仓库 ground-truth 勘察编写。
> 对应实现位置：业务逻辑入 `crates/homework-core`（facade + db），Tauri 薄壳命令入 `apps/desktop-tauri/src/main.rs`，前端入 `apps/desktop-vue`（新增 `views/MistakesView.vue` 等）。
> 教学定位：预警模块回答"谁需要关注"，错题模块回答"**卡在哪个知识点上**"——它是师生谈话和讲评课的内容来源。

---

## 一、功能定义（贴合教学实际）

| 功能 | 教学场景 | 优先级 |
|---|---|---|
| 错题登记 | 批改时顺手记录：谁、哪次作业、错在哪题、错因类型 | P0 |
| 知识点标注 | 每道错题挂 1–2 个知识点，形成学生×知识点掌握度矩阵 | P0 |
| 班级知识点排行 | 确定讲评课重点："第 3 题全班 40% 错，必须讲" | P0 |
| 复习队列 | 按艾宾浩斯简化节奏（1-2-4-7 天）生成"今日该重做哪些题" | P1 |
| 学生错误画像 | 个别谈话材料：某生"二次函数"错 5 次、其中 4 次是概念性错误 | P1 |
| 拍照/OCR 录题 | 错题原图存档 | **Non-goal**（见第八节） |

**错因五分类**（刻意控制在 5 个，录入时点一下就完，太细教师不会用）：

| 类型 | 代码 | 教学含义 |
|---|---|---|
| 概念不清 | `concept` | 需要重新讲授，谈话重点 |
| 过程错误 | `process` | 方法/步骤不会，需示范 |
| 计算失误 | `calc` | 计算能力问题 |
| 审题错误 | `misread` | 粗看题目条件 |
| 空题未答 | `blank` | 时间不够 / 放弃 / 缺交关联 |

---

## 二、数据模型（`hw.db` 迁移，sqlx 0.7）

```sql
-- 知识点：科目内唯一，支持一级二级（parent_id 可空）
CREATE TABLE IF NOT EXISTS knowledge_points (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    subject   TEXT NOT NULL,
    name      TEXT NOT NULL,
    parent_id INTEGER REFERENCES knowledge_points(id),
    UNIQUE(subject, name)
);

-- 错题记录：挂作业+学生，kp 走关联表
CREATE TABLE IF NOT EXISTS mistake_records (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    student_id    INTEGER NOT NULL REFERENCES students(id),
    assignment_id INTEGER REFERENCES assignments(id),
    question_no   TEXT NOT NULL DEFAULT '',   -- 题号，如 "3" / "17(2)"
    error_type    TEXT NOT NULL CHECK (error_type IN
                     ('concept','process','calc','misread','blank')),
    description   TEXT NOT NULL DEFAULT '',   -- 教师一句话备注
    created_at    TEXT NOT NULL               -- RFC3339
);

CREATE TABLE IF NOT EXISTS mistake_kp (
    mistake_id INTEGER NOT NULL REFERENCES mistake_records(id) ON DELETE CASCADE,
    kp_id      INTEGER NOT NULL REFERENCES knowledge_points(id),
    PRIMARY KEY (mistake_id, kp_id)
);

-- 复习队列：1-2-4-7 轮次
CREATE TABLE IF NOT EXISTS review_schedule (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    mistake_id INTEGER NOT NULL REFERENCES mistake_records(id) ON DELETE CASCADE,
    round      INTEGER NOT NULL,              -- 1..4
    due_date   TEXT NOT NULL,                 -- YYYY-MM-DD
    status     TEXT NOT NULL DEFAULT 'pending'
               CHECK (status IN ('pending','passed','failed')),
    UNIQUE(mistake_id, round)
);

CREATE INDEX IF NOT EXISTS idx_review_due
    ON review_schedule(due_date, status);
```

**与现有表的关系**：`mistake_records.assignment_id` 可空——教师可在不关联具体作业的情况下补录历史错题；`student_id`/`assignment_id` 沿用 `db/models.rs` 既有实体，不重复建学生/作业表。

---

## 三、Rust 侧：homework-core facade（`src/mistake/mod.rs`）

新模块与 `hub/`、`db/` 平级，UI 无关，可被未来移动端 FFI 复用：

```rust
// crates/homework-core/src/mistake/mod.rs
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ErrorType { Concept, Process, Calc, Misread, Blank }

#[derive(Debug, Serialize)]
pub struct MistakeDto {
    pub id: i64,
    pub student_id: i64,
    pub assignment_id: Option<i64>,
    pub question_no: String,
    pub error_type: ErrorType,
    pub description: String,
    pub kp_ids: Vec<i64>,
    pub kp_names: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct KpMasteryCell {
    pub student_id: i64,
    pub kp_id: i64,
    pub mistake_count: i64,   // 该知识点错误次数
    pub concept_ratio: f64,   // concept 类占比（区分"不会"和"粗心"）
}

#[derive(Debug, Serialize)]
pub struct ClassKpRank {
    pub kp_id: i64,
    pub kp_name: String,
    pub mistake_count: i64,       // 全班错误总次数
    pub student_count: i64,       // 涉及人数（去重）
    pub concept_ratio: f64,       // 讲评课优先级依据
}
```

核心 facade 函数（实现在 `mistake/facade.rs`，SQL 全部参数化）：

```rust
pub async fn record_mistake(pool, input: NewMistake) -> Result<i64>;
// 事务内：INSERT mistake_records -> INSERT mistake_kp (1..2 条)
//        -> INSERT review_schedule(round=1, due=今天+1)

pub async fn list_mistakes(pool, filter: MistakeFilter) -> Result<Vec<MistakeDto>>;
// filter: student_id? / assignment_id? / kp_id? / error_type? / date_range?

pub async fn kp_mastery_matrix(pool, class_id: i64) -> Result<Vec<KpMasteryCell>>;
// JOIN mistake_records + mistake_kp + students 按 (student_id, kp_id) 聚合

pub async fn class_kp_ranking(pool, class_id: i64, top: usize) -> Result<Vec<ClassKpRank>>;

pub async fn due_reviews(pool, today: NaiveDate) -> Result<Vec<ReviewItemDto>>;
// WHERE due_date <= today AND status='pending'，按 due_date 升序

pub async fn review_result(pool, review_id: i64, passed: bool) -> Result<()>;
// passed=true  -> 当前轮 passed，round<4 则排下一轮（+2/+4/+7 天）
// passed=false -> 当前轮 failed，回到 round=1，due=明天（重做）
```

复习间隔取**简化版艾宾浩斯**：round 1→2→3→4 分别为 +1、+2、+4、+7 天；做错回炉（round=1、明天重做）。规则可直读、可解释，不上 SM-2 全套参数（Non-goal，见第八节）。

---

## 四、Tauri 薄壳命令（`apps/desktop-tauri/src/main.rs`）

沿用现有约定：command 名 snake_case、DTO 只在壳内定义（serde derive）、业务全在 facade：

```rust
#[tauri::command]
async fn record_mistake(
    state: tauri::State<'_, AppPool>,
    input: NewMistakeCmd,
) -> Result<i64, String> {
    homework_core::mistake::record_mistake(&state.0, input.into())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn class_kp_ranking(
    state: tauri::State<'_, AppPool>,
    class_id: i64,
) -> Result<Vec<ClassKpRank>, String> {
    homework_core::mistake::class_kp_ranking(&state.0, class_id, 10)
        .await
        .map_err(|e| e.to_string())
}
```

注册到现有 `invoke_handler(tauri::generate_handler![...])` 列表；新增命令共 7 个：

`record_mistake` / `list_mistakes` / `kp_mastery_matrix` / `class_kp_ranking` / `due_reviews` / `review_result` / `upsert_knowledge_points`

> ⚠️ 已知坑位提醒（来自现有 Cargo.toml 注释）：`indexmap 1.x + std` 的 build-dependencies 配置已就位，新命令不引入新的 schemars 路径依赖，不会复发该构建错误。

---

## 五、Vue3 前端（`apps/desktop-vue`）

### 5.1 目录增量

```
src/
├── api/mistake.ts          # invoke 封装 + mock 回退（对齐 tauri.ts 模式）
├── types.ts                # 追加 MistakeDto / KpMasteryCell / ClassKpRank 类型
├── views/MistakesView.vue  # 主视图（三栏布局）
└── components/
    ├── MistakeEntryDialog.vue   # 录入对话框
    ├── KpHeatmap.vue            # 学生×知识点热力图
    └── ReviewQueue.vue          # 今日复习队列
```

### 5.2 API 层（对齐现有 `isTauri` 回退模式）

```typescript
// src/api/mistake.ts
import { invoke } from '@tauri-apps/api/core'
import { isTauri } from './env'
import * as mock from './mock'
import type { MistakeDto, ClassKpRank, ReviewItem } from '@/types'

export async function recordMistake(input: NewMistakeInput): Promise<number> {
  if (!isTauri) return mock.recordMistake(input)
  return invoke('record_mistake', { input })   // 参数键 camelCase，命令名 snake_case
}

export async function classKpRanking(classId: number): Promise<ClassKpRank[]> {
  if (!isTauri) return mock.classKpRanking(classId)
  return invoke('class_kp_ranking', { classId })
}
```

### 5.3 主视图 MistakesView（三栏，1280px 下可折叠）

```
┌─────────────┬──────────────────────────┬─────────────────────┐
│ 学生列表     │ 错题列表（筛选：科目/     │ 详情 / 录入          │
│ (含错题数   │  知识点/错因/日期)        │ · 错因五选一         │
│  角标)      │ ┌──────────────────────┐ │ · 题号 + 备注        │
│             │ │ #17(2) 概念不清       │ │ · 知识点 1-2 个     │
│ [复习队列]  │ │ 二次函数 · 10-01      │ │   (下拉，可新增)     │
│  今日 5 条  │ └──────────────────────┘ │ [保存] [再录一条]    │
└─────────────┴──────────────────────────┴─────────────────────┘
```

### 5.4 热力图 KpHeatmap

- 行=学生、列=知识点，单元格颜色深浅 = `mistake_count`；红底 = `concept_ratio > 0.6`（概念性错误为主，需重讲）；悬停 tooltip 显示明细。
- 班级视图：行聚合为"全班"，直接产出**讲评课备课清单**（按 `class_kp_ranking` 排序的 Top 10）。
- 路由：`/mistakes` 追加进 `router/index.ts`，侧边栏入口放在 WarningsView 之下。

### 5.5 复习队列 ReviewQueue

- 首页/错题页各放一个入口："今日待复习 N 条"。
- 每条两个按钮：**会了（绿色）** / **又错了（红色）**——单击即调 `review_result`，无表单，批改时 10 秒过完。
- 又错 → 该错题回炉 round=1，且在预警面板追加一条 🟡 佐证（同知识点重做再错）。

---

## 六、与预警模块联动

| 联动点 | 规则 | 归属 |
|---|---|---|
| 佐证信号 | 同一知识点错 ≥ 3 次 → 该生 🟠 预警附"知识点薄弱：×××"标签 | mistake → 预警引擎只读查询 |
| 缺交关联 | `error_type='blank'` 且 `assignment_id` 对应作业缺交 → 合并计入缺交维度，避免双报 | 去重规则 |
| 正向信号 | 复习 4 轮全过 → 该知识点"已过关"，从热力图活跃集中移除 | review_schedule 状态 |

---

## 七、验收标准

1. `cargo clippy --workspace --all-targets -- -D warnings` 0 warnings；
2. `cargo test --workspace` 全绿（现有测试不退化），mistake 模块新增 ≥ 8 个单测（含 record→review 回炉流转、聚合 SQL 正确性）；
3. 前端 `npm run build` 通过；`isTauri=false` 时 mock 数据完整可演示；
4. 手动矩阵：录入→列表筛选→热力图渲染→复习通过/回炉→预警佐证出现，全链路走通；
5. 错因类型、知识点为空时录入给出行内校验提示，不允许零 panic。

---

## 八、Non-goals（本模块明确不做）

1. **拍照/OCR 录题**：本地 OCR 质量与依赖体积不划算，P2 再议；
2. **SM-2 / FSRS 全套间隔重复算法**：教师场景不需要指数调参，1-2-4-7 固定节奏够用且可解释；
3. **自动判题**：错因由教师点选，不做自动归类（误报会摧毁信任）；
4. **学生端自助录错题**：当前桌面端为教师工具，学生端留待 PWA 线；
5. **P2P 同步错题数据**：错题表先不进 gossipsub 同步范围，避免包体膨胀，待字段稳定后评估。

---

## 九、实施顺序建议

1. **Round 1（P0）**：SQL 迁移 + `mistake/mod.rs` facade + `record_mistake`/`list_mistakes` 两命令 + MistakesView 录入/列表（mock 优先）；
2. **Round 2（P0）**：知识点管理 + 热力图 + 班级排行 + 单测补齐；
3. **Round 3（P1）**：复习队列 + 预警联动 + 首页入口。
