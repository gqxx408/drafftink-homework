//! 数据模型：一个结构体对应数据库里的一张表。
//!
//! 大白话：`sqlx::FromRow` 会帮我们把数据库里的一行数据，自动“翻译”成一个结构体，
//! 这样代码里就可以直接写 `class.name` 而不是手动去抠数据库的每一列。

use serde::Serialize;
use sqlx::FromRow;
use std::str::FromStr;

/// 作业/考试类型。给成绩归一化与预警判定提供语境：不同难度的考试不能直接比分数，
/// 所以同步成绩到中枢时要带一个类型标签（如模考分数偏高，按 0.85 打折再比较）。
///
/// 字符串形式与中枢约定一致：
/// - `"regular"` → 常规作业/考试（难度系数 1.0）
/// - `"homework"` → 回家作业。中枢侧对应 `WorkType::Homework`：难度系数 1.0（与常规同级），
///   但因**无人监考**不计入考试均分，同时参与"作业 vs 考试"的一致性提示。
/// - `"quiz"`    → 随堂测
/// - `"mock"`    → 模考
/// - `"midterm"` → 期中考试
/// - `"final"`   → 期末考试
/// - `"competition"` → 竞赛
///
/// ⚠️ 新增变体时必须同时更新 `ALL`／`as_str`／`label`／`FromStr` 四处，
/// 尤其 `ALL` 的长度要与枚举数一致（下拉框从 `ALL` 渲染）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExamType {
    Regular,
    /// 回家作业：老师日常最常用的类型。
    Homework,
    Quiz,
    Mock,
    /// 期中考试：与期末同级（难度系数 1.0），独占一个变体以便从
    /// 学期总评的考试小节里单独列一行（"期中考试"而不是笼统的"期末考"）。
    Midterm,
    Final,
    Competition,
}

impl ExamType {
    /// 全部取值，供下拉框按固定顺序展示。
    pub const ALL: [ExamType; 7] = [
        ExamType::Regular,
        ExamType::Homework,
        ExamType::Quiz,
        ExamType::Mock,
        ExamType::Midterm,
        ExamType::Final,
        ExamType::Competition,
    ];

    /// 中枢约定的字符串形式（全小写，落库也是它）。
    pub fn as_str(&self) -> &'static str {
        match self {
            ExamType::Regular => "regular",
            ExamType::Homework => "homework",
            ExamType::Quiz => "quiz",
            ExamType::Mock => "mock",
            ExamType::Midterm => "midterm",
            ExamType::Final => "final",
            ExamType::Competition => "competition",
        }
    }

    /// 界面展示用的中文标签。
    pub fn label(&self) -> &'static str {
        match self {
            ExamType::Regular => "常规",
            ExamType::Homework => "回家作业",
            ExamType::Quiz => "随堂测",
            ExamType::Mock => "模考",
            ExamType::Midterm => "期中考试",
            ExamType::Final => "期末考",
            ExamType::Competition => "竞赛",
        }
    }

    /// 下拉框选项文案：比 [`ExamType::label`] 多一个图标（回家作业是日常主项，给点存在感）。
    pub fn menu_label(&self) -> &'static str {
        match self {
            ExamType::Homework => "回家作业 ✏️",
            other => other.label(),
        }
    }

    /// 是否算"考试"（有监考、可信度较高）。
    ///
    /// 与中枢 `WorkType::is_exam()` 保持一致：回家作业与随堂测都**不算**考试，
    /// 因此不进考试均分，但要参与"作业明显好于考试"的一致性提示。
    pub fn is_exam(&self) -> bool {
        matches!(
            self,
            ExamType::Regular
                | ExamType::Mock
                | ExamType::Midterm
                | ExamType::Final
                | ExamType::Competition
        )
    }
}

impl std::fmt::Display for ExamType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// "mock" → ExamType::Mock；识别不了的回退成 Regular（对旧数据友好，不报错）。
///
/// 除中枢约定的英文串外，也认老师可能直接写的中文（"回家作业"），
/// 便于从表格/配置里手工录入时不至于被当成常规作业。
impl std::str::FromStr for ExamType {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "quiz" => ExamType::Quiz,
            "homework" | "回家作业" | "回家作业 ✏️" => ExamType::Homework,
            "mock" => ExamType::Mock,
            "midterm" | "期中考试" | "期中" => ExamType::Midterm,
            "final" => ExamType::Final,
            "competition" => ExamType::Competition,
            // 空串、NULL 字符串、未知值一律视为常规作业
            _ => ExamType::Regular,
        })
    }
}

// ---- sqlx 支持：ExamType 以 `TEXT`（小写字符串）形式进出 SQLite ----

impl sqlx::Type<sqlx::Sqlite> for ExamType {
    fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
        <String as sqlx::Type<sqlx::Sqlite>>::type_info()
    }
}

impl<'q> sqlx::Encode<'q, sqlx::Sqlite> for ExamType {
    fn encode_by_ref(
        &self,
        buf: &mut Vec<sqlx::sqlite::SqliteArgumentValue<'q>>,
    ) -> sqlx::encode::IsNull {
        use std::borrow::Cow;
        buf.push(sqlx::sqlite::SqliteArgumentValue::Text(Cow::Owned(
            self.as_str().to_owned(),
        )));
        sqlx::encode::IsNull::No
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for ExamType {
    fn decode(
        value: sqlx::sqlite::SqliteValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let s = <String as sqlx::Decode<'r, sqlx::Sqlite>>::decode(value)?;
        Ok(ExamType::from_str(&s).unwrap_or(ExamType::Regular))
    }
}

/// 老师账号（对应 `users` 表）。
/// `password_hash` 存的是 bcrypt 哈希，登录时用明文比对哈希，库里不留明文密码。
/// `username`/`created_at` 登录查询时会用到，但界面不直接展示，所以加上 allow。
#[allow(dead_code)]
#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: i32,
    pub username: String,
    pub password_hash: String,
    pub display_name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// 班级（对应 `classes` 表）
#[derive(Debug, Clone, FromRow)]
pub struct Class {
    pub id: i32,
    pub name: String,
}

/// 学生（对应 `students` 表）
#[allow(dead_code)] // class_id 等字段为查询/关联预留
#[derive(Debug, Clone, FromRow)]
pub struct Student {
    pub id: i32,
    pub class_id: i32,
    pub name: String,
    pub student_number: String,
}

/// 作业（对应 `assignments` 表）
/// `date` 格式为 YYYY-MM-DD。
/// 数据库里仍有 `class_id` / `subject` 两列，但界面与统计都用不到，故不映射进结构体。
#[derive(Debug, Clone, FromRow)]
pub struct Assignment {
    pub id: i32,
    pub date: String,
    pub title: String,
    /// 学科（界面展示用；历史数据/未填为空串，前端按「未填」回落到类型标签）。
    pub subject: String,
    /// 作业/考试类型：同步成绩到中枢时选择按哪种难度归一化（旧作业默认 Regular）
    pub exam_type: ExamType,
}

/// 本地缓存的预警（对应 `local_warnings` 表）。
///
/// 把中枢下发的预警按“本地学生”存一份在本机，断网也能看、也能按老师隔离。
/// - `student_id`：本地 `students` 表的自增 id（用它把圆点挂到具体学生行上）
/// - `warning_id`：中枢那条预警的 id（唯一，供 UPSERT / 确认预警用）
/// - `reason`：预警原因，此处把中枢的 `signals` 列表用换行拼成一段文字
/// - `severity`：High / Medium / Low
/// - `status`：Open / Acknowledged
#[derive(Debug, Clone, FromRow)]
pub struct LocalWarning {
    pub student_id: i32,
    pub warning_id: String,
    pub reason: String,
    pub severity: String,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// 订正追踪面板的一行：某次作业的订正进度（UI doc「订正追踪」）。
///
/// 口径：`total` = 该作业的提交行数；`pending` = 待订正；`done` = 已订正；
/// `re_correct` = 二次订正（老师批了还要再改一遍的）。无需订正/免做不计入待订正。
#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionRow {
    pub assignment_id: i32,
    pub date: String,
    pub title: String,
    pub total: i64,
    pub pending: i64,
    pub done: i64,
    pub re_correct: i64,
}

/// 交作业明细（对应 `submissions` 表；一张作业 × 一个学生 = 一行）
///
/// - `status`：已交 / 未交 / 补交 / 免做
/// - `score`：成绩可以是数字或等级，允许为空
/// - `correction_status`：无需订正 / 待订正 / 已订正
/// - `wrong_questions`：错题题号，如 "1,3,5"；没有就为空
/// - `grade_level`：等第（优 / 良 / 及格 / 待及格），与 `score` 相互独立；
///   可由分数阈值自动推导（`derive_grade_level`），也可老师手填覆盖；空 = 未设。
///
/// 说明：数据库里还有 `id` 与 `hub_synced` 两列，但代码从不读取，故不映射进结构体。
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Submission {
    pub assignment_id: i32,
    pub student_id: i32,
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
    pub wrong_questions: Option<String>,
    /// 等第（优 / 良 / 及格 / 待及格），与 `score` 独立。空 = 未设（界面显示占位 `—`
    /// 或按分数推导）。自动推导不会覆盖老师手填的值。
    pub grade_level: Option<String>,
}

/// 知识点（对应 `knowledge_points` 表）。
///
/// 每科目一棵树：`parent_id` 指向父知识点（根节点为 `NULL`），**深度不限**——
/// 「章 → 节 → 考点」三级起步。父知识点不单独出题，其掌握度由子节点按出题次数
/// 加权聚合（见 [`crate::mistake::mastery`]）。
#[allow(dead_code)]
#[derive(Debug, Clone, FromRow)]
pub struct KnowledgePoint {
    pub id: i32,
    pub subject: String,
    pub parent_id: Option<i32>,
    pub name: String,
}

/// 知识点视图（列表/下拉用）：在存储字段上附加 **DFS 序下的树深**（根 = 0），
/// 前端照 `depth` 缩进即可渲染任意层级，不用自己组树。
#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgePointView {
    pub id: i32,
    pub subject: String,
    pub parent_id: Option<i32>,
    pub name: String,
    pub depth: i32,
}

/// 一条错题记录（对应 `wrong_questions` 表）。
///
/// - `error_cause`：`concept` / `compute` / `read` / `careless`（见 [`crate::mistake::ErrorCause`]）
/// - `is_redo_passed`：`None` 未重做 / `Some(false)` 重做未过 / `Some(true)` 重做通过
/// - `question_hash`：题干归一化指纹，支持「同题复发」追踪（复发 = 复习调度失败的直接证据）
#[derive(Debug, Clone, FromRow)]
pub struct WrongQuestion {
    pub id: i32,
    pub student_id: i32,
    pub assignment_id: i32,
    pub kp_id: i32,
    pub question_hash: String,
    pub error_cause: String,
    pub score_lost: f64,
    pub is_redo_passed: Option<bool>,
    pub created_at: String,
}

/// 一次单元格字段改动（批量保存的原子单元）。
///
/// 前端 dirty 矩阵里每一笔编辑都落成一个 `SubmissionDelta`，经 Tauri 命令
/// `save_submissions_bulk` 批量送回内核。一个 (student_id, assignment_id) 格
/// 可携带多条不同 `field` 的 delta，后端会归并到同一行后一次性 UPSERT。
///
/// - `field`：`status` / `score` / `grade` / `correction` / `wrong`
/// - `value`：`None` 表示清空该字段（成绩/等第/错题置空；状态/订正如为空回退默认）
#[derive(Debug, Clone)]
pub struct SubmissionDelta {
    pub student_id: i32,
    pub assignment_id: i32,
    pub field: String,
    pub value: Option<String>,
}

/// xlsx 学生名单导入结果报告（写入命令 `import_students` 的返回类型）。
///
/// 与既有 `crate::p2p::outbox::ImportReport` 命名区分，避免模块级冲突；
/// 字段经 desktop-tauri 的 `XlsxImportReportDto` 映射后序列化为 JSON 给前端。
///
/// - `added`：本次**新增**的学生数（之前该班没有此学号）。
/// - `updated`：**已存在但姓名被覆盖更新**的学生数（幂等：重导同名单一遍不会重复建行）。
/// - `failed`：写入失败的行数（如约束冲突等极端情况）。
/// - `failed_rows`：失败行的 `(学号, 姓名)` 明细，便于前端提示“哪几行没导进去”。
#[derive(Debug, Clone, Default)]
pub struct XlsxImportReport {
    pub added: usize,
    pub updated: usize,
    pub failed: usize,
    pub failed_rows: Vec<(String, String)>,
}

/// 一名学生某个学期的教师评语（学期寄语）。
///
/// 这是总评报告里唯一一段**由人写**的文字——其余（六维、百分位、考试分数）
/// 全部由 `report` 模块算出来。没有它，报告只是份数据单，称不上"学期总评"。
///
/// - `kind`：本期恒为 `"teacher"`（评价入口只有一个）。设计文档里预留了
///   `自我反思 / 家长反馈` 两类，将来扩展只需放开 kind 入参并加一个唯一索引，
///   不动表结构——`(student_id, semester)` 唯一键保证「一人一学期一段话」。
/// - `text`：正文。`""` 表示没写；清空评语时直接删行，不留空壳。
#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TeacherComment {
    pub id: i32,
    pub student_id: i32,
    /// 写入时的班级归属（仅作标记：学生转班后评语跟着 `student_id` 走，不因班级变化而丢）。
    pub class_id: i32,
    pub semester: String,
    pub kind: String,
    pub text: String,
    /// 最后修改者（教师显示名），可为 `None`。
    pub author: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 一名学生在整个学期（某个班级所有作业）上的聚合统计数据。
/// 由后台 worker 跨作业汇总后一次回传，前端据此计算学期总评的 6 个维度。
#[derive(Debug, Clone)]
pub struct StudentSemesterStat {
    pub student_id: i32,
    pub student_name: String,
    /// 学号（直接照搬 students 表）
    pub student_number: String,
    /// 该班作业总次数（对班级里每名学生都一样）
    pub assignment_count: i32,
    /// 已交次数（status = 已交 或 补交）
    pub submitted: i32,
    /// 未交次数
    pub absent: i32,
    /// 补交次数
    pub makeup: i32,
    /// 免做次数
    pub exempt: i32,
    /// 需订正总次数（待订正 + 已订正）
    pub need_correct: i32,
    /// 已订正次数
    pub corrected: i32,
    /// 全部成绩转换为百分制后的平均分
    pub avg_score: f32,
    /// 前半学期平均分（按作业日期对半分）
    pub first_half_avg: f32,
    /// 后半学期平均分
    pub second_half_avg: f32,
    /// 是否有百分制成绩（score_cnt > 0）。班均算法据此把"无成绩/缺交"同学
    /// 排除在"成绩水平/进步幅度"的平均之外，避免 0 分把全班均分拉到个位数。
    pub has_grades: bool,
}
#[cfg(test)]
mod tests {
    use super::*;

    /// 回家的作业是老师日常主项：必须能被选（在 ALL 里）、能落库（"homework"）、
    /// 能反解回来（含中文写法），且不算"考试"（不进考试均分）。
    #[test]
    fn test_homework_variant_roundtrip() {
        assert!(ExamType::ALL.contains(&ExamType::Homework), "下拉框要有它");
        assert_eq!(ExamType::ALL.len(), 7, "ALL 的长度必须跟上枚举数");
        assert_eq!(ExamType::Homework.as_str(), "homework");
        assert_eq!(ExamType::Homework.label(), "回家作业");
        assert_eq!(ExamType::Homework.menu_label(), "回家作业 ✏️");
        assert!(!ExamType::Homework.is_exam(), "回家作业无人监考，不算考试");

        // 英文（中枢约定）与中文（老师手写）都要能解析。
        assert_eq!("homework".parse::<ExamType>(), Ok(ExamType::Homework));
        assert_eq!("HOMEWORK".parse::<ExamType>(), Ok(ExamType::Homework));
        assert_eq!("回家作业".parse::<ExamType>(), Ok(ExamType::Homework));
        assert_eq!("回家作业 ✏️".parse::<ExamType>(), Ok(ExamType::Homework));

        // 显示（=落库值）与中枢约定一致。
        assert_eq!(ExamType::Homework.to_string(), "homework");
    }

    /// 期中考试（2026-10-02 新增）：与期末同级——算考试（进考试均分与总评的小节）、
    /// 难度系数 1.0（归一化后和常规考试可比），且中英文写法都能解析。
    #[test]
    fn test_midterm_variant_roundtrip() {
        assert!(ExamType::ALL.contains(&ExamType::Midterm), "下拉框要有它");
        assert_eq!(ExamType::Midterm.as_str(), "midterm", "落库串必须与中枢约定一致");
        assert_eq!(ExamType::Midterm.label(), "期中考试");
        assert_eq!(ExamType::Midterm.menu_label(), "期中考试");
        assert!(ExamType::Midterm.is_exam(), "期中考试有监考，应计入考试均分");
        assert_eq!("midterm".parse::<ExamType>(), Ok(ExamType::Midterm));
        assert_eq!("MIDTERM".parse::<ExamType>(), Ok(ExamType::Midterm));
        assert_eq!("期中".parse::<ExamType>(), Ok(ExamType::Midterm));
        assert_eq!("期中考试".parse::<ExamType>(), Ok(ExamType::Midterm));
        assert_eq!(ExamType::Midterm.to_string(), "midterm");
        // 新增变体不能偷走别人的落库值："final" 仍是期末，"regular" 仍是常规。
        assert_eq!("final".parse::<ExamType>(), Ok(ExamType::Final));
        assert_eq!("competition".parse::<ExamType>(), Ok(ExamType::Competition));
    }

    /// 老数据不受影响：空串/未知值仍回退成常规作业。
    #[test]
    fn test_legacy_values_still_regular() {
        assert_eq!("".parse::<ExamType>(), Ok(ExamType::Regular));
        assert_eq!("regular".parse::<ExamType>(), Ok(ExamType::Regular));
        assert_eq!("不认识的值".parse::<ExamType>(), Ok(ExamType::Regular));
        assert!(ExamType::Regular.is_exam());
        assert!(!ExamType::Quiz.is_exam(), "随堂测不算考试（与中枢一致）");
    }

    /// 每个变体都必须能自洽地 as_str → from_str 往返（新增变体时最容易漏）。
    #[test]
    fn test_all_variants_roundtrip() {
        for et in ExamType::ALL {
            let s = et.as_str();
            assert_eq!(s.parse::<ExamType>(), Ok(et), "{s} 应能反解回原类型");
            assert!(!s.is_empty());
            assert!(!et.label().is_empty());
        }
    }
}
