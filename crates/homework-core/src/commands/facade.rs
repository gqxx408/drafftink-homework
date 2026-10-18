//! # 阶段 0 抽出的 UI 无关门面（可测试，egui / Tauri 共用）
//!
//! 这是 spec 要求的“对外 API”：一套不依赖 egui / Tauri、可独立单元测试的函数。
//! egui 端继续走原 `db::worker` 通道（行为不变），Tauri / Vue 端（阶段 1）直接调这里；
//! 两边最终都落到同一份 SQL / 同一套 `hub_core::warning_model`，杜绝实现漂移。
//!
//! ## 设计约定（硬约束）
//! - 除 [`init_db`] 外，所有函数都**显式接收 `&SqlitePool`**（预警类还需 P2P 句柄），
//!   保持无全局态、可并行测试；调用方持有连接池并逐个传入。
//! - 学生标识一律用 hw.db 自增 `student_id`，事件/同步键统一走 `hub_student_id` 复合键，
//!   **绝不**裸用学号当主键。
//! - 预警判定唯一走 `hub_core::warning_model`（经 [`crate::hub::evaluate_class_warnings`]），
//!   本门面不另起第二套阈值。
//! - 同步事件必须带 `exam_type`（见 [`add_assignment`] / [`upsert_submission`] 透传）。
//!
//! > 关于 `init_db` 的返回类型：spec 原写 `init_db(path) -> Result<()>`，
//! > 这里返回 `Result<SqlitePool>` 而非 `()`——因为其余门面函数都需显式传池，
//! > 若返回 `()` 就只能把池塞进全局态，会破坏“可并行测试”的硬要求。调用方
//! > 拿到池后即可无状态地调用其余函数。

use crate::db::models::{
    Assignment, Class, CorrectionRow, ExamType, KnowledgePointView, LocalWarning, Student,
    Submission, SubmissionDelta, TeacherComment, User, XlsxImportReport,
};
use crate::db::models::WrongQuestion;
use crate::db::worker::{
    add_assignment as worker_add_assignment, add_class as worker_add_class,
    aggregate_semester_with_exams, delete_class as worker_delete_class,
    get_all_submissions, get_assignments, get_classes, get_students,
    import_students_from_bytes,
    login_user as worker_login, register_user as worker_register,
    save_submission as worker_save_submission,
    save_submissions_bulk as worker_save_submissions_bulk,
};
use crate::hub::worker::teacher_display_name;
use crate::mistake::{ClassHeatmap, ErrorCause, KpMasteryView, RedoResult, ReviewItem};
use crate::db::worker::{
    add_wrong_question as worker_add_wrong_question,
    create_knowledge_point as worker_create_kp,
    delete_knowledge_point as worker_delete_kp,
    get_class_heatmap as worker_get_class_heatmap,
    get_review_queue as get_review_queue_worker,
    get_student_mastery as get_student_mastery_worker,
    list_knowledge_points as worker_list_kps,
    record_redo as worker_record_redo,
};
use crate::db;
use crate::hub;
use crate::p2p::peers::PeerStore;
use crate::p2p::sync::P2pSync;
use crate::report::semester_pdf::{AssignmentScoreRow, ExamScoreRow, SemesterReport, resolve_cjk_font_path};
use crate::report::{build_report, compute_class_percentiles};
use anyhow::{Context, Result};
use sqlx::SqlitePool;
use std::collections::HashMap;

/// 在指定路径连接 SQLite 并跑迁移建表，返回连接池（调用方持有，再传给其它门面函数）。
///
/// `db_url` 可以是 `sqlite://...` 连接串，也可以是普通文件路径（两者都会自动建父目录）。
/// egui 端原有的无参 `db::init_db()`（读环境变量）仍保留并复用本函数。
pub async fn init_db(db_url: &str) -> Result<SqlitePool> {
    db::init_db_at(db_url).await
}

/// 注册一位新老师，返回完整账号。
pub async fn register_user(
    pool: &SqlitePool,
    username: &str,
    password: &str,
    display_name: &str,
) -> Result<User> {
    worker_register(pool, username, password, display_name)
        .await
        .map_err(anyhow::Error::msg)
}

/// 登录：返回完整账号。
pub async fn login_user(pool: &SqlitePool, username: &str, password: &str) -> Result<User> {
    worker_login(pool, username, password)
        .await
        .map_err(anyhow::Error::msg)
}

/// 列出某位老师名下全部班级（按 id 升序）。
pub async fn list_classes(pool: &SqlitePool, teacher_id: i32) -> Result<Vec<Class>> {
    get_classes(pool, teacher_id).await
}

/// 新建班级（归属 `teacher_id`），返回新班级的自增 id。
pub async fn add_class(pool: &SqlitePool, teacher_id: i32, name: &str) -> Result<i32> {
    worker_add_class(pool, teacher_id, name).await
}

/// 校验某班级确实归属于指定老师（写入命令的鉴权闸门）。
///
/// `teacher_id` 必须来自 Tauri 托管登录态，**绝不**由前端传入；班级不存在或归属
/// 不符都返回 `Err`，让 `create_assignment` / `import_students` / `delete_class`
/// 等写入命令在落库前先挡住越权操作，保证多教师数据隔离。
pub async fn assert_class_owner(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
) -> Result<()> {
    let owner: Option<i32> = sqlx::query_scalar("SELECT teacher_id FROM classes WHERE id = ?")
        .bind(class_id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::msg)?;
    match owner {
        Some(t) if t == teacher_id => Ok(()),
        Some(_) => Err(anyhow::anyhow!("无权操作该班级（不属于当前账号）")),
        None => Err(anyhow::anyhow!("班级不存在（id={class_id}）")),
    }
}

/// 删除班级（级联删其学生/作业/提交/本地预警）。
pub async fn delete_class(pool: &SqlitePool, class_id: i32) -> Result<()> {
    worker_delete_class(pool, class_id).await
}

/// 从 xlsx 字节流导入学生（`import_students(class_id, xlsx_bytes)`），返回导入报告。
///
/// 幂等：同一 (班级, 学号) 重复导入只覆盖姓名、不会新增行（`XlsxImportReport.updated++`）；
/// 失败行会记录在 `failed_rows` 里便于前端提示。空名单返回全 0 报告。
pub async fn import_students(
    pool: &SqlitePool,
    class_id: i32,
    xlsx_bytes: &[u8],
) -> Result<XlsxImportReport> {
    import_students_from_bytes(pool, class_id, xlsx_bytes).await
}

/// 列出某班全部学生（按学号升序）。
pub async fn list_students(pool: &SqlitePool, class_id: i32) -> Result<Vec<Student>> {
    get_students(pool, class_id).await
}

/// 新增一次作业（带 `exam_type`，同步到中枢时按此归一化）；返回新作业（含自增 id）。
///
/// `subject` 为学科展示名（`assignments.subject` 列，界面展示用）；空串 = 未填。
pub async fn add_assignment(
    pool: &SqlitePool,
    class_id: i32,
    date: &str,
    subject: &str,
    content: &str,
    exam_type: ExamType,
) -> Result<Assignment> {
    worker_add_assignment(pool, class_id, date, subject, content, exam_type).await
}

/// 列出某班全部作业（按日期/自增 id 升序），供只读网格的“成绩矩阵”列头使用。
///
/// 阶段 1（Tauri/Vue 只读网格）需要作业元数据（标题/日期/类型）来渲染列，
/// 而 `get_submissions` 只给“已录入”的明细、没有空列；故单独暴露此只读查询。
pub async fn list_assignments(pool: &SqlitePool, class_id: i32) -> Result<Vec<Assignment>> {
    get_assignments(pool, class_id).await
}

/// 跨作业一次性取出某班全部提交明细（多维表格横向展示用）。
pub async fn get_submissions(pool: &SqlitePool, class_id: i32) -> Result<Vec<Submission>> {
    get_all_submissions(pool, class_id).await
}

/// 保存一条交作业明细（成绩/状态/错题/等第）；同一 (作业, 学生) 已存在则更新。
///
/// 供前端“脏矩阵（dirty_matrix）”保存时调用。`score` / `grade_level` / `wrong_questions`
/// 为 `Option`（空 = 未录）；均透传给底层同款 `ON CONFLICT ... DO UPDATE`。
#[allow(clippy::too_many_arguments)]
pub async fn upsert_submission(
    pool: &SqlitePool,
    assignment_id: i32,
    student_id: i32,
    status: &str,
    score: &Option<String>,
    correction_status: &str,
    wrong_questions: &Option<String>,
    grade_level: &Option<String>,
) -> Result<()> {
    worker_save_submission(
        pool,
        assignment_id,
        student_id,
        status,
        score,
        correction_status,
        wrong_questions,
        grade_level,
    )
    .await
}

/// 批量保存（前端 dirty 矩阵落库入口）。
///
/// 把多笔 [`SubmissionDelta`] 交给 [`crate::db::worker::save_submissions_bulk`]：
/// 按格归并、单事务提交、`hub_synced` 置 FALSE 触发既有 P2P 广播、并跑预警重算。
/// 前端一切编辑都只经此接口落库，绝不直连 SQLite。
pub async fn upsert_submissions_bulk(
    pool: &SqlitePool,
    class_id: i32,
    deltas: Vec<SubmissionDelta>,
) -> Result<()> {
    worker_save_submissions_bulk(pool, class_id, &deltas).await
}

/// 取某班预警（走 `hub_core::warning_model`，与中枢同源判定）。
///
/// 会先为本班跑一遍预警计算并落库 `local_warnings`，再返回该班缓存列表
/// （供界面左侧圆点上色：Open 红/黄、Acknowledged 绿、无 灰）。
///
/// `subject` 传 `None` = 本班出现的每一科各算一遍（预警页默认视图）；
/// 传学科名（中英写法都认，如「语文」/`Chinese`）= 只算那一科。
pub async fn get_warnings(
    pool: &SqlitePool,
    class_id: i32,
    subject: Option<String>,
) -> Result<Vec<LocalWarning>> {
    hub::evaluate_class_warnings(pool, class_id, subject.as_deref()).await
}

/// 触发一轮 P2P 同步（离线事件包导入；通道 B）。
///
/// 需要运行中的 P2P 句柄（`P2pSync` + `PeerStore`，由 hub worker 持有）。
/// 没配置 P2P 上下文 / 未设共享目录时返回 `0`（无操作，不报错，符合
/// “同步通道不可用绝不打断老师干活”的设计）。返回本次导入的事件条数。
pub async fn sync_now(
    p2p: &Option<P2pSync>,
    peers: Option<&PeerStore>,
) -> Result<u64> {
    let report = hub::offline_sync_round(p2p, peers).await;
    Ok(report.imported as u64)
}

/// 导出某班学期末总评 PDF 的字节流（多页，每生一页；不落盘）。
///
/// 数据准备（`aggregate_semester_with_exams` + `compute_class_percentiles` + `build_report`）
/// 与渲染（`SemesterReport::render_class_pdf`）全在本 crate 内完成，egui / Tauri 共享同一份。
pub async fn export_pdf(pool: &SqlitePool, teacher_id: i32, class_id: i32) -> Result<Vec<u8>> {
    let (stats, exams) = aggregate_semester_with_exams(pool, class_id).await?;
    if stats.is_empty() {
        anyhow::bail!("班级没有学生，无法导出 PDF");
    }
    let class_name: String = sqlx::query_scalar::<_, String>("SELECT name FROM classes WHERE id = ?")
        .bind(class_id)
        .fetch_optional(pool)
        .await?
        .unwrap_or_default();
    // 学期名与「学期评语」共用 resolve_semester，避免两处各写一套回落导致错位
    let semester = resolve_semester(pool, class_id).await?;

    let assignments = get_assignments(pool, class_id).await?;
    let submissions = get_all_submissions(pool, class_id).await?;
    // 六维数据 + 综合得分班内百分位（一次算全班，避免每生各算一遍导致口径漂移）
    let class_dims = compute_class_percentiles(&stats);
    // 教师寄语一次取全班，按学生 id 塞进各自的报告（逐生查是 N+1，45 人班多 45 次往返）。
    // 没写评语的学生留空，PDF 里「教师寄语」整块省略，不印空框。
    let comment_map: HashMap<i32, String> = list_semester_comments(
        pool,
        teacher_id,
        class_id,
        &semester,
    )
    .await?
    .into_iter()
    .map(|c| (c.student_id, c.text))
    .collect();

    let reports: Vec<SemesterReport> = stats
        .iter()
        .enumerate()
        .map(|(idx, s)| {
            let (dims, _) = class_dims[idx].clone();
            // 该生每次作业的"成绩/等第/订正"明细
            let rows: Vec<AssignmentScoreRow> = assignments
                .iter()
                .map(|a| {
                    let sub = submissions
                        .iter()
                        .find(|sub| sub.assignment_id == a.id && sub.student_id == s.student_id);
                    AssignmentScoreRow {
                        date: a.date.clone(),
                        title: a.title.clone(),
                        score: sub.and_then(|x| x.score.clone()),
                        grade_level: sub.and_then(|x| x.grade_level.clone()),
                        correction_status: sub
                            .map(|x| x.correction_status.clone())
                            .unwrap_or_else(|| "无需订正".to_string()),
                    }
                })
                .collect();
            // 期中/期末等考试分数（用户要求用分数呈现，不转等级）
            let exam_rows: Vec<ExamScoreRow> = exams
                .iter()
                .filter_map(|e| {
                    e.scores.get(&s.student_id).map(|score| ExamScoreRow {
                        label: e.label.clone(),
                        date: e.date.clone(),
                        score: *score,
                        class_avg: e.class_avg,
                        is_exam: true,
                    })
                })
                .collect();
            let mut rep = build_report(s, dims, &class_name, &semester, exam_rows, rows);
            rep.teacher_comment = comment_map
                .get(&s.student_id)
                .cloned()
                .unwrap_or_default();
            rep
        })
        .collect();

    let font = resolve_cjk_font_path()
        .context("找不到可用的中文字体（SourceHanSans-Regular.ttf 或系统 TTF）")?;
    SemesterReport::render_class_pdf(&reports, &font)
}

// ─────────────────────────────── 学期评语（教师寄语） ───────────────────────────────

/// 评语正文的字符上限。给家长看的一段话，300 字足够写清「优点 + 建议」，
/// 再长 PDF 版式也放不下（见 [`crate::report::semester_pdf`] 的 4 行预算）。
pub const MAX_COMMENT_LEN: usize = 300;

/// 解析某班的学期名（评语归属与总评报告共用同一个口径）。
///
/// `classes.semester` 列一直存在，但 `add_class` 从来没写过它，所以这里回落成
/// "2026 学期"，保证报告里不是空字符串。**评语必须先拿到学期名才能存**，若报告侧
/// 与评语侧各写一套回落，就会出现「评语存进 2026 学期、报告画在 2025 学期」的
/// 静默错位——本函数是唯一的学期名来源。
pub async fn resolve_semester(pool: &SqlitePool, class_id: i32) -> Result<String> {
    let semester: Option<String> = sqlx::query_scalar("SELECT semester FROM classes WHERE id = ?")
        .bind(class_id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(semester
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{} 学期", chrono::Utc::now().format("%Y"))))
}

/// 某班某学期已写好的评语（按学号升序）。
///
/// 导出 PDF 时一次取回全班再按 `student_id` 填进每份报告——逐生查会造成 N+1，
/// 一个 45 人班就要多 45 次往返。带班级越权闸。
pub async fn list_semester_comments(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
    semester: &str,
) -> Result<Vec<TeacherComment>> {
    assert_class_owner(pool, teacher_id, class_id).await?;
    sqlx::query_as::<_, TeacherComment>(
        "SELECT id, student_id, class_id, semester, kind, text, author, created_at, updated_at
         FROM teacher_comments
         WHERE class_id = ? AND semester = ?
         ORDER BY student_id",
    )
    .bind(class_id)
    .bind(semester)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::msg)
}

/// 读一名学生的学期评语；没写过返回 `None`。学期名由班级推导，调用方不必传。
pub async fn get_teacher_comment(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
    student_id: i32,
) -> Result<Option<TeacherComment>> {
    assert_class_owner(pool, teacher_id, class_id).await?;
    let semester = resolve_semester(pool, class_id).await?;
    sqlx::query_as::<_, TeacherComment>(
        "SELECT id, student_id, class_id, semester, kind, text, author, created_at, updated_at
         FROM teacher_comments
         WHERE student_id = ? AND semester = ?",
    )
    .bind(student_id)
    .bind(semester)
    .fetch_optional(pool)
    .await
    .map_err(anyhow::Error::msg)
}

/// 写入一名学生的学期评语（同一学生 + 同一学期只有一条，写第二次即覆盖）。
///
/// - `text` 为空白时语义是**清空**：直接删行，不留空行污染报告排版。
/// - 学生必须确实属于 `class_id`，否则报错——防止把甲班的评语记到乙班学生名下。
/// - 超过 [`MAX_COMMENT_LEN`] 直接拒绝，前端 textarea 也应同步限长。
pub async fn upsert_teacher_comment(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
    student_id: i32,
    semester: &str,
    text: &str,
) -> Result<()> {
    assert_class_owner(pool, teacher_id, class_id).await?;

    let text = text.trim();
    if text.len() > MAX_COMMENT_LEN {
        anyhow::bail!("评语不能超过 {} 字（当前 {} 字）", MAX_COMMENT_LEN, text.len());
    }
    // 学生归属闸：光有班级归属不够，还得确认这学生真是这个班的
    let owned: Option<i32> = sqlx::query_scalar("SELECT 1 FROM students WHERE id = ? AND class_id = ?")
        .bind(student_id)
        .bind(class_id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::msg)?;
    if owned.is_none() {
        anyhow::bail!("该学生不属于当前班级（student_id={student_id}）");
    }

    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if text.is_empty() {
        // 清空：删掉整行，读的时候自然落回 None
        sqlx::query("DELETE FROM teacher_comments WHERE student_id = ? AND semester = ?")
            .bind(student_id)
            .bind(semester)
            .execute(pool)
            .await
            .map_err(anyhow::Error::msg)?;
        return Ok(());
    }

    sqlx::query(
        "INSERT INTO teacher_comments
             (student_id, class_id, semester, kind, text, author, created_at, updated_at)
         VALUES (?, ?, ?, 'teacher', ?, ?, ?, ?)
         ON CONFLICT (student_id, semester) DO UPDATE SET
             class_id   = excluded.class_id,
             text       = excluded.text,
             author     = excluded.author,
             updated_at = excluded.updated_at",
    )
    .bind(student_id)
    .bind(class_id)
    .bind(semester)
    .bind(text)
    .bind(teacher_display_name(pool).await)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(anyhow::Error::msg)?;
    Ok(())
}

// ─────────────────────────────────── 错题分析（P1 内核 / P2 复习调度） ───────────────────────────────────

/// 记录一条错题：写错题 + 更新掌握度 + 自动入复习队列（三步一个事务）。
///
/// `error_cause` 必须是 `concept` / `compute` / `read` / `careless` 四值之一
/// （非法值由 [`ErrorCause::parse`] 报错，不让脏数据进掌握度算法）；
/// `question_hash` 传 `None` 表示这条错题没录题干指纹。
pub async fn add_wrong_question(
    pool: &SqlitePool,
    student_id: i32,
    assignment_id: i32,
    kp_id: i32,
    error_cause: &str,
    score_lost: f64,
    question_hash: Option<&str>,
) -> Result<WrongQuestion> {
    let cause = ErrorCause::parse(error_cause)
        .ok_or_else(|| anyhow::anyhow!("非法错因“{error_cause}”（只接受 concept/compute/read/careless）"))?;
    worker_add_wrong_question(
        pool,
        student_id,
        assignment_id,
        kp_id,
        cause,
        score_lost,
        question_hash,
    )
    .await
}

/// 某生某科目的知识点掌握度（含沿知识点树向上加权聚合后的父级）。
pub async fn get_student_mastery(
    pool: &SqlitePool,
    student_id: i32,
    subject: &str,
) -> Result<Vec<KpMasteryView>> {
    get_student_mastery_worker(pool, student_id, subject).await
}

/// 今日复习队列（`day` 传 `None` 取今天）。写命令用，走班级越权闸。
pub async fn get_review_queue(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
    day: Option<&str>,
) -> Result<Vec<ReviewItem>> {
    assert_class_owner(pool, teacher_id, class_id).await?;
    let day = match day {
        Some(d) if !d.trim().is_empty() => d.to_string(),
        _ => chrono::Local::now().date_naive().format("%Y-%m-%d").to_string(),
    };
    get_review_queue_worker(pool, class_id, &day).await
}

/// 重做一条复习题（`passed` = 通过），返回更新后的掌握度与下次间隔。
pub async fn record_redo(
    pool: &SqlitePool,
    review_id: i32,
    passed: bool,
) -> Result<RedoResult> {
    worker_record_redo(pool, review_id, passed).await
}

// ───────────────────────────── 知识点管理（查/建/删） ─────────────────────────────

/// 某科目的全部知识点（DFS 序 + 树深），管理页与补标下拉共用。
pub async fn list_knowledge_points(
    pool: &SqlitePool,
    subject: &str,
) -> Result<Vec<KnowledgePointView>> {
    worker_list_kps(pool, subject).await
}

/// 新建知识点（可挂父级），返回新 id。
pub async fn create_knowledge_point(
    pool: &SqlitePool,
    subject: &str,
    parent_id: Option<i32>,
    name: &str,
) -> Result<i32> {
    worker_create_kp(pool, subject, parent_id, name).await
}

/// 删除知识点（有练习记录或子节点时拒绝），返回被删 id。
pub async fn delete_knowledge_point(pool: &SqlitePool, kp_id: i32) -> Result<i32> {
    worker_delete_kp(pool, kp_id).await
}

/// 班级热力图（doc 3.4 教学盲区检测）：行=学生、列=知识点。走班级越权闸。
pub async fn get_class_heatmap(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
    subject: &str,
) -> Result<ClassHeatmap> {
    assert_class_owner(pool, teacher_id, class_id).await?;
    worker_get_class_heatmap(pool, class_id, subject).await
}

/// 订正追踪：某班每次作业的订正进度（越权闸）。
pub async fn correction_summary(
    pool: &SqlitePool,
    teacher_id: i32,
    class_id: i32,
) -> Result<Vec<CorrectionRow>> {
    assert_class_owner(pool, teacher_id, class_id).await?;
    db::worker::correction_summary(pool, class_id).await
}

/// 确认一条本机预警（Open → Acknowledged）。教师归属闸在 worker 内校验。
pub async fn ack_warning(pool: &SqlitePool, teacher_id: i32, warning_id: &str) -> Result<bool> {
    db::worker::ack_warning(pool, teacher_id, warning_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::str::FromStr;

    /// 内存库 + 单连接：所有调用共享同一连接、库持久化，且天然可写，
    /// 避开临时文件被 `remove_file` 后 SQLite 无法建 journal 导致的 "readonly database"。
    async fn temp_pool() -> SqlitePool {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        crate::db::ensure_grade_level_column(&pool).await.unwrap();
        pool
    }

    /// 注册一位测试教师并返回自增 id（`classes` 表对 `users` 有外键约束，
    /// 写班级前必须先存在对应用户，否则 `add_class` 触发 FOREIGN KEY 失败）。
    async fn seed_teacher(pool: &SqlitePool, username: &str) -> i32 {
        register_user(pool, username, "pw", username)
            .await
            .unwrap()
            .id
    }

    /// `add_class` 必须返回新班级 id，且该班归属传入的 teacher_id（数据隔离基础）。
    #[tokio::test]
    async fn test_add_class_returns_id_and_owner() {
        let pool = temp_pool().await;
        let t1 = seed_teacher(&pool, "t1").await;
        let t2 = seed_teacher(&pool, "t2").await;
        let id = add_class(&pool, t1, "高一(3)班").await.unwrap();
        assert!(id > 0, "新班级 id 应为正数");

        // 归属校验：本人通过，他人越权被拒
        assert!(assert_class_owner(&pool, t1, id).await.is_ok());
        assert!(assert_class_owner(&pool, t2, id).await.is_err());
        // 不存在的班级同样被拒
        assert!(assert_class_owner(&pool, t1, 9999).await.is_err());
    }

    /// `import_students` 必须幂等：同 (班级, 学号) 重导只更新姓名、不新增行，
    /// 且报告 `added`/`updated` 字段正确。
    #[tokio::test]
    async fn test_import_students_idempotent() {
        let pool = temp_pool().await;
        let t = seed_teacher(&pool, "t").await;
        let class_id = add_class(&pool, t, "测试班").await.unwrap();

        // 构造一个小 xlsx（calamine 解析前两列 学号/姓名）。
        // 用 rust_xlsxwriter 生成（calamine 0.24 已无内置 Writer）。
        let buf: Vec<u8> = {
            let mut wb = rust_xlsxwriter::Workbook::new();
            let ws = wb.add_worksheet();
            ws.write_string(0, 0, "学号").unwrap();
            ws.write_string(0, 1, "姓名").unwrap();
            ws.write_string(1, 0, "0001").unwrap();
            ws.write_string(1, 1, "张三").unwrap();
            ws.write_string(2, 0, "0002").unwrap();
            ws.write_string(2, 1, "李四").unwrap();
            wb.save_to_buffer().unwrap()
        };

        let r1 = import_students(&pool, class_id, &buf).await.unwrap();
        assert_eq!(r1.added, 2, "首次导入应新增 2 人");
        assert_eq!(r1.updated, 0);
        assert_eq!(r1.failed, 0);

        // 重导：只改 0001 的姓名，0002 不变 —— 应 updated=1、added=0（幂等）
        let buf2: Vec<u8> = {
            let mut wb = rust_xlsxwriter::Workbook::new();
            let ws = wb.add_worksheet();
            ws.write_string(0, 0, "学号").unwrap();
            ws.write_string(0, 1, "姓名").unwrap();
            ws.write_string(1, 0, "0001").unwrap();
            ws.write_string(1, 1, "张三丰").unwrap();
            ws.write_string(2, 0, "0002").unwrap();
            ws.write_string(2, 1, "李四").unwrap();
            wb.save_to_buffer().unwrap()
        };
        let r2 = import_students(&pool, class_id, &buf2).await.unwrap();
        assert_eq!(r2.added, 0, "重导不应新增行");
        assert_eq!(r2.updated, 2, "两行姓名都被覆盖（含未变的 0002）");
        assert_eq!(r2.failed, 0);

        // 库里仍是 2 名学生，且 0001 姓名被更新
        let students = list_students(&pool, class_id).await.unwrap();
        assert_eq!(students.len(), 2);
        let s1 = students.iter().find(|s| s.student_number == "0001").unwrap();
        assert_eq!(s1.name, "张三丰");
    }

    /// `import_students` 空名单返回全 0 报告，不报错。
    #[tokio::test]
    async fn test_import_students_empty() {
        let pool = temp_pool().await;
        let t = seed_teacher(&pool, "t").await;
        let class_id = add_class(&pool, t, "空班").await.unwrap();
        let r = import_students(&pool, class_id, &[]).await.unwrap();
        assert_eq!((r.added, r.updated, r.failed), (0, 0, 0));
    }

    // ───────────────────────── 错题分析（P1 内核 / P2 复习调度） ─────────────────────────

    /// 铺一套最小现场：老师 + 班 + 1 名学生 + 1 次作业 + 若干知识点，返回句柄。
    async fn seed_mistake_context(pool: &SqlitePool) -> (i32, i32, i32, i32, Vec<i32>) {
        let teacher = seed_teacher(pool, "wq").await;
        let class_id = add_class(pool, teacher, "错题班").await.unwrap();
        let student_id: i32 = sqlx::query_scalar(
            "INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?)
             RETURNING id",
        )
        .bind(class_id)
        .bind("0001")
        .bind("张三")
        .fetch_one(pool)
        .await
        .unwrap();
        let assignment_id =
            add_assignment(pool, class_id, "2026-10-01", "", "练习一", ExamType::Homework)
            .await
            .unwrap()
            .id;
        let parent: i32 = sqlx::query_scalar(
            "INSERT INTO knowledge_points (subject, parent_id, name) VALUES (?, NULL, ?) RETURNING id",
        )
        .bind("数学")
        .bind("一元二次方程")
        .fetch_one(pool)
        .await
        .unwrap();
        let child1: i32 = sqlx::query_scalar(
            "INSERT INTO knowledge_points (subject, parent_id, name) VALUES (?, ?, ?) RETURNING id",
        )
        .bind("数学")
        .bind(parent)
        .bind("判别式")
        .fetch_one(pool)
        .await
        .unwrap();
        let child2: i32 = sqlx::query_scalar(
            "INSERT INTO knowledge_points (subject, parent_id, name) VALUES (?, ?, ?) RETURNING id",
        )
        .bind("数学")
        .bind(parent)
        .bind("配方法")
        .fetch_one(pool)
        .await
        .unwrap();
        (
            teacher,
            class_id,
            assignment_id,
            student_id,
            vec![parent, child1, child2],
        )
    }

    /// 录错题必须：写错题行 + 掌握度按 BKT 下降 + 自动进复习队列（明天到期）。
    #[tokio::test]
    async fn test_add_wrong_question_writes_mastery_and_queue() {
        let pool = temp_pool().await;
        let (teacher, class_id, assignment_id, student_id, kps) = seed_mistake_context(&pool).await;
        let child = kps[1];

        let wq = add_wrong_question(&pool, student_id, assignment_id, child, "concept", 5.0, None)
            .await
            .unwrap();
        assert_eq!(wq.error_cause, "concept");
        assert_eq!(wq.student_id, student_id);

        // 掌握度：初值 0.2，做错后必须下降
        let (p, attempts): (f64, i32) = sqlx::query_as(
            "SELECT p_mastery, attempts FROM kp_mastery WHERE student_id = ? AND kp_id = ?",
        )
        .bind(student_id)
        .bind(child)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(p < 0.2, "做错后掌握度应低于先验 0.2：{p}");
        assert_eq!(attempts, 1);

        // 复习队列：一条、明天到期
        let due: String = sqlx::query_scalar(
            "SELECT due_at FROM review_schedule WHERE student_id = ?",
        )
        .bind(student_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let tomorrow = chrono::Local::now()
            .date_naive()
            + chrono::Duration::days(1);
        assert_eq!(due, tomorrow.format("%Y-%m-%d").to_string(), "录入日 + 1 天到期");

        // 队列查询走越权闸：别的老师看这个班要被挡
        let other = seed_teacher(&pool, "intruder").await;
        assert!(get_review_queue(&pool, other, class_id, None).await.is_err());
        assert!(get_review_queue(&pool, teacher, class_id, None).await.is_ok());
    }

    /// 非法错因（含空白题 `blank`）必须被挡下，绝不把脏数据喂给掌握度算法。
    #[tokio::test]
    async fn test_reject_invalid_error_cause() {
        let pool = temp_pool().await;
        let (_t, class_id, assignment_id, student_id, kps) = seed_mistake_context(&pool).await;
        let _ = class_id;
        for bad in ["blank", "concept!", "", "know"] {
            assert!(
                add_wrong_question(&pool, student_id, assignment_id, kps[1], bad, 0.0, None)
                    .await
                    .is_err(),
                "非法错因应被拒：{bad}"
            );
        }
        // 一条都没落库
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM wrong_questions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    /// 复习调度：通过 → 间隔 1→3→8，未通过 → 归零重来；出队后队列里就没它了。
    #[tokio::test]
    async fn test_record_redo_grows_and_resets_interval() {
        let pool = temp_pool().await;
        let (teacher, class_id, assignment_id, student_id, kps) = seed_mistake_context(&pool).await;
        add_wrong_question(&pool, student_id, assignment_id, kps[1], "compute", 3.0, None)
            .await
            .unwrap();
        let today = chrono::Local::now().date_naive();
        let fmt = |d: chrono::NaiveDate| d.format("%Y-%m-%d").to_string();
        let tomorrow = today + chrono::Duration::days(1);

        // 录入日 +1 天到期 → 今天没有、明天有一条
        assert!(
            get_review_queue(&pool, teacher, class_id, Some(&fmt(today)))
                .await
                .unwrap()
                .is_empty(),
            "刚录入的错题当天不进重做队列"
        );
        let queue = get_review_queue(&pool, teacher, class_id, Some(&fmt(tomorrow)))
            .await
            .unwrap();
        assert_eq!(queue.len(), 1, "明天应有一条待重做");
        assert_eq!(queue[0].error_cause, "compute", "错因要能从错题回溯出来");

        let r1 = record_redo(&pool, queue[0].review_id, true).await.unwrap();
        assert!(r1.passed && !r1.graduated);
        assert_eq!(r1.interval_days, 3, "第一次通过：round(1*2.5)=3");
        assert_eq!(
            r1.due_at,
            fmt(today + chrono::Duration::days(3)),
            "下次到期 = 重做日 + 间隔 3 天"
        );

        let r2 = record_redo(&pool, queue[0].review_id, true).await.unwrap();
        assert_eq!(r2.interval_days, 8, "第二次通过：round(3*2.6)≈8");

        let r3 = record_redo(&pool, queue[0].review_id, false).await.unwrap();
        assert!(!r3.passed && r3.interval_days == 1, "未通过归零重来：{r3:?}");

        // 反复重做直到「毕业」出队：每次推进都会把到期日往后挪，所以按日期游标往前找。
        let mut graduated = false;
        let mut offset = 1;
        while !graduated && offset <= 120 {
            let day = today + chrono::Duration::days(offset);
            let q = get_review_queue(&pool, teacher, class_id, Some(&fmt(day)))
                .await
                .unwrap();
            if q.is_empty() {
                offset += 1;
                continue;
            }
            graduated = record_redo(&pool, q[0].review_id, true).await.unwrap().graduated;
            offset += 1;
        }
        assert!(graduated, "连续通过后应毕业出队");
        let q = get_review_queue(&pool, teacher, class_id, Some(&fmt(tomorrow)))
            .await
            .unwrap();
        assert!(q.is_empty(), "出队后队列应为空");
    }

    /// 掌握度视图：叶子节点各自记录，父节点按子节点出题次数加权聚合。
    #[tokio::test]
    async fn test_get_student_mastery_aggregates_parent() {
        let pool = temp_pool().await;
        let (_t, class_id, assignment_id, student_id, kps) = seed_mistake_context(&pool).await;
        let _ = class_id;
        let (parent, child1, child2) = (kps[0], kps[1], kps[2]);

        // child1 错两次（掌握度更低）、child2 错一次
        for cause in ["concept", "concept"] {
            add_wrong_question(&pool, student_id, assignment_id, child1, cause, 0.0, None)
                .await
                .unwrap();
        }
        add_wrong_question(&pool, student_id, assignment_id, child2, "read", 0.0, None)
            .await
            .unwrap();

        let views = get_student_mastery(&pool, student_id, "数学").await.unwrap();
        let v1 = views.iter().find(|v| v.kp_id == child1).unwrap();
        let v2 = views.iter().find(|v| v.kp_id == child2).unwrap();
        // 系统性薄弱要求 concept 错 ≥ 3 次：本例只有 2 次，应判「散发性失误」
        assert!(!v1.is_systemic, "concept 错 2 次 → 散发性失误，不算系统性薄弱");
        assert!(v2.p_mastery > v1.p_mastery, "child2 只错一次，掌握度应更高");

        let pv = views.iter().find(|v| v.kp_id == parent).unwrap();
        assert!(
            (pv.p_mastery - ((v1.p_mastery * v1.attempts as f64) + (v2.p_mastery * v2.attempts as f64))
                / (v1.attempts as f64 + v2.attempts as f64))
                .abs()
                < 1e-6,
            "父节点必须是子节点按次数的加权均值：{:?}",
            pv
        );
        assert!(pv.parent_id.is_none(), "父知识点 parent_id 应为 None");
    }

    /// 同一个（学生, 知识点）反复作答，掌握度单调收敛且不越界。
    #[tokio::test]
    async fn test_mastery_monotonic_and_bounded() {
        let pool = temp_pool().await;
        let (_t, class_id, assignment_id, student_id, kps) = seed_mistake_context(&pool).await;
        let _ = class_id;
        let child = kps[1];
        // 上限 = 先验 + 单次「接触即进步」：做错只能把 p 从 0.2 抬到 0.35 以内，
        // 绝不能把反复出错的学生抬过「不稳定」线（0.60），否则预警会漏人。
        let ceiling = 0.2_f64 + 0.15 + 1e-9;
        for _ in 0..5 {
            add_wrong_question(&pool, student_id, assignment_id, child, "careless", 0.0, None)
                .await
                .unwrap();
            let (p,): (f64,) = sqlx::query_as(
                "SELECT p_mastery FROM kp_mastery WHERE student_id = ? AND kp_id = ?",
            )
            .bind(student_id)
            .bind(child)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert!(p.is_finite() && (0.0..=1.0).contains(&p), "掌握度越界：{p}");
            assert!(p <= ceiling, "连续做错，掌握度最多抬到 {ceiling}：{p}");
            assert!(p < 0.6, "反复出错不该摸到「不稳定」线：{p}");
        }
    }

    /// 知识点管理：建父子 → 列表父在前；同名/跨科目挂父被拒；有练习记录或子节点禁删。
    #[tokio::test]
    async fn test_knowledge_point_crud_guards() {
        let pool = temp_pool().await;
        let (_t, class_id, _aid, student_id, kps) = seed_mistake_context(&pool).await;
        let _ = class_id;
        let (parent, child1, _child2) = (kps[0], kps[1], kps[2]);

        // 列表：seed 已建 1 父 2 子，父必须排在最前
        let kps_all = list_knowledge_points(&pool, "数学").await.unwrap();
        assert_eq!(kps_all.len(), 3, "数学应有三条");
        assert_eq!(kps_all[0].id, parent, "父知识点排在最前");
        assert!(kps_all[0].parent_id.is_none());
        assert_eq!(kps_all[1].parent_id, Some(parent));

        // 同章节同名 → 拒绝；空名 → 拒绝
        assert!(create_knowledge_point(&pool, "数学", Some(parent), "判别式")
            .await
            .is_err(), "同章节同名应被 UNIQUE 语义拒绝");
        assert!(create_knowledge_point(&pool, "数学", None, "  ")
            .await
            .is_err(), "纯空白名称应被拒绝");

        // 父子必须同科目
        let other_parent = create_knowledge_point(&pool, "物理", None, "力学").await.unwrap();
        assert!(
            create_knowledge_point(&pool, "数学", Some(other_parent), "浮力")
                .await
                .is_err(),
            "跨科目挂父应被拒绝"
        );

        // 删除守卫：child1 已有错题记录（seed 里没录，这里录一条）→ 禁删；
        // parent 有子节点 → 禁删；无引用的空节点 → 可删。
        add_wrong_question(&pool, student_id, _aid, child1, "compute", 0.0, None)
            .await
            .unwrap();
        assert!(delete_knowledge_point(&pool, child1).await.is_err(), "有错题记录应禁删");
        assert!(delete_knowledge_point(&pool, parent).await.is_err(), "有子节点应禁删");
        let ok_del = delete_knowledge_point(&pool, other_parent).await.unwrap();
        assert_eq!(ok_del, other_parent, "无引用节点可删");
        assert!(
            delete_knowledge_point(&pool, other_parent).await.is_err(),
            "删除不存在的 id 应报错"
        );
    }

    /// 班级热力图：矩阵维度对齐、格子值/错因计数/系统性薄弱标记正确、越权被挡。
    #[tokio::test]
    async fn test_class_heatmap_matrix_and_guards() {
        let pool = temp_pool().await;
        let (teacher, class_id, assignment_id, student_id, kps) =
            seed_mistake_context(&pool).await;
        let (_parent, child1, child2) = (kps[0], kps[1], kps[2]);

        // child1：concept 错 3 次（触系统性薄弱）；child2：read 错 1 次
        for _ in 0..3 {
            add_wrong_question(&pool, student_id, assignment_id, child1, "concept", 0.0, None)
                .await
                .unwrap();
        }
        add_wrong_question(&pool, student_id, assignment_id, child2, "read", 0.0, None)
            .await
            .unwrap();

        let hm = get_class_heatmap(&pool, teacher, class_id, "数学").await.unwrap();
        assert_eq!(hm.subject, "数学");
        // 只有被练过的 kp 占列：父节点没有掌握度行，不出现
        assert_eq!(hm.kp_ids, vec![child1, child2], "列 = 有记录的 kp");
        assert_eq!(hm.kp_names.len(), 2);
        assert_eq!(hm.rows.len(), 1, "只有 seed 的一个学生");

        let row = &hm.rows[0];
        assert_eq!(row.student_id, student_id);
        assert_eq!(row.cells.len(), 2, "格子数与 kp_ids 对齐");
        let c1 = &row.cells[0];
        let c2 = &row.cells[1];
        assert!(c1.p_mastery.unwrap() < 0.2, "连错 3 次 concept，掌握度应低于先验");
        assert_eq!(c1.attempts, 3);
        let causes = c1.causes.as_ref().unwrap();
        assert_eq!((causes.concept, causes.compute, causes.read, causes.careless), (3, 0, 0, 0));
        assert!(c1.is_systemic, "concept 错 3 次且 p < 0.5 → 系统性薄弱");
        assert!(!c2.is_systemic, "read 错 1 次不判系统性薄弱");
        assert_eq!(c2.causes.as_ref().unwrap().read, 1);

        // 越权闸：别的老师看这个班要被挡
        let other = seed_teacher(&pool, "intruder2").await;
        assert!(
            get_class_heatmap(&pool, other, class_id, "数学")
                .await
                .is_err(),
            "越权查热力图应被拒"
        );
    }

    /// 三级树：建「章 → 节 → 考点」，DFS 序 + 树深正确；聚合自底向上
    /// （中间节点 = 子考点加权，根 = 中间节点加权）；删除守卫逐层生效。
    #[tokio::test]
    async fn test_three_level_kp_tree() {
        let pool = temp_pool().await;
        let (_t, class_id, assignment_id, student_id, _kps) = seed_mistake_context(&pool).await;
        let _ = class_id;

        let chapter = create_knowledge_point(&pool, "数学", None, "三角形").await.unwrap();
        let section = create_knowledge_point(&pool, "数学", Some(chapter), "全等三角形").await.unwrap();
        let leaf1 = create_knowledge_point(&pool, "数学", Some(section), "SSS 判定").await.unwrap();
        let leaf2 = create_knowledge_point(&pool, "数学", Some(section), "SAS 判定").await.unwrap();

        // 列表 = DFS 序：章(0) → 节(1) → 叶(2) → 叶(2)
        let list = list_knowledge_points(&pool, "数学").await.unwrap();
        let find = |id: i32| list.iter().find(|v| v.id == id).unwrap();
        assert_eq!(find(chapter).depth, 0);
        assert_eq!(find(section).depth, 1);
        assert_eq!(find(leaf1).depth, 2);
        assert_eq!(find(leaf2).depth, 2);
        let pos = |id: i32| list.iter().position(|v| v.id == id).unwrap();
        assert!(pos(chapter) < pos(section) && pos(section) < pos(leaf1), "DFS 父前子后");

        // 录错：leaf1 concept 错 2 次、leaf2 careless 错 1 次
        add_wrong_question(&pool, student_id, assignment_id, leaf1, "concept", 0.0, None)
            .await
            .unwrap();
        add_wrong_question(&pool, student_id, assignment_id, leaf1, "concept", 0.0, None)
            .await
            .unwrap();
        add_wrong_question(&pool, student_id, assignment_id, leaf2, "careless", 0.0, None)
            .await
            .unwrap();

        let views = get_student_mastery(&pool, student_id, "数学").await.unwrap();
        let v = |id: i32| views.iter().find(|x| x.kp_id == id).unwrap();
        let (vl1, vl2, vs, vc) = (v(leaf1), v(leaf2), v(section), v(chapter));

        // 中间节点 = 两个叶考点按子树 attempts 加权（leaf1 权重 2、leaf2 权重 1）
        // leaf1 concept 错 2 次 → 掌握度低于 leaf2 careless 错 1 次
        assert!(vl1.p_mastery < vl2.p_mastery, "concept 两次比 careless 一次更低");
        let expect_section =
            (vl1.p_mastery * 2.0 + vl2.p_mastery * 1.0) / 3.0;
        assert!(
            (vs.p_mastery - expect_section).abs() < 1e-9,
            "节 = 叶按 attempts 加权：{} vs {expect_section}",
            vs.p_mastery
        );
        assert_eq!(vs.attempts, 3, "中间节点 attempts = 子树总和");
        // 根 = 节的聚合值（单子节点 → 相等），attempts 沿树累加
        assert!((vc.p_mastery - vs.p_mastery).abs() < 1e-9, "根 = 节");
        assert_eq!(vc.attempts, 3);
        assert_eq!(vc.depth, 0, "根树深 0");

        // 删除守卫逐层生效：叶有记录禁删 → 节有子禁删 → 章有子禁删
        assert!(delete_knowledge_point(&pool, leaf1).await.is_err(), "有错题记录应禁删");
        assert!(delete_knowledge_point(&pool, section).await.is_err(), "有子节点应禁删");
        assert!(delete_knowledge_point(&pool, chapter).await.is_err(), "有子节点应禁删");
    }
    /// 学期总评端到端：建班 → 录成绩（含期中/期末）→ 导出 PDF 字节。
    ///
    /// 覆盖本轮两个用户决策的落地路径：
    /// 1. **"超过了 xx% 的同学"** —— 综合得分百分位必须随班级排名单调变化，
    ///    且第一名拿 100%、最后一名拿 0%（旧算法第一名只得 97）；
    /// 2. **"期中期末用分数"** —— 考试分数必须出现在报告里，且用归一化后的
    ///    百分制分数（模考系数 0.85），不转等级。
    #[tokio::test]
    async fn test_export_pdf_percentile_and_exam_scores() {
        let pool = temp_pool().await;
        let t = seed_teacher(&pool, "t").await;
        let class_id = add_class(&pool, t, "初三(2)班").await.unwrap();

        // 造 3 名学生（走 xlsx 导入，calamine 读前两列）
        let buf: Vec<u8> = {
            let mut wb = rust_xlsxwriter::Workbook::new();
            let ws = wb.add_worksheet();
            ws.write_string(0, 0, "学号").unwrap();
            ws.write_string(0, 1, "姓名").unwrap();
            for (i, name) in ["甲", "乙", "丙"].iter().enumerate() {
                let row = (i + 1) as u32;
                ws.write_string(row, 0, format!("{:03}", i + 1)).unwrap();
                ws.write_string(row, 1, *name).unwrap();
            }
            wb.save_to_buffer().unwrap()
        };
        import_students(&pool, class_id, &buf).await.unwrap();
        let students = list_students(&pool, class_id).await.unwrap();
        assert_eq!(students.len(), 3);
        let nums: Vec<&str> = students.iter().map(|s| s.student_number.as_str()).collect();
        assert_eq!(nums, vec!["001", "002", "003"], "list_students 应按学号升序");

        // 三次作业：常规 + 期中(final) + 期末(final)。分数刻意拉开差距。
        // 甲 90/88/86 → 最高；乙 80/78/76 → 中；丙 60/58/56 → 最低。
        let a_regular =
            add_assignment(&pool, class_id, "2026-03-01", "", "平时练习", ExamType::Regular)
                .await
                .unwrap();
        let a_mid = add_assignment(&pool, class_id, "2026-04-20", "", "期中考试", ExamType::Midterm)
            .await
            .unwrap();
        let a_final =
            add_assignment(&pool, class_id, "2026-06-25", "", "期末考试", ExamType::Final)
            .await
            .unwrap();

        // `scores[学生下标][作业下标]`：甲 90/88/86最高，乙 80/78/76 中，丙 60/58/56 最低。
        // 列顺序对应 [&a_regular, &a_mid, &a_final]。
        let scores = [[90.0, 88.0, 86.0], [80.0, 78.0, 76.0], [60.0, 58.0, 56.0]];
        for (si, st) in students.iter().enumerate() {
            for (ai, a) in [&a_regular, &a_mid, &a_final].iter().enumerate() {
                upsert_submissions_bulk(
                    &pool,
                    class_id,
                    vec![SubmissionDelta {
                        student_id: st.id,
                        assignment_id: a.id,
                        field: "score".into(),
                        value: Some(format!("{}", scores[si][ai])),
                    }],
                )
                .await
                .unwrap();
            }
        }

        // 百分位：综合得分第一（甲）应 100%，最后（丙）应 0%
        let (stats, exams) =
            crate::db::worker::aggregate_semester_with_exams(&pool, class_id)
                .await
                .unwrap();
        let dims = crate::report::compute_class_percentiles(&stats);
        // 按姓名定位（不依赖数组下标）
        let pct_of = |name: &str| -> f32 {
            let idx = stats
                .iter()
                .position(|s| s.student_name == name)
                .unwrap_or_else(|| panic!("统计里应有学生 {name}"));
            dims[idx].0[0].overall_percentile
        };
        assert!(
            (pct_of("甲") - 100.0).abs() < 0.01,
            "综合分最高的甲应超过 100% 的同侪，实际 {}",
            pct_of("甲")
        );
        assert!(
            pct_of("丙").abs() < 0.01,
            "综合分最低的丙不应超过任何同侪，实际 {}",
            pct_of("丙")
        );
        assert!(
            pct_of("甲") > pct_of("乙") && pct_of("乙") > pct_of("丙"),
            "百分位必须随综合分单调：甲 {} / 乙 {} / 丙 {}",
            pct_of("甲"),
            pct_of("乙"),
            pct_of("丙")
        );

        // 期中/期末分数：3 次考试聚合，且能按学生取到
        assert_eq!(
            exams.len(),
            3,
            "三次作业都是 is_exam 类型（Regular/Final/Final），应各自成为一次考试聚合"
        );
        // 按学号定位"甲"，避免依赖 students 的返回顺序
        let jia = students
            .iter()
            .find(|s| s.student_number == "001")
            .expect("应有 001 号学生（甲）");
        let mid = exams
            .iter()
            .find(|e| e.date == "2026-04-20")
            .expect("应含 4/20 那次期中考");
        let sc = mid.scores.get(&jia.id).copied().expect("甲应有期中分数");
        assert!(
            (sc - 88.0).abs() < 0.01,
            "期中考为 Final（系数 1.0），分数应原样保留 88，实际 {sc}"
        );
        // 常规作业那次也应有分数（Regular 系数 1.0）
        let regular = exams.iter().find(|e| e.date == "2026-03-01").expect("应含平时练习");
        assert!((regular.scores.get(&jia.id).copied().unwrap() - 90.0).abs() < 0.01);

        // 导出 PDF：应产出非空且是 PDF 魔数开头
        let bytes = export_pdf(&pool, t, class_id).await.unwrap();
        assert!(bytes.len() > 1000, "PDF 应有实质内容，实际 {} 字节", bytes.len());
        assert_eq!(&bytes[..5], b"%PDF-", "应以 %PDF- 开头");

        // 空班级应报错而不是 panic
        let empty = add_class(&pool, t, "空班").await.unwrap();
        assert!(export_pdf(&pool, t, empty).await.is_err(), "空班级应返回错误");
    }

    // ─────────────────────────── 学期评语（教师寄语） ───────────────────────────

    /// 造「老师 + 班 + 1 名学生」，返回 `(teacher_id, class_id, student_id)`。
    /// 学生直接 SQL 插（不走 xlsx）：评语这条链路只关心归属与唯一键，
    /// 没必要为它再拼一份二进制名单。
    async fn seed_comment_context(
        pool: &SqlitePool,
        teacher_name: &str,
        class_name: &str,
        number: &str,
        name: &str,
    ) -> (i32, i32, i32) {
        let teacher = seed_teacher(pool, teacher_name).await;
        let class_id = add_class(pool, teacher, class_name).await.unwrap();
        let student_id: i32 = sqlx::query_scalar(
            "INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(class_id)
        .bind(number)
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap();
        (teacher, class_id, student_id)
    }

    /// 评语全链路：写 → 覆盖不新增行 → 清空删行，且列表按班 + 学期过滤。
    #[tokio::test]
    async fn test_upsert_teacher_comment_cover_clear_and_filter() {
        let pool = temp_pool().await;
        let (t_a, class_a, stu_a) = seed_comment_context(&pool, "ta", "A班", "0001", "张三").await;
        let semester = resolve_semester(&pool, class_a).await.unwrap();
        assert!(
            semester.ends_with("学期"),
            "classes.semester 从没被写过，应回落到 \"<年> 学期\"，实际 {semester}"
        );

        // 没写过 → None（前端据此显示占位文案）
        assert!(
            get_teacher_comment(&pool, t_a, class_a, stu_a).await.unwrap().is_none()
        );

        upsert_teacher_comment(&pool, t_a, class_a, stu_a, &semester, "本学期作业完成度高，继续保持。")
            .await
            .unwrap();
        let c = get_teacher_comment(&pool, t_a, class_a, stu_a)
            .await
            .unwrap()
            .expect("应读到刚写的评语");
        assert!(c.text.contains("完成度高"), "正文应原样落库，不被改写");
        assert_eq!(c.kind, "teacher", "本期只有一个评价入口，kind 恒为 teacher");
        assert_eq!(c.class_id, class_a, "班级归属应记录为写入时的班级");
        assert!(!c.updated_at.is_empty(), "应记录修改时间");

        // 覆盖写第二次：仍是一条，不能变成两条（唯一键是 (student_id, semester)）
        upsert_teacher_comment(&pool, t_a, class_a, stu_a, &semester, "假期注意错题复盘。")
            .await
            .unwrap();
        let list = list_semester_comments(&pool, t_a, class_a, &semester)
            .await
            .unwrap();
        assert_eq!(list.len(), 1, "同一学生同一学期只允许一条评语（覆盖而非新增）");
        assert_eq!(list[0].text, "假期注意错题复盘。");

        // 别的学期是另一条评语，互不覆盖
        upsert_teacher_comment(&pool, t_a, class_a, stu_a, "2025 秋季学期", "上学期的话")
            .await
            .unwrap();
        assert_eq!(
            list_semester_comments(&pool, t_a, class_a, &semester)
                .await
                .unwrap()
                .len(),
            1,
            "换学期不能把本学期的评语吃掉"
        );

        // 清空：空白文本删行，不留空壳污染报告排版
        upsert_teacher_comment(&pool, t_a, class_a, stu_a, &semester, "   ")
            .await
            .unwrap();
        assert!(
            get_teacher_comment(&pool, t_a, class_a, stu_a).await.unwrap().is_none(),
            "空白评语应删行"
        );
        assert!(list_semester_comments(&pool, t_a, class_a, &semester)
            .await
            .unwrap()
            .is_empty());
    }

    /// 隔离闸门：别班老师既写不进也读不到；别班学生挂到本班名下必须被拒；超长被拒。
    #[tokio::test]
    async fn test_teacher_comment_forbidden_cases() {
        let pool = temp_pool().await;
        let (t_a, class_a, stu_a) = seed_comment_context(&pool, "ta", "A班", "0001", "张三").await;
        let semester = resolve_semester(&pool, class_a).await.unwrap();

        // 另一位老师 + 他自己的班（B 班）
        let other = seed_teacher(&pool, "other").await;
        let class_b = add_class(&pool, other, "B班").await.unwrap();
        let stu_b: i32 = sqlx::query_scalar(
            "INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(class_b)
        .bind("0001")
        .bind("李四")
        .fetch_one(&pool)
        .await
        .unwrap();

        upsert_teacher_comment(&pool, t_a, class_a, stu_a, &semester, "张三很棒")
            .await
            .unwrap();
        // 越权写入：别的老师不能往 A 班写
        assert!(
            upsert_teacher_comment(&pool, other, class_a, stu_a, &semester, "越权")
                .await
                .is_err(),
            "别班老师不能写评语"
        );
        // 越权读取：别班老师读不到 A 班评语
        assert!(
            get_teacher_comment(&pool, other, class_a, stu_a).await.is_err(),
            "别班老师读不到本班评语"
        );
        // 串班：B 班学生挂到 A 班名下，学生归属闸应拦住
        assert!(
            upsert_teacher_comment(&pool, t_a, class_a, stu_b, &semester, "串班")
                .await
                .is_err(),
            "学生不属于该班时必须拒绝写评语"
        );
        // 超长：前端 textarea 同步限长，后端也必须拒
        let too_long = "好".repeat(MAX_COMMENT_LEN + 1);
        assert!(
            upsert_teacher_comment(&pool, t_a, class_a, stu_a, &semester, &too_long)
                .await
                .is_err(),
            "超过 {} 字应被拒",
            MAX_COMMENT_LEN
        );
    }
}
