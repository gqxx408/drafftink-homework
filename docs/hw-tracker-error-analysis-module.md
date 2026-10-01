# hw-tracker 错题分析模块设计

> 定位：补齐预警引擎的"归因层"——成绩/缺交预警回答**谁出问题**，错题分析回答**卡在哪个知识点、什么类型的错**。
> 技术边界：纯教师本地功能（hw.db），不引入新依赖；班级级聚合可复用现有 gossipsub 同步通道。

---

## 一、目标与非目标

**目标（本期）**
1. 教师低摩擦录入错题（逐题标记，30 秒/生/次）；
2. 三个分析视图：单生错题画像 / 班级知识点错误率 / 知识点掌握趋势；
3. 错题重做闭环（错题本导出 + 间隔重提提醒）；
4. 与预警引擎联动：同知识点反复出错升级预警。

**Non-goals（明确不做，防蔓延）**
- ❌ 拍照 OCR 自动识别错题（二期评估）
- ❌ 自动组卷/变式题生成（需要题库，远期）
- ❌ 学生端自主提交错题（学生无账号，保持教师单侧录入）

---

## 二、数据模型

### 2.1 SQLite schema（hw.db 新增 4 表）

```sql
-- 知识点（支持两级：章-节，够了不搞无限树）
CREATE TABLE knowledge_points (
    id          TEXT PRIMARY KEY,          -- uuid
    subject     TEXT NOT NULL,             -- 语/数/英...
    name        TEXT NOT NULL,
    parent_id   TEXT,                      -- NULL = 一级（章）
    sort_order  INTEGER NOT NULL DEFAULT 0
);

-- 题目（轻量，不存题干全文，存定位信息）
CREATE TABLE questions (
    id          TEXT PRIMARY KEY,
    homework_id TEXT NOT NULL,             -- 关联某次作业
    seq_no      INTEGER NOT NULL,          -- 第几题
    kp_ids      TEXT NOT NULL,             -- 关联知识点，JSON 数组 ["<uuid>",...]
    max_score   REAL NOT NULL DEFAULT 0
);

-- 错题记录（核心表）
CREATE TABLE error_records (
    id            TEXT PRIMARY KEY,
    student_id    TEXT NOT NULL,
    question_id   TEXT NOT NULL,
    error_type    TEXT NOT NULL,           -- 见 2.2 枚举
    lost_score    REAL NOT NULL DEFAULT 0,
    corrected     INTEGER NOT NULL DEFAULT 0,   -- 是否已订正 0/1
    redo_ok       INTEGER,                 -- 重做结果: NULL=未重做, 0=错, 1=对
    note          TEXT,                    -- 教师备注（如"二次根号漏负号"）
    created_at    TEXT NOT NULL            -- RFC3339
);

-- 重提计划
CREATE TABLE redo_plans (
    id           TEXT PRIMARY KEY,
    student_id   TEXT NOT NULL,
    question_id  TEXT NOT NULL,
    due_date     TEXT NOT NULL,            -- 下次重做日期
    attempt      INTEGER NOT NULL DEFAULT 1,
    status       TEXT NOT NULL DEFAULT 'pending'  -- pending/done/expired
);
```

索引：`error_records(student_id)`、`error_records(question_id)`、`redo_plans(status, due_date)`。

### 2.2 错误类型枚举（固定六类，教学实测够用）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorType {
    Concept,      // 概念性错误：不会，知识缺口
    Method,       // 方法错误：思路对但解法选择/步骤错
    Careless,     // 粗心失误：会做但算错/抄错
    Misread,      // 审题错误：看错条件/答非所问
    Blank,        // 空白未作答：放弃或时间不够
    Partial,      // 过程对结果错/步骤分丢失
}
```

> 设计理由：教师实际归因就是这六类；`Concept + Method` 属"真不会"（需要教学干预），`Careless + Misread` 属"习惯问题"（需要训练干预），`Blank` 单列因为它是态度信号，与缺交预警同源。分析时按这三组聚合，比平铺六类更有教学含义。

---

## 三、录入流程（低摩擦是生死线）

录错题最大的敌人是工作量，交互按"**批改即录入**"设计：

1. 教师批改完一次作业，进入该作业的**录分页**（已有流程）；
2. 新增"错题标记"列：点击某生某题 → 弹出轻量选择条 `[概念|方法|粗心|审题|空白|过程]` + 可选备注；
3. 题目→知识点的映射**按题配置一次**（`questions.kp_ids`），同题全班复用，不需逐生标注知识点；
4. 支持批量操作：选中多人 → 统一标记同一题同一错误类型。

预估摩擦：一个 40 人班级、8 题作业，熟练后录入约 5–8 分钟。

---

## 四、三个分析视图

### 4.1 单生错题画像

- 错误类型占比饼图（按三组聚合：真不会 / 习惯 / 态度）；
- 高频错知识点 Top 5（近 30 天）；
- 订正完成率 = 已订正 / 应订正；
- 重做正确率 = `redo_ok=1` / `redo_ok IS NOT NULL`（重做仍错 → 该知识点真缺口）。

### 4.2 班级知识点错误率排行

```
错误率(知识点k) = sum(该知识点错题人次) / (涉及该知识点的题 × 应作答人数)
```

- 按错误率降序展示 Top 10，直接作为**讲评课重点**依据；
- 下钻：点开知识点 → 看错误类型分布（全班都在"概念"错 → 需要重讲；分散在"粗心" → 只需提醒）。

### 4.3 知识点掌握趋势

- 横轴时间、纵轴单知识点错误率，观察某章讲评后错误率是否回落；
- 单生版：某知识点近 5 次涉及作业的对错序列，判断"讲过就忘"还是"一直没懂"。

---

## 五、与预警引擎联动（hub-core）

新增三条规则，复用现有 Track B/C 显式规则架构与分级器：

| 规则 | 阈值（warning_rules 新参数） | 级别 |
|---|---|---|
| 同知识点反复错 | 同一知识点 14 天内错 ≥ 3 次 | 🟠 预警 |
| 真不会型主导 | 近 10 次错题中 Concept+Method 占比 ≥ 60% 且订正率 < 50% | 🟠 预警 |
| 空白率异常 | 近 2 次作业 Blank 占比 ≥ 30% | 🔴 紧急（与缺交/消极状态同源，可叠加升级） |

```toml
# warning_rules 新增默认参数
kp_repeat_error_window_days = 14
kp_repeat_error_threshold = 3
concept_method_ratio_threshold = 0.6
correction_rate_threshold = 0.5
blank_ratio_threshold = 0.3
```

去噪沿用既有机制：7 天静默期、冷启动（错题样本 < 5 条不触发）、教师手动忽略。

---

## 六、错题重做闭环

1. 订正后自动生成 `redo_plans`，间隔策略取最简版：**3 天 → 7 天 → 14 天**，重做正确则闭环，错误则进入下一间隔；
2. GUI 首页新增"今日重提"卡片：按 `due_date = today AND status='pending'` 列出学生+题目清单；
3. 错题本导出：按学生导出 Markdown（题目定位 + 错误类型 + 备注 + 重做记录），或按知识点导出班级版（给讲评课用）。

> 有意不做自动变式出题——当前没有题库来源，导出错题本让教师人工布置重做，是现阶段唯一诚实可用的闭环。

---

## 七、UI（egui 0.28.1，三处改动）

| 位置 | 内容 |
|---|---|
| 录分页 | 每题新增"错题标记"入口 + 批量标记模式 |
| 左侧导航 | 新增"错题分析"页：三个 Tab（单生画像 / 班级排行 / 趋势） |
| 首页 | "今日重提"卡片 + 新触发的错题类预警条目 |

---

## 八、与 P2P 同步的关系

- 错题明细（含学生姓名的 `error_records`）**留在 hw.db 教师本地**，不进 gossipsub——学生错题细节属于教师私有数据，无需对等同步；
- 仅同步班级级聚合（知识点错误率，不含个人标识），供多教师同班协作时对齐讲评重点；复用现有 packet 结构加一个 payload 类型即可，前端为 `hub-core` 的 warning engine 输入增加一个接口。

---

## 九、实施分期

| 期次 | 内容 | 验收 |
|---|---|---|
| Round 1 | 4 表 schema + 枚举 + 录分页错题标记（含批量） | 录入→SQLite 落库，clippy 0 warnings |
| Round 2 | 三个分析视图 + 错题本 Markdown 导出 | 手动测试矩阵 + 截图比对 |
| Round 3 | redo_plans 闭环 + "今日重提"卡片 | 间隔重提日期正确推进 |
| Round 4 | hub-core 三条错题预警规则 + 分级器接入 + 班级聚合 P2P payload | e2e 烟测扩展 1–2 步错题链路，700+ 绿测不退化 |
