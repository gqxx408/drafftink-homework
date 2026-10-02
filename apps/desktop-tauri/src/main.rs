#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! drafftink 作业管理 —— Tauri v2 外壳（阶段 1.5：写入命令 + 登录会话）。
//!
//! 职责：启动 WebView，持有一个 `homework_core` 连接池（[AppState]），
//! 把只读/写入查询以 `#[tauri::command(rename_all = "camelCase")]` 形式暴露给前端 Vue3。
//! 所有业务逻辑都在 `homework_core::commands::facade`，本壳是“薄封装”。
//!
//! ## 鉴权（阶段 1.5 硬约束）
//! - `teacher_id` **绝不**由前端传入，一律来自本壳登录后托管的会话态
//!   （[AppState::current_user]）；未登录的查询/写入命令一律 `Err("请先登录…")`。
//! - 涉及具体班级的写入（新建作业 / 导入名单 / 删班）落库前先 `assert_class_owner`，
//!   越权（班级不属于当前账号）直接挡下，保证多教师数据隔离。

use base64::Engine;
use homework_core::commands::facade;
use homework_core::db::models::{ExamType, User, WrongQuestion};
use homework_core::mistake::{KpMasteryView, RedoResult, ReviewItem};
use serde::Serialize;
use sqlx::SqlitePool;
use std::sync::Mutex;
use tauri::Manager;
use tauri::State;

/// 跨进程单例：持有 homework-core 的连接池 + 当前登录教师（内存会话态，进程级）。
struct AppState {
    pool: SqlitePool,
    /// 登录后写入；未登录为 `None`。`Mutex` 仅为在命令间共享可变会话，
    /// 锁定仅在同步代码里短暂读取/克隆，**绝不**跨 `.await` 持有。
    current_user: Mutex<Option<LoggedInUser>>,
}

/// 登录会话里保存的精简教师信息（不缓存 `password_hash`，避免泄漏）。
#[derive(Clone)]
struct LoggedInUser {
    id: i32,
    username: String,
    display_name: String,
}

// ───────────────────────────── DTO（展示层契约） ─────────────────────────────
// 不复用 homework_core 的模型（它们只 derive `FromRow`、无 `Serialize`），
// 把“存储模型”与“网络契约”解耦，避免给 700+ 测试共享的模型加 Serialize 的 blast radius。

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClassDto {
    id: i32,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StudentDto {
    id: i32,
    class_id: i32,
    name: String,
    student_number: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AssignmentDto {
    id: i32,
    date: String,
    title: String,
    /// 落库字符串（regular / homework / quiz / mock / final / competition）。
    exam_type: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmissionDto {
    assignment_id: i32,
    student_id: i32,
    status: String,
    score: Option<String>,
    correction_status: String,
    wrong_questions: Option<String>,
    grade_level: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WarningDto {
    student_id: i32,
    warning_id: String,
    reason: String,
    severity: String,
    status: String,
    created_at: String,
}

/// 登录成功返回的教师账号（不含 `password_hash`）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserDto {
    id: i32,
    username: String,
    display_name: String,
}

/// xlsx 学生名单导入结果报告。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct XlsxImportReportDto {
    added: usize,
    updated: usize,
    failed: usize,
    failed_rows: Vec<FailedRowDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FailedRowDto {
    student_number: String,
    name: String,
}

/// 单笔单元格改动（前端 dirty 矩阵原子单元），从 `invoke` 收来后转成
/// `homework_core::db::models::SubmissionDelta` 交给 facade 批量落库。
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmissionDeltaDto {
    student_id: i32,
    assignment_id: i32,
    /// `status` / `score` / `grade` / `correction` / `wrong`
    field: String,
    /// `None` 表示清空该字段
    value: Option<String>,
}

// ───────────────────────────── 鉴权辅助 ─────────────────────────────

/// 从会话态取出当前教师 id；未登录返回 `Err`。
fn current_teacher_id(state: &State<'_, AppState>) -> Result<i32, String> {
    let guard = state.current_user.lock().unwrap();
    guard
        .as_ref()
        .ok_or_else(|| "请先登录后再操作".to_string())
        .map(|u| u.id)
}

fn to_user_dto(u: &User) -> UserDto {
    UserDto {
        id: u.id,
        username: u.username.clone(),
        display_name: u.display_name.clone(),
    }
}

// ───────────────────────────── 鉴权命令 ─────────────────────────────

#[tauri::command(rename_all = "camelCase")]
async fn login(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<UserDto, String> {
    let user = facade::login_user(&state.pool, &username, &password)
        .await
        .map_err(|e| e.to_string())?;
    let dto = to_user_dto(&user);
    *state.current_user.lock().unwrap() = Some(LoggedInUser {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
    });
    Ok(dto)
}

#[tauri::command(rename_all = "camelCase")]
async fn register(
    state: State<'_, AppState>,
    username: String,
    password: String,
    display_name: String,
) -> Result<UserDto, String> {
    let user = facade::register_user(&state.pool, &username, &password, &display_name)
        .await
        .map_err(|e| e.to_string())?;
    let dto = to_user_dto(&user);
    *state.current_user.lock().unwrap() = Some(LoggedInUser {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
    });
    Ok(dto)
}

#[tauri::command(rename_all = "camelCase")]
async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    *state.current_user.lock().unwrap() = None;
    Ok(())
}

/// 返回当前登录教师（未登录为 `null`）。供前端登录页/顶栏显示与路由守卫判断。
#[tauri::command(rename_all = "camelCase")]
async fn current_user(state: State<'_, AppState>) -> Result<Option<UserDto>, String> {
    let guard = state.current_user.lock().unwrap();
    Ok(guard.as_ref().map(|u| UserDto {
        id: u.id,
        username: u.username.clone(),
        display_name: u.display_name.clone(),
    }))
}

// ───────────────────────────── 只读命令（teacher_id 来自会话态） ─────────────────────────────

#[tauri::command(rename_all = "camelCase")]
async fn list_classes(state: State<'_, AppState>) -> Result<Vec<ClassDto>, String> {
    let teacher_id = current_teacher_id(&state)?;
    let classes = facade::list_classes(&state.pool, teacher_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(classes
        .into_iter()
        .map(|c| ClassDto { id: c.id, name: c.name })
        .collect())
}

#[tauri::command(rename_all = "camelCase")]
async fn list_students(
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Vec<StudentDto>, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    let students = facade::list_students(&state.pool, class_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(students
        .into_iter()
        .map(|s| StudentDto {
            id: s.id,
            class_id: s.class_id,
            name: s.name,
            student_number: s.student_number,
        })
        .collect())
}

#[tauri::command(rename_all = "camelCase")]
async fn list_assignments(
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Vec<AssignmentDto>, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    let assignments = facade::list_assignments(&state.pool, class_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(assignments
        .into_iter()
        .map(|a| AssignmentDto {
            id: a.id,
            date: a.date,
            title: a.title,
            exam_type: a.exam_type.as_str().to_string(),
        })
        .collect())
}

#[tauri::command(rename_all = "camelCase")]
async fn get_submissions(
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Vec<SubmissionDto>, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    let submissions = facade::get_submissions(&state.pool, class_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(submissions
        .into_iter()
        .map(|s| SubmissionDto {
            assignment_id: s.assignment_id,
            student_id: s.student_id,
            status: s.status,
            score: s.score,
            correction_status: s.correction_status,
            wrong_questions: s.wrong_questions,
            grade_level: s.grade_level,
        })
        .collect())
}

#[tauri::command(rename_all = "camelCase")]
async fn get_warnings(
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Vec<WarningDto>, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    let warnings = facade::get_warnings(&state.pool, class_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(warnings
        .into_iter()
        .map(|w| WarningDto {
            student_id: w.student_id,
            warning_id: w.warning_id,
            reason: w.reason,
            severity: w.severity,
            status: w.status,
            created_at: w.created_at.to_rfc3339(),
        })
        .collect())
}

#[tauri::command(rename_all = "camelCase")]
async fn save_submissions_bulk(
    state: State<'_, AppState>,
    class_id: i32,
    deltas: Vec<SubmissionDeltaDto>,
) -> Result<(), String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    use homework_core::db::models::SubmissionDelta;
    let deltas: Vec<SubmissionDelta> = deltas
        .into_iter()
        .map(|d| SubmissionDelta {
            student_id: d.student_id,
            assignment_id: d.assignment_id,
            field: d.field,
            value: d.value,
        })
        .collect();
    facade::upsert_submissions_bulk(&state.pool, class_id, deltas)
        .await
        .map_err(|e| e.to_string())
}

// ───────────────────────────── 写入命令（teacher_id 来自会话态，带越权闸） ─────────────────────────────

#[tauri::command(rename_all = "camelCase")]
async fn create_class(state: State<'_, AppState>, name: String) -> Result<i32, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::add_class(&state.pool, teacher_id, &name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "camelCase")]
async fn create_assignment(
    state: State<'_, AppState>,
    class_id: i32,
    date: String,
    content: String,
    exam_type: String,
) -> Result<i32, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    // 字符串 → ExamType；未知值回退 Regular（与 facade/中枢约定一致）。
    let exam = exam_type.parse::<ExamType>().unwrap_or(ExamType::Regular);
    let a = facade::add_assignment(&state.pool, class_id, &date, &content, exam)
        .await
        .map_err(|e| e.to_string())?;
    Ok(a.id)
}

#[tauri::command(rename_all = "camelCase")]
async fn import_students(
    state: State<'_, AppState>,
    class_id: i32,
    xlsx_base64: String,
) -> Result<XlsxImportReportDto, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&xlsx_base64)
        .map_err(|e| format!("base64 解码失败：{e}"))?;
    let report = facade::import_students(&state.pool, class_id, &bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(XlsxImportReportDto {
        added: report.added,
        updated: report.updated,
        failed: report.failed,
        failed_rows: report
            .failed_rows
            .into_iter()
            .map(|(student_number, name)| FailedRowDto { student_number, name })
            .collect(),
    })
}

#[tauri::command(rename_all = "camelCase")]
async fn delete_class(state: State<'_, AppState>, class_id: i32) -> Result<(), String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    facade::delete_class(&state.pool, class_id)
        .await
        .map_err(|e| e.to_string())
}

// ───────────────────────────── 错题分析（P1 内核 / P2 复习调度） ─────────────────────────────

/// 录进错题库的一条错题（对应 `homework_core::db::models::WrongQuestion`）。
///
/// 只回传前端马上要用的字段（id / 知识点 / 错因 / 指纹），`created_at` 这类留存的流水字段不外发。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WrongQuestionDto {
    id: i32,
    student_id: i32,
    assignment_id: i32,
    kp_id: i32,
    question_hash: String,
    error_cause: String,
    score_lost: f64,
}

fn to_wrong_question_dto(w: WrongQuestion) -> WrongQuestionDto {
    WrongQuestionDto {
        id: w.id,
        student_id: w.student_id,
        assignment_id: w.assignment_id,
        kp_id: w.kp_id,
        question_hash: w.question_hash,
        error_cause: w.error_cause,
        score_lost: w.score_lost,
    }
}

/// 录入一条错题：写错题 + 更新掌握度（BKT）+ 自动入复习队列，三件事一个事务。
///
/// `error_cause` 必须是 concept/compute/read/careless 四值之一，非法值直接报错，
/// 不让脏数据喂给掌握度算法；归属由 student/assignment 的外键约束兜底。
#[tauri::command(rename_all = "camelCase")]
async fn add_wrong_question(
    state: State<'_, AppState>,
    student_id: i32,
    assignment_id: i32,
    kp_id: i32,
    error_cause: String,
    score_lost: Option<f64>,
    question_hash: Option<String>,
) -> Result<WrongQuestionDto, String> {
    facade::add_wrong_question(
        &state.pool,
        student_id,
        assignment_id,
        kp_id,
        &error_cause,
        score_lost.unwrap_or(0.0),
        question_hash.as_deref(),
    )
    .await
    .map(to_wrong_question_dto)
    .map_err(|e| e.to_string())
}

/// 某生某科目的知识点掌握度（含父知识点按子节点加权聚合后的值）。
#[tauri::command(rename_all = "camelCase")]
async fn get_student_mastery(
    state: State<'_, AppState>,
    student_id: i32,
    subject: String,
) -> Result<Vec<KpMasteryView>, String> {
    facade::get_student_mastery(&state.pool, student_id, &subject)
        .await
        .map_err(|e| e.to_string())
}

/// 今日复习队列：某班当天该重做的错题（默认取今天；`day` 传 `YYYY-MM-DD` 可预览其它天）。
#[tauri::command(rename_all = "camelCase")]
async fn get_review_queue(
    state: State<'_, AppState>,
    class_id: i32,
    day: Option<String>,
) -> Result<Vec<ReviewItem>, String> {
    let teacher_id = current_teacher_id(&state)?;
    facade::get_review_queue(&state.pool, teacher_id, class_id, day.as_deref())
        .await
        .map_err(|e| e.to_string())
}

/// 重做一条复习题：`passed` = 通过。返回更新后的掌握度 / 下次间隔 / 是否已出队。
#[tauri::command(rename_all = "camelCase")]
async fn record_redo(
    state: State<'_, AppState>,
    review_id: i32,
    passed: bool,
) -> Result<RedoResult, String> {
    facade::record_redo(&state.pool, review_id, passed)
        .await
        .map_err(|e| e.to_string())
}

// ───────────────────────────── 启动 ─────────────────────────────

fn main() {
    // DB 路径：默认与 egui 桌面端共享 `./data/hw.db`，可用 `HW_DB_URL` 覆盖
    // （例如 `sqlite:///abs/path/to/hw.db`）以便只读网格直接看真实教师数据。
    let db_url =
        std::env::var("HW_DB_URL").unwrap_or_else(|_| "sqlite://./data/hw.db".to_string());

    tauri::Builder::default()
        .setup(move |app| {
            // 同步初始化连接池（本地 SQLite 连库 + 跑迁移很快），
            // 保证 State 在所有命令被调用前就绪，避免“还没连上库就进网格”。
            let pool = tauri::async_runtime::block_on(facade::init_db(&db_url)).unwrap_or_else(
                |e| {
                    eprintln!("❌ homework-core init_db 失败（{db_url}）：{e}");
                    std::process::exit(1);
                },
            );
            app.manage(AppState {
                pool,
                current_user: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            login,
            register,
            logout,
            current_user,
            list_classes,
            list_students,
            list_assignments,
            get_submissions,
            get_warnings,
            save_submissions_bulk,
            create_class,
            create_assignment,
            import_students,
            delete_class,
            // 错题分析（P1 内核 + P2 复习调度）
            add_wrong_question,
            get_student_mastery,
            get_review_queue,
            record_redo
        ])
        .run(tauri::generate_context!())
        .expect("error while running drafftink tauri application");
}
