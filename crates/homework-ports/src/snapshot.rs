//! 预警快照端口：把「读数据」和「判定」之间的接缝定义成一个可替换的 trait。
//!
//! ## 这条接缝为什么是关键防线
//!
//! 改造前 `LocalWarningEngine` 把 SQL 与判定写在同一个方法里
//! （`evaluate_student` 一边 `query` 一边算分）。后果有两个：
//! 1. 判定逻辑**无法被第二个 driver 复用**——移动端想用 rusqlite，
//!    就只能把判定逻辑再抄一份，抄的那份从此与桌面端漂移。
//!    这就是「双判定源」的结构性成因：它不是纪律问题，是**代码形状**问题。
//! 2. `chrono::Local::now()` 藏在方法体里，测试无法冻结时间，
//!    跨时区行为无法被断言。
//!
//! 拆成三段后：
//! ```text
//!   SnapshotRepository (trait)          ← 唯一允许碰 I/O 的地方
//!          │  produce
//!          ▼
//!   WarningSnapshot (纯数据)  ──►  判定函数（纯计算，无 I/O 无时钟）
//!                                        │
//!                                        ▼
//!                                 Vec<WarningDecision>
//! ```
//! 判定函数只吃 [`WarningSnapshot`]、吐 [`WarningDecision`]，两端共用**同一份代码**。
//! 于是「双判定源」从「要靠纪律避免」变成「类型上不可能」——driver 可以换十个，
//! 判定逻辑只有一份。

use crate::dto::{
    AlertCursor, AlertPage, AssignmentCursor, AssignmentPage, ClassOverview, StudentHistory,
    SubmissionDetail,
};
use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

/// 班级行（判定需要的最小字段集）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassRow {
    pub id: i32,
    pub name: String,
    /// 跨机同步用的班级键。空串时由上层按 `class_id + name` 兜底生成。
    pub class_uid: String,
}

/// 学生行。⚠️ `student_number` 是**班内**唯一，跨班会串档——
/// 任何送中枢的 id 都必须先过 `hub_student_id(class_id, student_number)`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudentRow {
    pub id: i32,
    pub class_id: i32,
    pub student_number: String,
    pub name: String,
}

/// 本机提交行 × 作业信息的合并投影（一次 join 的结果）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubmissionRow {
    /// `assignments.date`，`YYYY-MM-DD`。
    pub date: String,
    pub title: String,
    /// 落库值（`regular` / `homework` / `midterm` / …），由判定层映射成 `WorkType`。
    pub exam_type: String,
    /// 可能为空串（老库没录学科）——空串是一个**合法且必须保留**的桶。
    pub subject: String,
    pub status: String,
    /// 百分制字符串（`"85"`），`None` = 没录成绩。A/B/C 已换算成百分制。
    pub score: Option<String>,
}

/// 同事同步来的远端事件投影（`p2p_remote_events`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteEventRow {
    /// 归一化键 `{date}|{title}`（#83 起不再用裸 `assignment_id`）。
    pub assignment_key: String,
    pub subject: String,
    /// `"grade"` / `"missing"`；其它值忽略。
    pub kind: String,
    pub score: Option<f64>,
    pub max_score: Option<f64>,
    pub work_type: String,
    /// ISO 时间串，日期段取前 10 位。
    pub occurred_at: String,
    /// 发送方 peer id，用于排除自己发的事件。
    pub author: String,
}

/// 一个学生**某一科**的判定输入。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectSnapshot {
    /// 归一化学科键（`"Chinese"` / `""` = 老库未分科）。
    pub subject_key: String,
    /// 按日期升序、已编号（`sequence` 从 1 起）。
    pub records: Vec<ScoreRecord>,
    /// 窗口内缺交次数。
    pub missing_in_window: usize,
    /// 窗口内有记录的作业数（缺交 + 有成绩），缺交率的分母。
    pub assignments_in_window: usize,
}

/// 一条已归一化的成绩记录（不含 `Subject` 枚举，只带原始字面量）。
///
/// 为什么这里放 `work_type: String` 而不是 `WorkType`：
/// 端口层不认识 hub-core 的枚举（依赖方向是 core → ports），
/// 字面量到枚举的映射由 `homework-core` 用 `WorkType::from_str` 单点完成，
/// 认不出的落 `Regular`（与 hub 侧一致）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreRecord {
    pub student_number: String,
    pub subject_raw: String,
    /// 百分制实得分（本机侧固定 100 满分，远端按 `max_score`）。
    pub raw_score: f32,
    pub max_score: f32,
    pub work_type: String,
    /// 从 1 开始，按日期升序。
    pub sequence: usize,
    /// 作业日期 `YYYY-MM-DD`。
    pub date: String,
}

/// 一个学生的完整判定输入（跨科）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudentSnapshot {
    pub student_id: i32,
    pub student_number: String,
    pub by_subject: Vec<SubjectSnapshot>,
    /// 该生本机有提交行的作业归一化键集合（`{date}|{title}`）。
    /// 远端事件命中此集合即视为同一份作业的重复录入，**不双计**（#83）。
    pub local_keys: Vec<String>,
}

/// 一个班的完整判定输入。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassSnapshot {
    pub class: ClassRow,
    /// 跨机同步键：`class_uid` 为空时按 `class_id + name` 兜底。
    pub class_key: String,
    /// 要算的学科，**已按固定序**（语文→数学→英语→其它，空桶最后）排好。
    /// 顺序固定是重算结果稳定的前提。
    pub subjects: Vec<String>,
    pub students: Vec<StudentSnapshot>,
    /// 窗口起点 `YYYY-MM-DD`（含）。由调用方从 [`crate::Clock::days_ago`] 取，
    /// 判定层自己不碰时钟。
    pub since: String,
}

/// 预警判定所需的全部输入。判定函数只认这一个结构。
pub type WarningSnapshot = ClassSnapshot;

/// 待写入的预警（UPSERT）。判定层产出，driver 落库。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningWrite {
    pub student_id: i32,
    /// 稳定 id：`p2p-{class_key}-{student_number}-{subject}-{kind}`。
    /// 重复评估不堆重复行，靠它。
    pub warning_id: String,
    pub reason: String,
    pub severity: String,
    pub status: String,
}

/// 判定产出：本轮**应写入**的预警 + 本轮**应确认**（翻 Acknowledged）的旧 id。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WarningDecision {
    pub upserts: Vec<WarningWrite>,
    /// 本轮不再命中的预警 id（含参数化前的 legacy id）。
    pub acknowledge: Vec<String>,
}

impl WarningDecision {
    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty() && self.acknowledge.is_empty()
    }
}

/// 预警快照的读取端口。
///
/// **异步**签名不是为了「移动端也要异步」，而是为了不强迫 driver 把自己的
/// I/O 藏起来：
/// - 桌面 sqlx 天然异步，包一层 `block_in_place` 会在 current_thread runtime
///   上直接 panic（这是真实踩过的坑），也会在异步上下文里同步阻塞造成死锁风险；
/// - 移动 rusqlite 是同步的，包一层 async 反而是平凡的（直接就地算完返回）。
///
/// 所以「异步」是**两者唯一的公共语言**：driver 各自用最自然的形态实现，
/// 判定层只 await，不感知底层是连接池还是本地文件。
#[async_trait::async_trait]
pub trait SnapshotRepository: Send + Sync {
    /// 班级行；不存在返回 `Ok(None)`。
    async fn class(&self, class_id: i32) -> CoreResult<Option<ClassRow>>;

    /// 该班学生，按学号升序（与既有查询一致，保证输出稳定）。
    async fn students(&self, class_id: i32) -> CoreResult<Vec<StudentRow>>;

    /// 该班 `assignments` 里出现过的**原始**学科字符串（去重前，含空串）。
    async fn subject_raws(&self, class_id: i32) -> CoreResult<Vec<String>>;

    /// 学生所属的本地班级 id；查不到返回 `Ok(-1)`（与既有实现同语义）。
    async fn class_id_of(&self, student_id: i32) -> CoreResult<i32>;

    /// 该生本机 `submissions × assignments` 投影，按 `date ASC, id ASC`。
    async fn local_submissions(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> CoreResult<Vec<SubmissionRow>>;

    /// 远端事件投影，按 `occurred_at ASC`，**已排除** `exclude_author`。
    async fn remote_events(
        &self,
        class_key: &str,
        student_number: &str,
        exclude_author: &str,
    ) -> CoreResult<Vec<RemoteEventRow>>;

    /// UPSERT 一条预警。
    async fn upsert_warning(&self, w: &WarningWrite) -> CoreResult<()>;

    /// 把 `warning_id` 对应的 Open 预警翻成 `Acknowledged`（留痕但圆点变绿）。
    async fn acknowledge_warning(&self, warning_id: &str) -> CoreResult<()>;

    /// 分页读某班的预警。
    ///
    /// ⚠️ **游标语义（两端必须一致，否则翻页会漏行/重复）**：
    /// 先按 `after` 游标定位，再 `ORDER BY student_id ASC, warning_id ASC`，
    /// 取 `limit + 1` 条——多取一条只用于判断「还有没有下一页」，
    /// 不足则 `next = None`。
    ///
    /// 不要改成 `ORDER BY created_at DESC`：同一秒插入的两条预警顺序不定，
    /// 翻页时会漏掉或重复返回——这是分页里最难查的一类bug。
    async fn query_warning_page(
        &self,
        class_id: i32,
        after: Option<AlertCursor>,
        limit: u32,
    ) -> CoreResult<AlertPage> {
        // 默认实现：报「未实现」而不是静默返回空页。
        // 静默空页会让上层的列表看起来「没有预警」，而真相是「这个 driver 没实现读」——
        // 那种 bug 要查很久。宁可启动就红。
        let _ = (class_id, after, limit);
        Err(CoreError::Internal(
            "该 driver 未实现 query_warning_page".into(),
        ))
    }

    // ─────────────────── 读路径：首页 / 作业 / 学生（S3 安卓 UI 用） ───────────────────

    /// 班级首页概览：一次性算好全部计数。
    ///
    /// `today` 由调用方从 [`crate::Clock::today`] 取（业务时区），
    /// 端口层不碰时钟——与 `query_warning_page` 同样的「I/O 层不取时间」纪律。
    /// 预警按 severity 计数时只数 `Open`（待处理），与预警页默认过滤一致。
    async fn class_overview(
        &self,
        class_id: i32,
        today: String,
    ) -> CoreResult<ClassOverview> {
        let _ = (class_id, today);
        Err(CoreError::Internal("该 driver 未实现 class_overview".into()))
    }

    /// 作业列表（含每作业提交/订正计数），游标分页。
    ///
    /// ⚠️ 排序必须是 `(date DESC, id DESC)`，否则 `AssignmentPage::build`
    /// 的游标过滤语义错位（翻页漏行/重复）。
    async fn assignment_page(
        &self,
        class_id: i32,
        after: Option<AssignmentCursor>,
        limit: u32,
    ) -> CoreResult<AssignmentPage> {
        let _ = (class_id, after, limit);
        Err(CoreError::Internal("该 driver 未实现 assignment_page".into()))
    }

    /// 单作业里每位学生的提交快照（作业详情页用）。
    ///
    /// `top_severity` 是该生在本班的预警最高档，无则 `None`；
    /// 调用方按学生 id **已确认属本班**（写评语那种归属闸在别处），
    /// 这里只取展示数据。
    async fn assignment_submissions(
        &self,
        class_id: i32,
        assignment_id: i32,
    ) -> CoreResult<Vec<SubmissionDetail>> {
        let _ = (class_id, assignment_id);
        Err(CoreError::Internal(
            "该 driver 未实现 assignment_submissions".into(),
        ))
    }

    /// 单个学生的完整作业历史 + 顶部统计（学生详情页用）。
    async fn student_history(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> CoreResult<StudentHistory> {
        let _ = (class_id, student_id);
        Err(CoreError::Internal("该 driver 未实现 student_history".into()))
    }

    // ─────────────────── 写路径（两端共用口径，见 writes.rs） ───────────────────

    /// 插入一条作业；`assignment_id = None` 表示自增。
    ///
    /// 返回实际的 `assignment_id`（自增时只有 driver 知道）。
    async fn insert_assignment(&self, a: &AssignmentWrite) -> CoreResult<i32> {
        let _ = a;
        Err(CoreError::Internal("该 driver 未实现 insert_assignment".into()))
    }

    /// 写入/清空一条教师评语。
    ///
    /// ⚠️ `text` 为空串 = **清空（删行）**，不是报错（与桌面端一致）。
    /// 唯一键是 `(student_id, semester)`，**不含 class_id** ——
    /// 学生换班后评语跟着走。
    async fn write_teacher_comment(&self, c: &TeacherCommentWrite) -> CoreResult<()> {
        let _ = c;
        Err(CoreError::Internal(
            "该 driver 未实现 write_teacher_comment".into(),
        ))
    }

    /// 确认某学生确属该班（写评语的归属闸）。
    ///
    /// 提示词 §6：`teacher_id` 绝不来自前端，这里是最后一道闸，
    /// 错误信息**不得**回显资源归属细节（会泄露其他老师的班）。
    async fn ensure_student_in_class(
        &self,
        student_id: i32,
        class_id: i32,
    ) -> CoreResult<()> {
        let _ = (student_id, class_id);
        Err(CoreError::Internal(
            "该 driver 未实现 ensure_student_in_class".into(),
        ))
    }

    /// 新建班级，返回 `class_id`。
    ///
    /// ⚠️ **没有 `teacher_id` 参数**：提示词 §6 硬红线「`teacher_id` 绝不来自前端」。
    /// 班级归属由 driver 从自己的上下文决定——桌面端取登录态，移动端是单机单老师，
    /// 取 `users` 表里第一个账号（没有则先建一个本地默认老师）。
    ///
    /// 默认实现报错（与 `insert_assignment` 等同）：桌面端走它自己的
    /// `DbCommand::AddClass` 写路径，不需要经此端口。
    async fn add_class(&self, name: &str) -> CoreResult<i32> {
        let _ = name;
        Err(CoreError::Internal("该 driver 未实现 add_class".into()))
    }

    /// 批量导入学生（学号, 姓名），返回实际导入条数。
    ///
    /// 与 [`add_class`](SnapshotRepository::add_class) 同理：这是移动端
    /// 首启灌数据用的入口，桌面端走 `DbCommand::ImportStudents`。
    /// 学号在班内唯一，重复学号应报 [`CoreError::Conflict`] 而不是静默跳过。
    async fn import_students(
        &self,
        class_id: i32,
        students: &[(String, String)],
    ) -> CoreResult<usize> {
        let _ = (class_id, students);
        Err(CoreError::Internal(
            "该 driver 未实现 import_students".into(),
        ))
    }

    /// 批量写提交：归并 delta → 事务内读改写。
    ///
    /// ## 为什么归并逻辑在端口层而循环在 driver
    ///
    /// 幂等口径（同一格多个 delta 谁赢、未知字段怎么办、能否清空字段）
    /// 由 [`crate::writes`] 的纯函数决定，两端调用**同一份**——
    /// 那才是「不会漂移」的关键。
    /// 而「开事务、逐格读写、提交」必须贴着 driver
    /// （sqlx 的 `pool.begin()` 与 rusqlite 的 `conn.transaction()` 不通用），
    /// 所以这段由各 driver 各写一遍。
    ///
    /// ⚠️ 循环体必须严格照此形状，否则两端行为分叉：
    /// ```text
    /// for (sid, aid, ds) in merge_deltas(deltas)   // 共享的归并（writes.rs）
    ///     cur = get_submission(sid, aid) 或 default_submission()
    ///     next = ds.iter().fold(cur, |acc, d| acc.apply_delta(d))
    ///     upsert_submission(sid, aid, next)        // 全字段覆盖
    /// commit
    /// ```
    /// 注意：两端都**不在**这里重算预警——重算由调用方在事务提交后
    /// 单独触发（桌面端还要顺带广播 P2P，混进事务会拖长锁持有时间）。
    async fn save_submissions_bulk(
        &self,
        _class_id: i32,
        _deltas: &[crate::writes::SubmissionDelta],
    ) -> CoreResult<()> {
        Err(CoreError::Internal(
            "该 driver 未实现 save_submissions_bulk".into(),
        ))
    }
}

/// 作业写入（两端共享的入参）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssignmentWrite {
    pub class_id: i32,
    /// `YYYY-MM-DD`。
    pub date: String,
    /// 学科（中文名或英文名都认）。
    pub subject: String,
    pub title: String,
    /// `exam_type` 字面量（`regular` / `homework` / `mock` / …）。
    pub exam_type: String,
    // ⚠️ **刻意没有 `max_score` 字段**：`assignments` 表里根本没有这一列
    // （见 `migrations/20260101000000_init.sql`），满分恒为 100。
    // 我一开始凭空假设有这列，插入直接失败；
    // 桌面端 `db/worker.rs::CreateAssignment` 的 SQL 也印证了这点。
    // （`ScoreRecord.max_score` 那一列是给**远端 P2P 事件**用的，含义不同，
    //  别混淆——本机作业一律按 100 满分归一化。）
}

/// 评语写入（两端共享的入参）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeacherCommentWrite {
    pub student_id: i32,
    /// 仅用于归属校验，**不参与唯一键**（换班后评语跟着走）。
    pub class_id: i32,
    pub semester: String,
    /// 空串 = 清空（删行）。
    pub text: String,
    pub author: String,
    /// 由 `Clock` 提供的 RFC3339 时间戳 —— **不用墙钟**。
    ///
    /// ⚠️ 桌面端旧实现用的是 `chrono::Local::now()`，那是设备时区：
    /// 同一份操作在两端跑会记下不同时刻的时间。虽然 `teacher_comments`
    /// 不参与判定，但会让「两端数据完全一致」这条验收在数据层面失败。
    pub now: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_is_json_roundtrippable() {
        // 契约测试要逐字节比对两端 JSON，所以快照必须无 Map 序问题、
        // 无浮点 NaN（serde_json 会把 NaN 序列化成 null，破坏可比性）。
        let s = ClassSnapshot {
            class: ClassRow { id: 1, name: "五(3)".into(), class_uid: "c-1".into() },
            class_key: "c-1".into(),
            subjects: vec!["Chinese".into(), "".into()],
            students: vec![StudentSnapshot {
                student_id: 7,
                student_number: "0001".into(),
                by_subject: vec![SubjectSnapshot {
                    subject_key: "Chinese".into(),
                    records: vec![ScoreRecord {
                        student_number: "0001".into(),
                        subject_raw: "语文".into(),
                        raw_score: 85.0,
                        max_score: 100.0,
                        work_type: "regular".into(),
                        sequence: 1,
                        date: "2026-10-01".into(),
                    }],
                    missing_in_window: 1,
                    assignments_in_window: 2,
                }],
                local_keys: vec!["2026-10-01|课时练习".into()],
            }],
            since: "2026-09-19".into(),
        };
        let js = serde_json::to_string(&s).unwrap();
        let back: ClassSnapshot = serde_json::from_str(&js).unwrap();
        assert_eq!(s, back);
        // 重复序列化必须逐字节相同（否则「比对 JSON」这种验收手段本身不可靠）
        assert_eq!(js, serde_json::to_string(&back).unwrap());
    }

    #[test]
    fn decision_json_is_stable() {
        let d = WarningDecision {
            upserts: vec![WarningWrite {
                student_id: 7,
                warning_id: "p2p-c-1-0001-Chinese-drop".into(),
                reason: "语文：最近成绩 70 分，较上次下滑 15 分（阈值 10）".into(),
                severity: "High".into(),
                status: "Open".into(),
            }],
            acknowledge: vec!["p2p-c-1-0001--model".into()],
        };
        let js = serde_json::to_string(&d).unwrap();
        assert!(js.contains("\"severity\":\"High\""));
        let back: WarningDecision = serde_json::from_str(&js).unwrap();
        assert_eq!(d, back);
        assert!(!d.is_empty());
        assert!(WarningDecision::default().is_empty());
    }
}
