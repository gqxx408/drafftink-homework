//! 成绩单读端口：让「成绩矩阵」的取数从具体 driver 解耦。
//!
//! ## 为什么单独开这条接缝
//!
//! 桌面端原有的成绩导出直接持有 `&SqlitePool`，一行行 `query_as` 拼矩阵。
//! 这在单机时没问题，但一旦要换 C/S（客户端 → HTTP → 服务端权威库），
//! 调用方就必须知道「池」这个 Sqlite 概念——那是 C/S 切换的断层。
//!
//! 本端口把导出所需的最小数据压成一份 [`GradeSnapshot`]：
//! - **一次取全**：4 条查询合成 1 次端口调用。C/S 下就是 1 次 RTT，
//!   且同一次导出的所有格子来自同一时刻，不会出现「学生在 A 时刻、成绩在 B 时刻」的撕裂。
//! - **`teacher_id` 不进签名**：由 driver 从自己的上下文取（桌面端=登录态，
//!   服务端=JWT claims）。前端无论怎么传都碰不到这道闸——提示词 §6 硬红线。
//! - **零 I/O / 零运行时**：本 crate 只定义 trait 与 DTO；实现在 `homework-core`（sqlx）
//!   或将来的 `hub-sdk`（HTTP）。
//!
//! 默认实现返回 [`CoreError::Internal`] 而非静默空快照：
//! 空快照会让导出看起来「这个班没成绩」，真相却是「driver 忘了实现」——
//! 那种 bug 要查很久。宁可启动/调用即红。

use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

/// 成绩单里的学生行（导出只需要 id + 学号 + 姓名，不需要 `class_id`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeStudentRow {
    pub id: i32,
    pub student_number: String,
    pub name: String,
}

/// 成绩单列头（一次作业）。`subject` / `exam_type` 与导出无关，不进端口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeAssignmentRow {
    pub id: i32,
    pub date: String,
    pub title: String,
}

/// 成绩单格子。对应 `submissions` 表的一行，只留导出需要的四列。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeSubmissionRow {
    pub student_id: i32,
    pub assignment_id: i32,
    pub status: String,
    pub score: Option<String>,
}

/// 一次成绩单导出的完整输入。两个导出格式（xlsx / ODS）共用同一份快照，
/// 保证逐格一致——这正是把取数收敛到端口的收益。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradeSnapshot {
    pub class_name: String,
    /// 按学号升序（与既有 `get_students` 一致）。
    pub students: Vec<GradeStudentRow>,
    /// 按日期、自增 id 升序（导出列头顺序须稳定）。
    pub assignments: Vec<GradeAssignmentRow>,
    /// 按 `a.date, sub.student_id` 升序（与既有 `get_all_submissions` 一致）。
    pub submissions: Vec<GradeSubmissionRow>,
}

/// 成绩单读端口。
///
/// `teacher_id` 刻意不在任何方法签名里：driver 自己从上下文取并校验归属。
/// 桌面端 SQL 实现从注入的登录态取，将来 HTTP 实现从 JWT 声明取——
/// 两者都不信任调用方传来的教师身份。
#[async_trait::async_trait]
pub trait GradeStore: Send + Sync {
    /// 读某班成绩单快照。归属不符 / 班级不存在都返回 `CoreError::Forbidden`
    /// 或 `CoreError::NotFound`，且不回显资源归属细节（§6）。
    async fn grade_snapshot(&self, class_id: i32) -> CoreResult<GradeSnapshot> {
        let _ = class_id;
        Err(CoreError::Internal("该 driver 未实现 grade_snapshot".into()))
    }
}
