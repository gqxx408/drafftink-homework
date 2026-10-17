# hw-tracker 学期总评设计（2026-10-02）

> 状态：**P0 已实施**（2026-10-02），P1+ 待排期
> 前提：egui 桌面版（apps/desktop）已于 2026-10-02 删除，Tauri + Vue 版是唯一桌面端。本设计按此现状编写。
> 合规依据：教育部《义务教育质量评价指南》（2021-03-18 印发）；《关于加强义务教育学校考试管理的通知》（教育部办公厅，2021-08-30）

---

## 0. 产品决策（用户确认，与最初建议不同）

| 决策项 | 用户选择 | 与原建议的差异 |
|---|---|---|
| 百分位表述 | **保留**"超过了 xx% 的同学" | 原建议因合规考虑主张移除 |
| 期中期末呈现 | **用分数**，不转等级 | 原建议按教育部"4-5 级等级评价"设计 |

§1 的合规提醒**仍记录在案**，但不作为本次实现约束。若报告要发给学校/家长，这两点需教师自行判断——"超过了 xx% 的同学"属于相对位置（百分位）而非名次；分数呈现则是家校沟通中的常见做法。

---

## 1. 合规提醒（供教师判断，非实现约束）

| 提醒 | 来源 | 说明 |
|---|---|---|
| 不公布考试成绩和排名 | 《评价指南》学校办学质量评价考查要点 | 本报告是**单份**发给单个学生家长，不是排名榜；建议不批量群发 |
| 期中期末考试实行等级评价，一般分 4 至 5 个等级 | 《考试管理通知》第四条 | 本项目选择用分数。若学校要求等级，需在 `GradeBand` 落地后切换 |
| 加强作业管理、作业难度不能超纲超标 | 《评价指南》五项管理 | 总评只汇总已布置作业，不生成题目 |

**若学校对"排名"界定严格**：可只保留"高于/持平/低于班均"三档区间表述，改动点在 `report/mod.rs` 的 `make_comment` 与 `semester_pdf.rs` 的 `composite_summary`。

---

## 2. 数据可获得性盘点

### 2.1 现有 hw.db 能支撑的

| 报告内容 | 数据来源 | 状态 |
|---|---|---|
| 提交率 / 补交 / 免做 | `submissions.status` | 已有（分母已排除免做） |
| 订正完成率 | `submissions.correction_status` | 已有（二次订正已补计） |
| 成绩趋势 | `assignments.date` + `submissions.score` | 已有（已做难度归一化） |
| 期中/期末分数 | `assignments.exam_type` + `ExamAggregate` | **本轮新增** |
| 六维综合得分 + 班内百分位 | `compute_class_percentiles` | **本轮新增** |
| 知识点掌握度 | `kp_mastery` + `get_student_mastery()` | 零成本（待接入报告） |
| 错因分布 | `wrong_questions.error_cause` | 表有，缺按学生的 list 函数 |
| 预警状态 | `local_warnings.status/severity` | 有（无真时间线） |
| 学期 | `classes.semester` | 列存在，`export_pdf` 已回落读该列 |

### 2.2 仍需新建的

| 缺什么 | 为什么必须有 | 建议 |
|---|---|---|
| 教师期末评语 | 现在只有模板自动生成的 `overall_comment` | 新表 `comments` |
| 学生自评 | 评价指南把"学生述评"列为阶段性评价方式 | 同表，`kind='self_reflection'` |
| 家长反馈 | 报告有签字栏却无处记录家长回音 | 同表，`kind='parent_feedback'` |
| 考试权重表 | 六维用固定权重 `DIMENSION_WEIGHTS`，不可按班配置 | 新表 `exam_weights` |
| 期中独立类型 | `ExamType::Final` 标签是"期末考"，无独立"期中" | **P1 待做** |
| 报告导出历史 | 不知道哪些学生已导出过 | 可选 |

**不要建的**：attendance 出勤、作业用时——项目无采集入口，建表就是空壳。这两个维度在报告里应显式标注"未采集"，而不是补 0。

---

## 3. A. 学生个人报告页（家长可见）—— 当前实现

| 区块 | 内容 | 状态 |
|---|---|---|
| 抬头 | 班级 / 姓名 / 学号 / **学期** | 已实现（学期读 DB，空则回落年份） |
| **总结论行** | **六维加权综合得分 + 超过了班内 xx% 的同学** | **本轮新增** |
| 总评文字 | 模板自动生成 + 百分位句 | 已实现 |
| 作业明细 | 最近 4 次：日期/作业/成绩/等第/订正 | 已有 |
| **考试分数** | **期中/期末/模考的分数 + 班均** | **本轮新增** |
| 六边形雷达图 | 六维个人 vs 班均 | 已有 |
| 维度明细表 | 两列各 3 行：维度/个人/班均/超越 | 已实现（"领先率"改名"超越"） |
| 注意事项 | 数据驱动的告警项 | 已有 |
| 家长签字栏 | 签字 + 日期 | 已有 |

### 3.1 六维权重

`DIMENSION_WEIGHTS = [22, 22, 24, 14, 12, 6]`
（提交率 / 订正完成率 / 成绩水平 / 进步幅度 / 作业规范度 / 缺交控制）

**过程维度占 58 分**。理由：教育部《评价指南》要求"强化过程评价"，且本项目数据里过程记录远比考试分可靠——作业提交/订正是每次都有的事实，考试只有两次。把权重压向过程，也顺带抑制了"一次考差拖低整学期评价"。

综合得分对**无成绩的学生**做权重归一：跳过成绩维度、用剩余权重重新归一，避免"过程全勤但缺考"被算成最低分（数据缺失 ≠ 表现差）。

### 3.2 百分位口径

`percentile_above(peers, mine) = 低于自己的同侪数 / (同侪数 − 1) × 100`

| 场景 | 结果 |
|---|---|
| 全班最高 | 100% |
| 全班最低 | 0% |
| 并列最高（2 人并列） | 两人同为该组末尾位置，不虚高 |
| 单人或无人可比 | 100（文案层改写为"高于全班平均"） |

三个刻意的设计取舍：

1. **分母不含自己** —— 否则 45 人班第一名只得 97，读起来像 bug；
2. **全程 f32** —— 旧实现是整数运算，展示时又四舍五入，误差叠加；
3. **并列时同分不互相计入"被超越"** —— 与 Excel `PERCENTRANK.INC` 取向一致。

---

## 4. B. 班级教学质量页（教师内部）—— P3 待做

| 区块 | 内容 | 数据来源 |
|---|---|---|
| 成绩分布直方图 | 分档人数，不逐人列出 | `submissions.score` 分档 |
| 共性薄弱知识点 top10 | 全班错因聚类，标 `is_systemic` | `get_class_heatmap()` 现成 |
| 预警闭环清单 | 仍 Open 的预警学生 + 已沟通标记 | `local_warnings` + `comments` |
| 下学期教学建议 | 规则生成初稿，教师改 | 待实现 |

---

## 5. 本轮已修的口径 bug

| # | Bug | 状态 |
|---|---|---|
| 1 | `二次订正` 漏计 → 订正完成率虚高 | 已修 |
| 2 | `avg_score` 未难度归一化 → 模考虚高分污染成绩水平与进步幅度 | 已修（复用 `WorkType::difficulty_factor`） |
| 3 | 前后半学期按作业数对半 → 改按日期中点 | 已修（`split_by_date`） |
| 4 | `score_to_percent` 只认 A/B/C，老师写"优/良"静默丢分 | 已修（补中文等第 + D） |
| 5 | 免做计入提交率分母 | 已修 |
| 6 | 学期硬编码 `"2026 春季学期"` | 已修（改参数 + 读 DB） |
| 7 | `lead_rate` 第一名只得 97（分母含自己 + 整数截断） | 已修 |
| 8 | 中文字体文件缺失 | **未修**（回落系统 simhei 正常，应随包分发） |
| 9 | `Subject::Chinese` 硬编码 | **未修**（多学科班级仍失真） |

**A/B/C/D 分数映射保持不变**（90/75/60）：该值被预警引擎的下滑阈值（10 分）隐式依赖，改它会让历史数据与预警阈值失配。要调应单独立项。

---

## 6. 渲染实现路线

已采用**纯 Rust 手绘**：复用 `semester_pdf.rs` 现有的 `draw_web` / `polar_pt` / `draw_wrapped` 基建。

echarts 出图 + Rust `Image::from_bytes` 嵌图留作后续升级，前提是 Vue 端报告预览页先做出来。

---

## 7. Vue 端接入（已接线）

| 位置 | 内容 |
|---|---|
| `apps/desktop-tauri/src/main.rs` | `export_semester_pdf` 命令（归属校验 → 渲染 → **原生另存为对话框** → 落盘） |
| 同上 | `reveal_path` 命令（资源管理器打开所在目录并选中文件） |
| `apps/desktop-tauri/capabilities/default.json` | 加 `dialog:allow-save` + `opener:allow-reveal-item-in-dir` |
| `apps/desktop-vue/src/api/tauri.ts` | `exportSemesterPdf(classId): Promise<string \| null>`、`revealPath(path)` |
| `apps/desktop-vue/src/views/GradesView.vue` | 工具栏「学期总评 PDF」按钮 + 可点击的「打开所在文件夹」提示 |

**依赖**：`tauri-plugin-dialog 2.8.1`、`tauri-plugin-opener 2.7.0`（本地 cargo 缓存已有，可离线安装）。

### 7.1 保存到本地：三处设计取舍

1. **先渲染再问路径**：PDF 排版要 1~2 秒，先渲染再弹对话框，
   用户能在等待期间就把位置选好；反过来先问路径再渲染，
   会遇到"选好了才发现根本导不出（无成绩/无学生）"却已建了空文件的情况。
2. **取消 = 不落盘**：返回 `None`，前端显示"已取消导出"。
   不做"取消也默默存到默认目录"——那会让用户以为没保存，实际多出一个文件。
3. **默认文件名过滤 Windows 非法字符**：`/\:*?"<>|` 全部替换为 `_`，
   否则班级名带斜杠时保存对话框直接报错。

**未保存保护**：有脏数据时按钮禁用并提示"请先保存再导出"——
报告读的是数据库里的分数，用未保存的脏矩阵导出会让报告数字与界面不一致。

**浏览器预览模式**：`exportSemesterPdf` 直接抛错而非返回 `null`——
`null` 的语义是"用户在对话框点了取消"，混淆会显示错误提示。

---

## 7.2 文件交互已统一（2026-10-02 完成）

改造前同一页面有三条**不一样**的文件交互路径：

| 路径 | 改造前 | 改造后 |
|---|---|---|
| 导出总评 PDF | 后端原生「另存为」 | 不变（范式基准） |
| 导出 Excel | 自动写 `data/exports/` 只回显一行路径 | 原生「另存为」，取消不落盘 |
| 导入名单 | 网页 `<input type="file">` + FileReader → base64 经 IPC | 原生「打开文件」，Rust 侧 `fs::read` 直接读盘 |

统一后的共同语义（前端三处代码同源）：

1. **取消 = `null`**：不落盘、不落半成品、不回显任何路径；前端统一显示"已取消"。
2. **先渲染/解析到位，再问路径**：避免"选好位置才发现这个班没成绩"留下空文件。
3. **默认文件名统一过滤 Windows 非法字符** `/\:*?"<>|` → `_`，
   由 `default_file_name(prefix, class_name, ext)` 一个函数出（PDF 与 Excel 共用）。
4. **保存后可直接「打开所在文件夹」**：`reveal_path` 命令在提示行可点击，
   PDF 与 Excel 两条路都一样。
5. **浏览器预览模式一律抛错**（不返回 `null`）：`null` 只表示"用户取消"，
   混淆会让老师误以为已经保存。

**踩坑记录**：`tauri-plugin-dialog` 2.x 里"打开文件"的入口叫 `blocking_pick_file()`
（和 `blocking_save_file()` 一对），**没有** `blocking_open_file()`，写错直接编译不过；
trait 方法也要走 `DialogExt::dialog(&app).file()...`，不能写 `DialogExt::file(&app)`。

`capabilities/default.json` 权限相应补齐 `dialog:allow-open`。

---

## 8. 数据模型新增（P1 待做）

```sql
-- 20261002000000_report_tables.sql
CREATE TABLE IF NOT EXISTS comments (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  student_id   INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
  class_id     INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
  semester     TEXT    NOT NULL,
  kind         TEXT    NOT NULL CHECK (kind IN ('teacher_comment','self_reflection','parent_feedback')),
  rubric_json  TEXT,   -- 五维星级 {"morality":2,"intellect":3,"physique":2,"aesthetic":2,"labor":2}
  text         TEXT    NOT NULL DEFAULT '',
  author       TEXT,
  created_at   TEXT    NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at   TEXT,
  UNIQUE (student_id, semester, kind)
);

CREATE TABLE IF NOT EXISTS exam_weights (
  class_id   INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
  exam_type  TEXT    NOT NULL,
  weight     REAL    NOT NULL DEFAULT 1.0,
  PRIMARY KEY (class_id, exam_type)
);
```

配套（**`ExamType::Midterm` 已于 2026-10-02 落地**）：

- `crates/homework-core/src/db/models.rs`：`ExamType` 加 `Midterm`，
  **`ALL`（6→7）/`as_str`（`"midterm"`）/`label`（`"期中考试"`）/`FromStr`（认 `midterm`｜`期中`｜`期中考试`）/menu_label/is_exam` 五处同步**；
  单测 `test_midterm_variant_roundtrip` 锁定落库值不串到 `final`/`competition`。
- `crates/hub-core/src/warning_model.rs`：`WorkType` 加 `Midterm`，`difficulty_factor() == 1.0`
  （**与 `Final` 同级**——否则均分/趋势线里期中和期末不能排在同一条序列上比较），
  `as_str` = `"midterm"`、`FromStr` 认得、`is_exam() == true`。
- `crates/homework-core/src/hub/mod.rs`：`exam_type_to_work_type(Midterm) → WorkType::Midterm`
  （唯一转换点），单测追加"期中系数必须等于期末"。
- `apps/desktop-vue/src/types.ts`：`EXAM_TYPES` 插在 `mock` 与 `final` 之间（**索引 4**），
  保住 `GradesView.vue` 里 `EXAM_TYPES[1]` = 回家作业的默认值；`final` 标签由"期中/期末"改为"期末考"。

端到端验证：`facade::test_export_pdf_percentile_and_exam_scores` 里 2026-04-20 那次
已改为 `ExamType::Midterm`，`exams.len() == 3` 且成绩表能单独列出"期中考试"一行。

### 8.1 评语表：2026-10-03 落地（与上文 DDL 有意不同）

上文 §8 的 `comments` 表本轮**没有照搬**，实际落的是
`crates/homework-core/migrations/20261003000000_teacher_comments.sql` 的 `teacher_comments`。
差异都是「先做最小可用、把扩展留成改索引而不是改表」的思路：

| 项 | 上文建议 | 实际落地 | 为什么 |
|---|---|---|---|
| 表名 | `comments` | `teacher_comments` | `comments` 太泛，将来「订正批注 / 听课记录」都会想占用它 |
| 唯一键 | `(student_id, semester, kind)` | `(student_id, semester)` | 本期只有一类评语；键里去掉 `class_id` 是**刻意的**——学生换班后评语要跟着走，不能因转班清空一学期的文字 |
| `class_id` | 参与 | 保留，仅作归属标记 | 鉴权要「学生确属该班」+ P2P 按班过滤，但不参与唯一性 |
| `kind` | `CHECK (kind IN (三类))` | `TEXT NOT NULL DEFAULT 'teacher'` | 本期只启一类，CHECK 三值会把扩展钉死；将来开放另两类只需再加一个 `(student_id, semester, kind)` 唯一索引 |
| `rubric_json` | 五维星级 | 不做 | 等级评价开关没排进本期（见 §9 P1） |

配套改动与口径：

- `db/models.rs`：加 `TeacherComment`（`FromRow` + `Serialize`，camelCase）。
- `commands/facade.rs`：`resolve_semester`（学期名唯一来源）、`list_semester_comments`、
  `get_teacher_comment`、`upsert_teacher_comment`（blank = 清空删行；学生归属闸；
  `MAX_COMMENT_LEN = 300` 上限）；`export_pdf` 批量拉全班评语按 `student_id` 注入，
  避免逐生 N+1。
- `report/semester_pdf.rs`：`SemesterReport` 加 `teacher_comment`，在「注意事项」与
  「家长签字栏」之间渲染「教师寄语」；家长签字栏按寄语占的行数顺延（上限 `FOOTER_TOP_MAX`）。
- Tauri 命令 `get_teacher_comment` / `save_teacher_comment`；Vue `GradesView` 工具条
  「学期评语」按钮 → 一次只处理一个学生的面板（不做整班批量面板，用户 2026-10-03 拍板）。

> **踩过的坑**：`classes.semester` 列一直存在但从来没人写过它。评语必须按学期归属，
> 若报告侧与评语侧各写一套回落（一个写 "2026 学期"、一个留空），就会出现
> 「评语存进 A 学期、报告画在 B 学期」的静默错位。故抽出 `resolve_semester` 作为唯一来源。

---

## 9. 分期实施

| 期 | 内容 | 状态 |
|---|---|---|
| **P0** | 百分位算法修正 + 综合得分 + 期中期末分数 + 口径 bug 修复 + Tauri/Vue 接线 | **已完成** |
| **P0+** | 文件交互统一（导入/导出 Excel 走原生对话框，取消不落盘）+ `ExamType::Midterm` 贯穿内核与前端 | **已完成（2026-10-02）** |
| **P1** | 评语表 + 评语录入 + 报告渲染「教师寄语」 | **已完成（2026-10-03）**：`teacher_comments` 表 + 单学生录入面板 + PDF 寄语栏 + 签字栏顺延 |
| **P1-** | 等级评价开关（五维星级 `rubric_json`） | 未做——不阻塞出报告，等 UI 设计收敛 |
| **P2** | 折线趋势图 + 错因分布进报告 + 掌握度雷达 + `exam_weights` 可配权重 | 待排期 |
| **P3** | 班级教学质量页 | 待排期 |
| **P4** | 中文字体随包分发 + 使用说明更新 | 待排期 |

---

## 10. 自检清单

- [x] 综合得分用六维加权，过程维度权重过半
- [x] 百分位：全班第一名 100%、最后一名 0%（有单测锁定）
- [x] 并列时不虚高
- [x] 无成绩的学生不被当作最低分（权重归一）
- [x] 期中期末用分数呈现，并排给班均
- [x] 考试分数做难度归一化（模考 0.85 系数生效）
- [x] 二次订正计入订正完成率
- [x] 提交率分母排除免做
- [x] 学期从 DB 读，不再硬编码
- [x] Tauri 命令带归属校验，Vue 有入口
- [x] 未保存时禁止导出
- [x] 文件交互统一：导入 / 导出 Excel / 导出 PDF 三条路都是原生对话框，取消 = 不落盘
- [x] 新增 `ExamType::Midterm`，与 `Final` 同级且落库串独立（`midterm`）
- [x] 教师寄语可写可空：空则「教师寄语」整块省略（连标题都不画），不印空框
- [x] 家长签字栏随寄语占的行数顺延（上限 `FOOTER_TOP_MAX`），寄语写满也不撞版
- [x] 评语唯一键 `(student_id, semester)`：一人一学期一段话，覆盖写而非新增；换班不丢
- [x] 评语读写都过双重闸：班级归属（`assert_class_owner`）+ 学生确属该班
- [x] 空白文本 = 清空（删行），不留空壳污染报告
- [x] 学期名单一来源 `resolve_semester`，评语与报告不会错位到不同学期
- [ ] 五维星级等级评价开关（P1-，未做）
- [ ] 中期/期末评语的「自我反思 / 家长反馈」两类（`kind` 扩展，加唯一索引即可）
- [x] `cargo clippy --workspace --all-targets -- -D warnings` 0 error
- [x] `cargo test --workspace` 全绿
- [ ] 中文字体随包分发（当前回落系统 simhei）
- [ ] `Subject::Chinese` 硬编码未修（多学科班级仍失真）
