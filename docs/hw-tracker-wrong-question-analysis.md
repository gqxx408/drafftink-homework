# hw-tracker 错题分析模块 · 算法与架构设计

> 前端：Vue3 + Vite（`apps/desktop-vue`）；壳：Tauri 2（`apps/desktop-tauri`）；存储：教师本地 `hw.db`（SQLite）。
> 设计原则：**算法全部跑在 Rust 侧（Tauri command），Vue 只做采集与可视化**——保证逻辑可测试、可复用，且未来可直接移植到 libp2p 同步层。

---

## 一、模块总体架构

```
┌─ apps/desktop-vue (Vue3) ────────────────────────────┐
│  错题录入页 / 学生掌握度页 / 班级热力图 / 复习队列页      │
│  Pinia store ←→ invoke() ←→ Tauri IPC                │
└──────────────────────┬───────────────────────────────┘
                       │ invoke("wrong_question_*")
┌─ apps/desktop-tauri (Rust) ──────────────────────────┐
│  commands: 错题 CRUD / 掌握度更新 / 复习调度 / 班级统计  │
│  algorithms: mastery(BKT-lite) / schedule(SM-2 简化)  │
│              / error-pattern 推断 / 班级 kp 统计        │
└──────────────────────┬───────────────────────────────┘
                       │ rusqlite
                   hw.db（错题表 / 掌握度表 / 复习队列表）
```

---

## 二、数据模型（hw.db 新增表）

```sql
-- 知识点（每科目一棵树，parent_id 支持层级）
CREATE TABLE knowledge_points (
  id INTEGER PRIMARY KEY,
  subject TEXT NOT NULL,
  parent_id INTEGER REFERENCES knowledge_points(id),
  name TEXT NOT NULL
);

-- 错题记录（一次错误 = 一行）
CREATE TABLE wrong_questions (
  id INTEGER PRIMARY KEY,
  student_id INTEGER NOT NULL,
  assignment_id INTEGER NOT NULL,      -- 关联某次作业
  kp_id INTEGER NOT NULL REFERENCES knowledge_points(id),
  question_hash TEXT,                  -- 题目指纹（题干归一化 hash，支持同题复发追踪）
  error_cause TEXT NOT NULL,           -- concept|compute|careless|read|blank（见 3.2）
  score_lost REAL NOT NULL DEFAULT 0,
  is_redo_passed INTEGER,              -- NULL=未重做; 0=重做失败; 1=重做通过
  created_at TEXT NOT NULL
);

-- 学生×知识点 掌握度（算法核心表，每生每 kp 一行）
CREATE TABLE kp_mastery (
  student_id INTEGER NOT NULL,
  kp_id INTEGER NOT NULL,
  p_mastery REAL NOT NULL DEFAULT 0.2, -- BKT 掌握概率
  attempts INTEGER NOT NULL DEFAULT 0,
  last_error_at TEXT,
  last_correct_at TEXT,
  PRIMARY KEY (student_id, kp_id)
);

-- 复习队列（SM-2 简化版调度）
CREATE TABLE review_schedule (
  id INTEGER PRIMARY KEY,
  student_id INTEGER NOT NULL,
  question_hash TEXT NOT NULL,
  kp_id INTEGER NOT NULL,
  ease REAL NOT NULL DEFAULT 2.5,      -- 难度因子
  interval_days INTEGER NOT NULL DEFAULT 1,
  due_at TEXT NOT NULL,
  streak INTEGER NOT NULL DEFAULT 0    -- 连续通过次数
);
```

---

## 三、核心算法设计

### 3.1 知识点掌握度 —— BKT-lite（贝叶斯知识追踪简化版）

每个（学生, 知识点）维护掌握概率 `p_mastery`，每做一题更新一次：

**参数（可进 warning_rules 同款配置表）：**

| 参数 | 默认值 | 含义 |
|---|---|---|
| `P_INIT` | 0.20 | 初始掌握先验 |
| `P_LEARN` | 0.15 | 单次练习后"学会"概率 |
| `P_SLIP` | 0.10 | 掌握了却做错（失误率），错因=careless 时升至 0.25 |
| `P_GUESS` | 0.25 | 未掌握却蒙对（填空/选择取 0.25，解答题取 0.05） |

**更新公式：**

```text
做错:
  P(掌握|错) = p * P_SLIP / (p * P_SLIP + (1 - p) * (1 - P_GUESS))
  p' = P(掌握|错) + (1 - P(掌握|错)) * P_LEARN

做对:
  P(掌握|对) = p * (1 - P_SLIP) / (p * (1 - P_SLIP) + (1 - p) * P_GUESS)
  p' = P(掌握|对) + (1 - P(掌握|对)) * P_LEARN

沿知识点树向上聚合: 父 kp 掌握度 = 子 kp 掌握度按权重均值（权重 = 该子 kp 出题次数）
```

Rust 侧约 30 行纯函数，输入 `(p, is_correct, error_cause, question_type)`，输出 `p'`——完整单测覆盖。

**掌握状态分级（前端展示用）：**

| p_mastery | 状态 | 颜色 |
|---|---|---|
| ≥ 0.85 | 已掌握 | 绿 |
| 0.60 – 0.85 | 不稳定 | 黄 |
| < 0.60 | 未掌握 | 红 |

### 3.2 错因分类 —— 显式标签 + 启发式校正

**一级来源：教师录入时四选一**（界面四个按钮，强制选择，不做 NLP）：

| 标签 | 含义 | 教学判断依据 |
|---|---|---|
| `concept` | 概念不懂 | 解题路径就错了 |
| `compute` | 计算失误 | 思路对，算错 |
| `read` | 审题偏差 | 看错条件/答非所问 |
| `careless` | 粗心/书写 | 抄错数、漏单位 |

**二级校正（自动，不靠教师）**：同一 kp 下若某生 `concept` 类错误 ≥ 3 次且该 kp 的 `p_mastery < 0.5`，系统把该 kp 在学生页标记为"系统性薄弱"，区别于散发性失误——这是给教师的核心信号：**散发性错题靠重做，系统性薄弱靠重讲**。

**blank（空白题）不入错题库**，走既有缺交/缺做预警，两套信号不混。

### 3.3 复习调度 —— SM-2 简化版

错题录入时自动入队，`due_at = 录入日 + 1 天`。重做后更新：

```text
通过:
  streak += 1
  interval = round(interval_days * ease)     // 1 → 3 → 8 → 20 ...
  ease = max(1.3, ease + 0.1)

未通过:
  streak = 0
  interval = 1
  ease = max(1.3, ease - 0.2)

出队条件: streak >= 2 且 interval_days >= 14
```

**关键简化**：不做分钟级 FSRS，粒度到"天"即可——作业场景复习节奏本来就是按天。到期队列 = "今日该重做的错题"列表，学生重做时教师在 GUI 上勾选通过/未通过即可，无需评分。

### 3.4 班级层分析 —— 教学盲区检测

面向教师备课，三个指标：

| 指标 | 公式 | 用途 |
|---|---|---|
| kp 班级错误率 | 该 kp 错题人次 / 该 kp 出题总人次 | > 40% → "教学盲区"（讲得不好或练得不够），班级热力图标红 |
| 题目难度 P 值 | 该题全班得分率 | P < 0.4 深红，P > 0.9 绿（送分题） |
| 错因结构 | 班级某 kp 的四类错因占比 | `compute` 占比高 → 补计算训练；`concept` 占比高 → 重讲概念 |

页面形态：**X 轴知识点 × Y 轴学生的掌握度热力图**（ECharts heatmap），行列均可点击下钻。

### 3.5 预警联动（接入既有双轨引擎）

错题模块向 warning engine 新增两条规则（Track B/C 业务规则层）：

| 规则 | 阈值 | 级别 |
|---|---|---|
| 同一 kp 系统性薄弱 | `concept` 错 ≥ 3 次 且 p_mastery < 0.5 | 🟠 预警 |
| 复习积压 | 到期未重做错题 ≥ 5 条 | 🟡 关注 |

---

## 四、Tauri 2 Command 接口（Rust 侧）

```rust
// apps/desktop-tauri/src/commands/wrong_question.rs

#[tauri::command]
pub fn add_wrong_question(
    state: State<AppState>,
    student_id: i64,
    assignment_id: i64,
    kp_id: i64,
    error_cause: String,      // 校验为四值枚举
    score_lost: f64,
) -> Result<WrongQuestion, String>;

#[tauri::command]
pub fn record_redo(
    state: State<AppState>,
    review_id: i64,
    passed: bool,
) -> Result<RedoResult, String>;   // 返回更新后的 p_mastery + 下次间隔

#[tauri::command]
pub fn get_student_mastery(
    state: State<AppState>,
    student_id: i64,
    subject: String,
) -> Result<Vec<KpMasteryView>, String>;   // 含沿树聚合后的父级掌握度

#[tauri::command]
pub fn get_class_heatmap(
    state: State<AppState>,
    class_id: i64,
    subject: String,
) -> Result<ClassHeatmap, String>;         // {kp_ids, student_ids, matrix: Vec<Vec<f64>>}

#[tauri::command]
pub fn get_review_queue(
    state: State<AppState>,
    class_id: i64,
    day: Option<NaiveDate>,
) -> Result<Vec<ReviewItem>, String>;      // 默认取今天到期
```

算法实现放在独立 crate 或 `hub-core` 新模块（如 `mastery.rs` / `scheduler.rs`），保持纯函数 + `#[cfg(test)]` 单测，Tauri command 只做参数校验 + DB 读写，便于 `cargo test` 覆盖。

---

## 五、Vue3 前端设计

**页面（4 个）：**

| 页面 | 核心组件 | 图表 |
|---|---|---|
| 错题录入 | 作业批改流内嵌：逐题点错因四按钮（一键录入） | 无 |
| 学生掌握画像 | kp 树 + 状态徽章 + 错因分布 | 雷达图（kp 掌握）+ 饼图（错因占比） |
| 班级热力图 | 可下钻矩阵 | ECharts heatmap |
| 今日复习队列 | 按学生分组，通过/未通过勾选 | 无 |

**Pinia store 片段：**

```typescript
// apps/desktop-vue/src/stores/wrongQuestion.ts
export const useWrongQuestionStore = defineStore('wrongQuestion', () => {
  const heatmap = ref<ClassHeatmap | null>(null)
  const reviewQueue = ref<ReviewItem[]>([])

  async function loadHeatmap(classId: number, subject: string) {
    heatmap.value = await invoke<ClassHeatmap>('get_class_heatmap', { classId, subject })
  }
  async function recordRedo(reviewId: number, passed: boolean) {
    await invoke('record_redo', { reviewId, passed })
    await loadReviewQueue()
  }
  // ...
})
```

**录入交互的关键决定**：错因录入必须嵌入"批改"动作本身（改一题顺手点一个按钮），而不是事后单独填表——独立填表的录入流程在一周内必然废弃，这是同类工具的普遍死因。

---

## 六、实施顺序建议

| 阶段 | 内容 | 验证 |
|---|---|---|
| P1 | 三张表 + `add_wrong_question` / `get_student_mastery` + BKT-lite 纯函数 | Rust 单测：掌握度更新边界用例（全对/全错/蒙对） |
| P2 | 复习调度 SM-2 简化版 + 复习队列页 | 单测：间隔序列 1→3→8；失败重置 |
| P3 | 班级热力图 + 教学盲区检测 | 手动矩阵校验 + ECharts 渲染 |
| P4 | 预警联动两条规则 + comm_log 衔接 | 沿用既有 warning engine 测试模式 |

**Non-goals**：不做拍照 OCR 识别错题、不做自动判分、不做题目内容 NLP 分析——录入负担最小化优先，数据先跑起来。

---

## 七、与现有模块的关系

- 掌握度数据可作为 Track A 模型层的第三条腿（现有：z-score + regression slope + missing rate；新增：mastery）。
- `question_hash` 用题干归一化（去空白/标点）后 hash，支持追踪"同题复发"——复发即复习调度失败的直接证据。
- 全部表在教师本地 `hw.db`，同步策略沿用 hub-p2p 现有 packet 机制，无需新协议。
