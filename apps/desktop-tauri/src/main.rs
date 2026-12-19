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

use std::collections::HashMap;
use std::str::FromStr;

use homework_core::commands::facade;
use homework_core::commands::{HubCommand, HubSyncItem};
use homework_core::db::models::{ExamType, WrongQuestion};
use homework_core::mistake::{ClassHeatmap, KpMasteryView, RedoResult, ReviewItem};
use serde::Serialize;
use sqlx::SqlitePool;
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri::State;

mod grades_ods;
mod p2p_runtime;
mod updater;

/// 跨进程单例：持有 homework-core 的连接池 + 当前登录教师（内存会话态，进程级）。
struct AppState {
    pool: SqlitePool,
    /// 登录后写入；未登录为 `None`。`Mutex` 仅为在命令间共享可变会话，
    /// 锁定仅在同步代码里短暂读取/克隆，**绝不**跨 `.await` 持有。
    current_user: Mutex<Option<LoggedInUser>>,
    /// hw.db 所在目录（`./data`），供导出/备份等「写文件」命令定位。
    data_dir: std::path::PathBuf,
    /// P2P 节点生命周期（登录后启动；未就绪时单机模式照常可用）。
    /// 用 `Arc` 是因为启动 P2P 的后台任务要回写这个槽位，而 `State` 只能借用。
    p2p: Arc<Mutex<p2p_runtime::P2pSlot>>,
    /// hub REST 会话（双登录成功后写入）。`HubClient` 内部持 token，可共享 clone。
    /// `None` = 未连 hub / 登录失败降级，此时 mode=Server 会自动回落本地。
    hub_client: Arc<Mutex<Option<hub_sdk::HubClient>>>,
    /// 运行模式：`Local`（单机：hw.db + P2P）/ `Server`（C/S：PG 权威库）。
    /// **单一开关**：由 `HUB_API_URL` 决定，认证与数据源同源。
    /// 历史上的 `HUB_GRADE_SOURCE` 双开关已删除——它允许「认证在服务端、数据在本地」的
    /// 分裂配置（只配 URL 不配 GRADE_SOURCE 时新服务端化命令会静默走本地）。
    mode: Mode,
}

/// 运行模式（阶段 D 统一后的唯一开关）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// 单机：一切读写本地 hw.db，P2P 照旧。
    Local,
    /// C/S：数据在服务端 PG，本地只留登录态。
    Server,
}

impl Mode {
    /// 启动时读一次，运行期不变。配了 `HUB_API_URL` 即 C/S——认证与数据源必须同源。
    fn from_env() -> Self {
        Self::from_url(std::env::var("HUB_API_URL").ok().as_deref())
    }

    /// 纯判定（可单测）：URL 配了且非空 = C/S。
    fn from_url(url: Option<&str>) -> Self {
        if cp_mode_from_url(url) {
            Mode::Server
        } else {
            Mode::Local
        }
    }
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
    /// 学科（assignments.subject 列，界面展示用；空串 = 未填）。
    subject: String,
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

/// 一名学生某学期的教师寄语（「学期评语」面板读写用）。
///
/// `semester` 一并返回：前端要显示「2026 学期评语」，而学期名只能由后端按班级推导，
/// 让前端自己拼字符串迟早会和报告里的学期名对不上。清空评语后整行删除，
/// 这里也就不再返回（前端据此把输入框恢复成占位态）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TeacherCommentDto {
    student_id: i32,
    semester: String,
    text: String,
    /// 最后修改时间（"YYYY-MM-DD HH:MM:SS"）
    updated_at: String,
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

// ───────────────────────────── 鉴权命令 ─────────────────────────────

/// CP（C/S）模式：配了 HUB_API_URL 就走 hub/PG 认证，不再查本地 hw.db。
fn is_cp_mode() -> bool {
    cp_mode_from_url(std::env::var("HUB_API_URL").ok().as_deref())
}

/// 纯判定（可单测）：URL 配了且非空 = C/S 模式。
fn cp_mode_from_url(url: Option<&str>) -> bool {
    url.map(|v| !v.trim().is_empty()).unwrap_or(false)
}

/// 当前是否走服务端权威库写/读路径。
/// 条件：C/S 模式（配了 `HUB_API_URL`）且已建立 hub 会话（有 JWT）。
/// 否则一律本地——单机/降级路径必须照常可用。
fn use_server_backend(state: &AppState) -> Option<hub_sdk::HubClient> {
    if state.mode != Mode::Server {
        return None;
    }
    state.hub_client.lock().unwrap().clone()
}

#[tauri::command(rename_all = "camelCase")]
async fn login(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<UserDto, String> {
    let (id, login_name, display_name) = if is_cp_mode() {
        // CP 模式：认证源是 PG（经 hub-api），本地 hw.db 不参与认证。
        // hub 登录失败直接报错——配了 hub 却让本地登进去，会静默降级成单机数据，
        // 与用户看到的「已登录」不一致（比降级读更危险）。
        let client = hub_sdk::HubClient::new(
            std::env::var("HUB_API_URL").unwrap().trim().trim_end_matches('/'),
            "",
        );
        client
            .login(&username, &password)
            .await
            .map_err(|e| format!("服务端登录失败：{e}"))?;
        *state.hub_client.lock().unwrap() = Some(client.clone());
        // JWT sub 就是 PG username；UserDto.id 用服务端的业务库主键（PG users.id）。
        // 阶段 D：不再建本地影子账号——CP 模式下所有数据都在服务端，本地不需要教师行。
        let sub = client.current_user_id();
        let name = if sub.is_empty() { username.clone() } else { sub };
        // 拿不到业务库主键就让 CP 登录失败——teacher_id=0 会让所有归属校验失准，
        // 表现为「能登录但看不到任何班级」，比登不进去更难排查。
        let id = client
            .current_pg_user_id()
            .ok_or_else(|| "服务端未返回用户 id（userId），无法在服务端模式下定位教师身份".to_string())?;
        (id, name.clone(), name)
    } else {
        // 单机模式：原本地 hw.db 认证不变。
        let user = facade::login_user(&state.pool, &username, &password)
            .await
            .map_err(|e| e.to_string())?;
        (user.id, user.username, user.display_name)
    };

    let dto = UserDto {
        id,
        username: login_name.clone(),
        display_name: display_name.clone(),
    };
    *state.current_user.lock().unwrap() = Some(LoggedInUser {
        id,
        username: login_name,
        display_name: display_name.clone(),
    });
    // 登录之后才启动 P2P：节点要向同事自报姓名（见 p2p_runtime 模块头）。
    start_p2p(&state, &display_name);
    Ok(dto)
}

#[tauri::command(rename_all = "camelCase")]
async fn register(
    state: State<'_, AppState>,
    username: String,
    password: String,
    display_name: String,
) -> Result<UserDto, String> {
    let (id, login_name, display_name) = if is_cp_mode() {
        // CP 模式：账号建在服务端 PG（注册即登录），本地不留任何教师行（阶段 D 已删影子账号）。
        let client = hub_sdk::HubClient::new(
            std::env::var("HUB_API_URL").unwrap().trim().trim_end_matches('/'),
            "",
        );
        client
            .register(&username, &password, &display_name)
            .await
            .map_err(|e| format!("服务端注册失败：{e}"))?;
        *state.hub_client.lock().unwrap() = Some(client.clone());
        let sub = client.current_user_id();
        let name = if sub.is_empty() { username.clone() } else { sub };
        // 同 login：拿不到业务库主键即注册失败，不静默用 0。
        let id = client
            .current_pg_user_id()
            .ok_or_else(|| "服务端未返回用户 id（userId），无法在服务端模式下定位教师身份".to_string())?;
        (id, name.clone(), name)
    } else {
        let user = facade::register_user(&state.pool, &username, &password, &display_name)
            .await
            .map_err(|e| e.to_string())?;
        (user.id, user.username, user.display_name)
    };

    let dto = UserDto {
        id,
        username: login_name.clone(),
        display_name: display_name.clone(),
    };
    *state.current_user.lock().unwrap() = Some(LoggedInUser {
        id,
        username: login_name,
        display_name: display_name.clone(),
    });
    start_p2p(&state, &display_name);
    Ok(dto)
}

#[tauri::command(rename_all = "camelCase")]
async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    *state.current_user.lock().unwrap() = None;
    // 清 hub 会话：下次登录必须用新口令重新认证，避免沿用旧 JWT。
    *state.hub_client.lock().unwrap() = None;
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
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .list_classes()
            .await
            .map_err(|e| format!("服务端读取班级失败：{e}"))?;
        return Ok(rows.into_iter().map(|c| ClassDto { id: c.id, name: c.name }).collect());
    }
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
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .list_students(class_id)
            .await
            .map_err(|e| format!("服务端读取学生失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .map(|s| StudentDto {
                id: s.id,
                class_id: s.class_id,
                name: s.name,
                student_number: s.student_number,
            })
            .collect());
    }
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
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .list_assignments(class_id)
            .await
            .map_err(|e| format!("服务端读取作业失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .map(|a| AssignmentDto {
                id: a.id,
                date: a.date,
                title: a.title,
                subject: a.subject,
                exam_type: a.exam_type,
            })
            .collect());
    }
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
            subject: a.subject,
            exam_type: a.exam_type.as_str().to_string(),
        })
        .collect())
}

#[tauri::command(rename_all = "camelCase")]
async fn get_submissions(
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Vec<SubmissionDto>, String> {
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .get_submissions(class_id)
            .await
            .map_err(|e| format!("服务端读取提交失败：{e}"))?;
        return Ok(rows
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
            .collect());
    }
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
    subject: Option<String>,
) -> Result<Vec<WarningDto>, String> {
    // C/S 模式：预警由服务端在写成绩时重算并落 PG，桌面只读服务端缓存。
    // 注意服务端端点是「按班读全部学科」，科目筛选在桌面做（与本地 get_warnings
    // 传 subject 触发重算的语义不同——服务端重算已由写路径负责，读不应再改数据）。
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .class_warnings(class_id)
            .await
            .map_err(|e| format!("服务端读取预警失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .filter(|w| {
                // 服务端 warning_id 形如 `p2p-...-{subject}-{kind}`，按学科名筛选。
                // subject 与预警 reason 里的学科标签一致时保留；None 全收。
                subject.as_ref().is_none_or(|s| {
                    let s = homework_core::subject::canon(s);
                    w.warning_id.contains(&s)
                })
            })
            .map(|w| WarningDto {
                student_id: w.student_id,
                warning_id: w.warning_id,
                reason: w.reason,
                severity: w.severity,
                status: w.status,
                created_at: w.created_at,
            })
            .collect());
    }

    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    // subject = None 时本班各科都算；传学科名只算那一科（#82 学科参数化）。
    let warnings = facade::get_warnings(&state.pool, class_id, subject)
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

    // 服务端权威路径（C/S）：JWT 由 HubClient 注入，归属由服务端按 claims 校验，
    // 不在本地重复 assert；落库在服务端，故**不做本地 P2P 广播**——
    // 单机模式下 bcast 的是「本地刚落的分数」，C/S 模式下本地库没有这些数据，
    // 广播出去等于把未落库的内容发给同事（顺序语义反了）。
    if let Some(client) = use_server_backend(&state) {
        let wire: Vec<hub_sdk::SubmissionDeltaWire> = deltas
            .into_iter()
            .map(|d| hub_sdk::SubmissionDeltaWire {
                student_id: d.student_id,
                assignment_id: d.assignment_id,
                field: d.field,
                value: d.value,
            })
            .collect();
        client
            .save_submissions(class_id, &wire)
            .await
            .map_err(|e| format!("服务端保存成绩失败：{e}"))?;
        return Ok(());
    }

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
    // 先按 (作业, 学生) 去重：老师一次可能拖动选区批量改，同一格会送来好几条 delta。
    let mut pairs: Vec<(i32, i32)> = deltas
        .iter()
        .map(|d| (d.assignment_id, d.student_id))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    facade::upsert_submissions_bulk(&state.pool, class_id, deltas)
        .await
        .map_err(|e| e.to_string())?;
    // 落库成功后才广播：顺序反了会把「还没存进去的分数」发给同事。
    broadcast_grades(&state, &pairs).await;
    Ok(())
}

// ───────────────────────────── 写入命令（teacher_id 来自会话态，带越权闸） ─────────────────────────────

#[tauri::command(rename_all = "camelCase")]
async fn create_class(state: State<'_, AppState>, name: String) -> Result<i32, String> {
    if let Some(client) = use_server_backend(&state) {
        let c = client
            .create_class(&name)
            .await
            .map_err(|e| format!("服务端建班失败：{e}"))?;
        return Ok(c.id);
    }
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
    // 学科（可选；不传/空 = 未填，assignments.subject 落空串）。
    subject: Option<String>,
) -> Result<i32, String> {
    if let Some(client) = use_server_backend(&state) {
        let exam = exam_type.parse::<ExamType>().unwrap_or(ExamType::Regular);
        let a = client
            .create_assignment(class_id, &date, &content, exam.as_str(), subject.as_deref())
            .await
            .map_err(|e| format!("服务端建作业失败：{e}"))?;
        return Ok(a.id);
    }
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    // 字符串 → ExamType；未知值回退 Regular（与 facade/中枢约定一致）。
    let exam = exam_type.parse::<ExamType>().unwrap_or(ExamType::Regular);
    let a = facade::add_assignment(
        &state.pool,
        class_id,
        &date,
        subject.as_deref().unwrap_or(""),
        &content,
        exam,
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(a.id)
}

/// 导入学生名单：弹原生「打开文件」对话框让老师选 xlsx，直接读盘解析。
///
/// 为什么不再走 `<input type="file">` + base64（2026-10-02 统一改造）：
/// 浏览器原生控件弹的是**网页风格**的文件选择器，样式、筛选、多选都和 Tauri 的
/// 原生对话框不一样，同一屏里"一个原生框、一个网页框"割裂得很明显。现在导入/导出
/// Excel/导出 PDF 三条路径统一成同一套原生对话框语义：
/// - **取消 = 返回 `None`**，不碰磁盘、不落半成品（前端据此显示"已取消导入"）；
/// - 归属校验放在弹框**之前**：不是自己的班，压根不该去翻老师磁盘上的名单；
/// - xlsx 是打包压缩的二进制，走 base64 经 IPC 传只是一倍体积的浪费，
///   直接 `fs::read` 读本地路径更省也更少一层编码出错的机会。
#[tauri::command(rename_all = "camelCase")]
async fn import_students_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Option<XlsxImportReportDto>, String> {
    let teacher_id = current_teacher_id(&state)?;
    // 服务端模式下归属由服务端按 JWT 校验（本地库可能没有这个班，不能在此误拒）。
    if use_server_backend(&state).is_none() {
        facade::assert_class_owner(&state.pool, teacher_id, class_id)
            .await
            .map_err(|e| e.to_string())?;
    }

    let picked = tauri_plugin_dialog::DialogExt::dialog(&app)
        .file()
        .add_filter("Excel 名单", &["xlsx", "xls"])
        // 注意：这里必须是 blocking_pick_file —— 插件 2.x 里"打开文件"的入口叫
        // pick_file，save_file 是一对；写成 blocking_open_file 会直接编译不过。
        .blocking_pick_file();

    let Some(handle) = picked else {
        return Ok(None); // 老师点了取消：什么都不做
    };
    let path = handle
        .into_path()
        .map_err(|e| format!("无法解析所选文件：{e}"))?;
    let bytes =
        std::fs::read(&path).map_err(|e| format!("读取名单失败（{}）：{e}", path.display()))?;

    // 服务端权威路径：名单字节直发服务端，解析与落库都在服务端（同一份解析口径）。
    if let Some(client) = use_server_backend(&state) {
        let report = client
            .import_students(class_id, &bytes)
            .await
            .map_err(|e| format!("服务端导入名单失败：{e}"))?;
        return Ok(Some(XlsxImportReportDto {
            added: report.added,
            updated: report.updated,
            failed: report.failed,
            failed_rows: report.failed_rows.into_iter().map(|(n, v)| FailedRowDto {
                student_number: n,
                name: v,
            }).collect(),
        }));
    }

    let report = facade::import_students(&state.pool, class_id, &bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(XlsxImportReportDto {
        added: report.added,
        updated: report.updated,
        failed: report.failed,
        failed_rows: report
            .failed_rows
            .into_iter()
            .map(|(student_number, name)| FailedRowDto { student_number, name })
            .collect(),
    }))
}

#[tauri::command(rename_all = "camelCase")]
async fn delete_class(state: State<'_, AppState>, class_id: i32) -> Result<(), String> {
    if let Some(client) = use_server_backend(&state) {
        return client
            .delete_class(class_id)
            .await
            .map_err(|e| format!("服务端删班失败：{e}"));
    }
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

/// 知识点（管理页与补标下拉共用；`parentId = null` 表示章节根）。
/// 直接复用 homework-core 的 `KnowledgePointView`（DFS 序 + 树深，已 derive Serialize）。
use homework_core::db::models::KnowledgePointView;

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
    if let Some(client) = use_server_backend(&state) {
        let w = client
            .add_wrong_question(
                student_id,
                assignment_id,
                kp_id,
                &error_cause,
                score_lost.unwrap_or(0.0),
                question_hash.as_deref(),
            )
            .await
            .map_err(|e| format!("服务端录错题失败：{e}"))?;
        return Ok(WrongQuestionDto {
            id: w.id,
            student_id: w.student_id,
            assignment_id: w.assignment_id,
            kp_id: w.kp_id,
            question_hash: w.question_hash,
            error_cause: w.error_cause,
            score_lost: w.score_lost,
        });
    }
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
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .get_student_mastery(student_id, &subject)
            .await
            .map_err(|e| format!("服务端读掌握度失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .map(|m| KpMasteryView {
                kp_id: m.kp_id,
                kp_name: m.kp_name,
                parent_id: m.parent_id,
                p_mastery: m.p_mastery,
                attempts: m.attempts,
                // 同 record_redo：level 是 p 的纯函数，本地重算。
                level: homework_core::mistake::mastery::level_of(m.p_mastery).label(),
                is_systemic: m.is_systemic,
                depth: m.depth,
            })
            .collect());
    }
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
    // 服务端与本地同语义：day 缺省 = 今天，可预览其它天。
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .get_review_queue(class_id, day.as_deref())
            .await
            .map_err(|e| format!("服务端读复习队列失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .map(|r| ReviewItem {
                review_id: r.review_id,
                student_id: r.student_id,
                student_name: r.student_name,
                kp_id: r.kp_id,
                kp_name: r.kp_name,
                error_cause: r.error_cause,
                question_hash: r.question_hash,
                due_at: r.due_at,
                interval_days: r.interval_days,
                streak: r.streak,
            })
            .collect());
    }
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
    if let Some(client) = use_server_backend(&state) {
        let r = client
            .record_redo(review_id, passed)
            .await
            .map_err(|e| format!("服务端记录重做失败：{e}"))?;
        return Ok(RedoResult {
            review_id: r.review_id,
            passed: r.passed,
            p_mastery: r.p_mastery,
            // level 是 p 的纯函数（mistake::mastery::level_of），本地重算即可，
            // 避免 String → &'static str 的所有权纠缠；两端算法同源，结果一致。
            level: homework_core::mistake::mastery::level_of(r.p_mastery).label(),
            interval_days: r.interval_days,
            ease: r.ease,
            due_at: r.due_at,
            graduated: r.graduated,
        });
    }
    facade::record_redo(&state.pool, review_id, passed)
        .await
        .map_err(|e| e.to_string())
}

// ───────────────────────────── 知识点管理（查/建/删） ─────────────────────────────
// 知识点是全局共享的科目树（无班级/教师维度），所以只做登录闸，不做班级归属闸。

/// 某科目全部知识点（DFS 序 + 树深）。未登录拒绝。
#[tauri::command(rename_all = "camelCase")]
async fn list_knowledge_points(
    state: State<'_, AppState>,
    subject: String,
) -> Result<Vec<KnowledgePointView>, String> {
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .list_knowledge_points(&subject)
            .await
            .map_err(|e| format!("服务端读知识点失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .map(|k| KnowledgePointView {
                id: k.id,
                subject: k.subject,
                parent_id: k.parent_id,
                name: k.name,
                depth: k.depth,
            })
            .collect());
    }
    current_teacher_id(&state)?;
    facade::list_knowledge_points(&state.pool, &subject)
        .await
        .map_err(|e| e.to_string())
}

/// 新建知识点（可挂父级，父子必须同科目），返回新 id。
#[tauri::command(rename_all = "camelCase")]
async fn create_knowledge_point(
    state: State<'_, AppState>,
    subject: String,
    parent_id: Option<i32>,
    name: String,
) -> Result<i32, String> {
    if let Some(client) = use_server_backend(&state) {
        return client
            .create_knowledge_point(&subject, parent_id, &name)
            .await
            .map_err(|e| format!("服务端建知识点失败：{e}"));
    }
    current_teacher_id(&state)?;
    facade::create_knowledge_point(&state.pool, &subject, parent_id, &name)
        .await
        .map_err(|e| e.to_string())
}

/// 删除知识点（有练习记录或子节点时拒绝——外键 CASCADE 会连带丢学生历史），返回被删 id。
#[tauri::command(rename_all = "camelCase")]
async fn delete_knowledge_point(
    state: State<'_, AppState>,
    kp_id: i32,
) -> Result<i32, String> {
    if let Some(client) = use_server_backend(&state) {
        return client
            .delete_knowledge_point(kp_id)
            .await
            .map_err(|e| format!("服务端删知识点失败：{e}"));
    }
    current_teacher_id(&state)?;
    facade::delete_knowledge_point(&state.pool, kp_id)
        .await
        .map_err(|e| e.to_string())
}

/// 班级热力图（doc 3.4 教学盲区检测）：行=学生、列=知识点，格子=掌握度+错因分布+系统性薄弱。
#[tauri::command(rename_all = "camelCase")]
async fn get_class_heatmap(
    state: State<'_, AppState>,
    class_id: i32,
    subject: String,
) -> Result<ClassHeatmap, String> {
    if let Some(client) = use_server_backend(&state) {
        let h = client
            .get_class_heatmap(class_id, &subject)
            .await
            .map_err(|e| format!("服务端读热力图失败：{e}"))?;
        return Ok(ClassHeatmap {
            subject: h.subject,
            kp_ids: h.kp_ids,
            kp_names: h.kp_names,
            rows: h
                .rows
                .into_iter()
                .map(|r| homework_core::mistake::HeatmapRow {
                    student_id: r.student_id,
                    name: r.name,
                    student_number: r.student_number,
                    cells: r
                        .cells
                        .into_iter()
                        .map(|c| homework_core::mistake::HeatmapCell {
                            p_mastery: c.p_mastery,
                            attempts: c.attempts,
                            causes: c.causes.map(|x| homework_core::mistake::CauseCounts {
                                concept: x.concept,
                                compute: x.compute,
                                read: x.read,
                                careless: x.careless,
                            }),
                            is_systemic: c.is_systemic,
                        })
                        .collect(),
                })
                .collect(),
        });
    }
    let teacher_id = current_teacher_id(&state)?;
    facade::get_class_heatmap(&state.pool, teacher_id, class_id, &subject)
        .await
        .map_err(|e| e.to_string())
}

/// 文件名里的班级名清掉 Windows 非法字符（`/\:*?"<>|`），换成下划线。
///
/// 为什么必须做：默认文件名里带了班级名，而老师常把班级叫「高三(1)班/理科A班」，
/// 斜杠和括号在 SaveFile 对话框里会被原生层直接拒绝，弹个错误框比什么都糟糕。
/// 导出 PDF / Excel 两条路都用这一个函数，保证行为一致。
fn sanitize_file_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// 构造默认文件名（时间戳保证同一天多次导出不互相覆盖）。
fn default_file_name(prefix: &str, class_name: &str, ext: &str) -> String {
    format!(
        "{prefix}-{}-{}.{ext}",
        sanitize_file_name(class_name),
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    )
}

/// 读成绩单快照：通过 `GradeStore` 端口取数，与具体存储（本地 SQLite / 将来 HTTP）解耦。
///
/// C/S 迁移第一步的关键接缝：命令层不再认 `SqlitePool` 的查询细节，只认端口。
/// driver 按**当前登录态**每次现造，不缓存归属结论——数据库可能被另一个进程改动，
/// 缓存的「已验证」会过期。越权/未登录的错误由端口以稳定 `CoreError` 返回。
async fn load_grade_snapshot(
    state: &State<'_, AppState>,
    class_id: i32,
) -> Result<(String, Vec<String>, Vec<Vec<String>>), String> {
    use homework_ports::grade::GradeStore;

    let teacher_id = current_teacher_id(state)?;

    // 注入点：按配置 + 会话现造 driver，调用方（下方矩阵构造）完全不认具体类型。
    // 降级纪律：配了 http 但没连上 hub（登录失败/未登录）→ 回落本地，不让导出卡死。
    let store: Box<dyn GradeStore> = match state.mode {
        Mode::Server => match state.hub_client.lock().unwrap().as_ref() {
            Some(client) => Box::new(hub_sdk::HttpGradeStore::new(std::sync::Arc::new(
                client.clone(),
            ))),
            None => {
                tracing::warn!("C/S 模式但无 hub 会话，回落本地库");
                Box::new(homework_core::grade_store::SqliteGradeStore::new(
                    state.pool.clone(),
                    teacher_id,
                ))
            }
        },
        Mode::Local => Box::new(homework_core::grade_store::SqliteGradeStore::new(
            state.pool.clone(),
            teacher_id,
        )),
    };
    let snapshot = store
        .grade_snapshot(class_id)
        .await
        .map_err(|e| e.message())?;

    // 把端口快照压成「表头 + 每生一行」的字符串矩阵。
    // 单元格口径与旧 xlsx 完全一致：分数照抄；无分且非「已交」写状态原文；其余留空。
    let sub_map: HashMap<(i32, i32), _> = snapshot
        .submissions
        .iter()
        .map(|s| ((s.student_id, s.assignment_id), s))
        .collect();
    let mut headers = vec!["学号".to_string(), "姓名".to_string()];
    for a in &snapshot.assignments {
        headers.push(format!("{} {}", a.date, a.title));
    }
    let mut rows = Vec::with_capacity(snapshot.students.len());
    for st in &snapshot.students {
        let mut row = vec![st.student_number.clone(), st.name.clone()];
        for a in &snapshot.assignments {
            let cell = match sub_map.get(&(st.id, a.id)) {
                Some(sub) => match sub.score.as_deref() {
                    Some(s) if !s.trim().is_empty() => s.to_string(),
                    // 不发明缩写——缺交判定本就该结构化，状态原文才是档案口径
                    _ if sub.status != "已交" => sub.status.clone(),
                    _ => String::new(),
                },
                None => String::new(),
            };
            row.push(cell);
        }
        rows.push(row);
    }
    Ok((snapshot.class_name, headers, rows))
}

/// 先渲染字节、再弹「另存为」：让老师在等待期间就能选好位置，
/// 也避免选了路径才发现没有数据、留下一个空文件。两条导出链都遵守这个顺序。
fn pick_export_path(
    app: &tauri::AppHandle,
    default_name: &str,
    default_dir: &std::path::Path,
    label: &str,
    ext: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    let Some(target) = tauri_plugin_dialog::DialogExt::dialog(app)
        .file()
        .set_file_name(default_name)
        .set_directory(default_dir)
        .add_filter(label, &[ext])
        .blocking_save_file()
    else {
        return Ok(None); // 用户取消：不落盘、不留下半成品
    };
    let path = target
        .into_path()
        .map_err(|e| format!("无法解析所选路径：{e}"))?;
    Ok(Some(path))
}

/// 导出某班成绩为可编辑 xlsx：行=学生（学号/姓名），列=每次作业；
/// 分数照抄，未交/请假等无分格子写状态原文。
///
/// 与 [`export_semester_pdf`] 同构：先渲染出字节，**再弹原生「另存为」**让老师自选位置，
/// 取消时返回 `None`（不落盘、不留下半成品）。返回保存后的完整路径。
#[tauri::command(rename_all = "camelCase")]
async fn export_grades_xlsx(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Option<String>, String> {
    use rust_xlsxwriter::Workbook;

    let (class_name, headers, rows) = load_grade_snapshot(&state, class_id).await?;

    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    // 列宽：默认宽度装不下「2026-12-17（期P58-61）」这种表头，老师打开就是
    // 一串挤在一起的文字（截图反馈）。学号/姓名固定宽；作业列按表头字符数
    // 给足余量（中文按 2 个字符宽估），并设上限避免超长标题撑爆屏幕。
    for (ci, h) in headers.iter().enumerate() {
        let width = match ci {
            0 => 12.0, // 学号
            1 => 12.0, // 姓名
            _ => {
                let visual: f64 = h
                    .chars()
                    .map(|c| if c.is_ascii() { 1.0 } else { 2.0 })
                    .sum();
                (visual + 4.0).clamp(18.0, 42.0)
            }
        };
        sheet
            .set_column_width(ci as u16, width)
            .map_err(|e| e.to_string())?;
        sheet
            .write(0, ci as u16, h.as_str())
            .map_err(|e| e.to_string())?;
    }
    for (ri, row) in rows.iter().enumerate() {
        for (ci, cell) in row.iter().enumerate() {
            if cell.is_empty() {
                continue;
            }
            sheet
                .write((ri + 1) as u32, ci as u16, cell.as_str())
                .map_err(|e| e.to_string())?;
        }
    }
    let bytes = book
        .save_to_buffer()
        .map_err(|e| format!("生成 Excel 失败：{e}"))?;

    let default_name = default_file_name("成绩", &class_name, "xlsx");
    let default_dir = state.data_dir.join("exports");
    let _ = std::fs::create_dir_all(&default_dir);
    let Some(path) = pick_export_path(&app, &default_name, &default_dir, "Excel 文件", "xlsx")? else {
        return Ok(None);
    };
    std::fs::write(&path, bytes).map_err(|e| format!("保存失败：{e}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 导出成绩单为 ODS（ODF 1.2 / ISO/IEC 26300），十年归档推荐格式。
///
/// 与 xlsx 共用 [`load_grade_snapshot`]（同一份端口快照 + 矩阵构造），所以两种格式的
/// 单元格逐格一致；差异只在 ODS 额外带一个「导出说明」sheet 与归档元信息。
/// 数值成绩会写成 ODS 的 float 单元格（可直接求和），显示文本仍保留原文；
/// 等级（优/良）与状态（未交/免做）按字符串写，不会被误当成数字。
#[tauri::command(rename_all = "camelCase")]
async fn export_grades_ods(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Option<String>, String> {
    let (class_name, headers, rows) = load_grade_snapshot(&state, class_id).await?;

    let sheet = grades_ods::Sheet {
        name: "成绩单",
        headers: &headers,
        rows: &rows,
        numeric_from: 2, // 前两列是学号/姓名，第三列起才是成绩
    };
    let exported_at = chrono::Local::now().to_rfc3339();
    let meta = grades_ods::ArchiveMeta {
        exported_at: &exported_at,
        class_name: &class_name,
        schema: "grades-v1",
    };
    let bytes = grades_ods::build_grades_ods(&sheet, &meta)?;

    let default_name = default_file_name("成绩", &class_name, "ods");
    let default_dir = state.data_dir.join("exports");
    let _ = std::fs::create_dir_all(&default_dir);
    let Some(path) = pick_export_path(&app, &default_name, &default_dir, "ODF 表格", "ods")? else {
        return Ok(None);
    };
    std::fs::write(&path, bytes).map_err(|e| format!("保存失败：{e}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 把服务端的班级数据搬进一个**内存 SQLite**，让 core 的 export_pdf 照常渲染。
///
/// 为什么这么绕：学期报告的排版/百分位/评语排版都在 core 里（`facade::export_pdf`
/// 绑 `SqlitePool`），在服务端重写一遍聚合逻辑必然与本地漂移。搬数据而不是搬算法，
/// 两端拿到的是同一份渲染代码——零漂移。
///
/// 内存库用 core 自己的迁移建表（`init_db_at`），列结构与本地 hw.db 完全一致。
async fn materialize_class_for_report(
    client: &hub_sdk::HubClient,
    class_id: i32,
    teacher_id: i32,
) -> Result<(sqlx::SqlitePool, String), String> {
    let pool = homework_core::db::init_db_at("sqlite::memory:")
        .await
        .map_err(|e| format!("准备报告数据失败：{e}"))?;
    let classes = client
        .list_classes()
        .await
        .map_err(|e| format!("服务端读取班级失败：{e}"))?;
    let class = classes
        .into_iter()
        .find(|c| c.id == class_id)
        .ok_or_else(|| format!("服务端没有班级 {class_id}"))?;
    sqlx::query("INSERT OR REPLACE INTO classes (id, teacher_id, name) VALUES (?,?,?)")
        .bind(class_id)
        .bind(teacher_id)
        .bind(&class.name)
        .execute(&pool)
        .await
        .map_err(|e| format!("写入班级失败：{e}"))?;
    // 教师行：core 的评语归属校验按 teacher_id 走，这里给内存库补一条占位行。
    sqlx::query(
        "INSERT OR REPLACE INTO users (id, username, password_hash, display_name)
         VALUES (?,?,?,?)",
    )
    .bind(teacher_id)
    .bind("report-user")
    .bind("report")
    .bind("报告教师")
    .execute(&pool)
    .await
    .map_err(|e| format!("写入教师行失败：{e}"))?;

    for s in client
        .list_students(class_id)
        .await
        .map_err(|e| format!("服务端读取学生失败：{e}"))?
    {
        sqlx::query(
            "INSERT OR REPLACE INTO students (id, class_id, student_number, name) VALUES (?,?,?,?)",
        )
        .bind(s.id)
        .bind(s.class_id)
        .bind(&s.student_number)
        .bind(&s.name)
        .execute(&pool)
        .await
        .map_err(|e| format!("写入学生失败：{e}"))?;
    }
    for a in client
        .list_assignments(class_id)
        .await
        .map_err(|e| format!("服务端读取作业失败：{e}"))?
    {
        sqlx::query(
            "INSERT OR REPLACE INTO assignments (id, class_id, date, subject, title, exam_type)
             VALUES (?,?,?,?,?,?)",
        )
        .bind(a.id)
        .bind(class_id)
        .bind(&a.date)
        .bind(&a.subject)
        .bind(&a.title)
        .bind(&a.exam_type)
        .execute(&pool)
        .await
        .map_err(|e| format!("写入作业失败：{e}"))?;
    }
    for s in client
        .get_submissions(class_id)
        .await
        .map_err(|e| format!("服务端读取提交失败：{e}"))?
    {
        sqlx::query(
            "INSERT OR REPLACE INTO submissions
                 (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level)
             VALUES (?,?,?,?,?,?,?)",
        )
        .bind(s.assignment_id)
        .bind(s.student_id)
        .bind(&s.status)
        .bind(&s.score)
        .bind(&s.correction_status)
        .bind(&s.wrong_questions)
        .bind(&s.grade_level)
        .execute(&pool)
        .await
        .map_err(|e| format!("写入提交失败：{e}"))?;
    }
    // 评语：core 按 (student_id, semester) 取；学期名要与 resolve_semester 同口径。
    let semester = sqlx::query_scalar::<_, Option<String>>("SELECT semester FROM classes WHERE id = ?")
        .bind(class_id)
        .fetch_one(&pool)
        .await
        .map_err(|e| format!("读取学期失败：{e}"))?
        .unwrap_or_default();
    let semester = if semester.trim().is_empty() {
        format!("{} 学期", chrono::Utc::now().format("%Y"))
    } else {
        semester
    };
    for c in client
        .list_class_comments(class_id)
        .await
        .map_err(|e| format!("服务端读取评语失败：{e}"))?
    {
        sqlx::query(
            "INSERT OR REPLACE INTO teacher_comments
                 (student_id, class_id, semester, kind, text, author, created_at, updated_at)
             VALUES (?,?,?,'teacher',?,?,datetime('now'),datetime('now'))",
        )
        .bind(c.student_id)
        .bind(class_id)
        .bind(&semester)
        .bind(&c.text)
        .bind("报告教师")
        .execute(&pool)
        .await
        .map_err(|e| format!("写入评语失败：{e}"))?;
    }
    Ok((pool, class.name))
}

/// 导出某班学期总评 PDF（整班一份多页，每生一页），**弹原生「另存为」让用户选位置**。
///
/// 与 [`export_grades_xlsx`] 同构：先 `assert_class_owner` 做归属校验，再调内核
/// `facade::export_pdf` 拿字节，最后写到老师选的目录并把绝对路径返回给前端；
/// 取消时返回 `None`（不落盘、不留下半成品）。
///
/// 报告内容要点（2026-10-02 实现）：
/// - 顶部总结论给出**六维加权综合得分**与"超过了班内 xx% 的同学"（百分位口径）；
/// - 期中/期末/模考以**分数**呈现（不转等级），并并排给班均；
/// - 逐维度表列出个人/班均/超越百分位，便于家长看清差距在哪个维度；
/// - 末尾「教师寄语」是老师手写的那一段（教师单独录入，空则整块省略），
///   之后才是家长签字栏——寄语占了几行，签字栏自动往下顺延，不会撞版。
#[tauri::command(rename_all = "camelCase")]
async fn export_semester_pdf(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Option<String>, String> {
    // C/S 模式：数据在服务端，先搬到内存 SQLite 再调 core 渲染（算法零复制）。
    if let Some(client) = use_server_backend(&state) {
        let teacher_id = state
            .current_user
            .lock()
            .unwrap()
            .as_ref()
            .map(|u| u.id)
            .unwrap_or(0);
        let (pool, class_name) = materialize_class_for_report(&client, class_id, teacher_id).await?;
        let bytes = facade::export_pdf(&pool, teacher_id, class_id)
            .await
            .map_err(|e| e.to_string())?;
        return save_pdf_via_dialog(&app, &state, bytes, &class_name);
    }
    let teacher_id = current_teacher_id(&state)?;
    facade::assert_class_owner(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;

    let class_name = facade::list_classes(&state.pool, teacher_id)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|c| c.id == class_id)
        .map(|c| c.name)
        .unwrap_or_else(|| format!("班级{class_id}"));

    // 内核负责数据准备 + 排版渲染（含中文字体解析），失败时错误信息已带原因。
    // 注意：**先渲染再问路径**——让用户在等待渲染期间就能在对话框里选好位置，
    // 也避免用户选了路径后发现根本导不出（无成绩/无学生）却留下空文件。
    let bytes = facade::export_pdf(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())?;
    save_pdf_via_dialog(&app, &state, bytes, &class_name)
}

/// 把渲染好的 PDF 交给老师选位置落盘（原生「另存为」；取消 = None，不留半成品）。
fn save_pdf_via_dialog(
    app: &tauri::AppHandle,
    state: &State<'_, AppState>,
    bytes: Vec<u8>,
    class_name: &str,
) -> Result<Option<String>, String> {
    // 默认文件名：`学期总评-{班级}-{时间戳}.pdf`（非法字符已由 helper 清掉）。
    let default_name = default_file_name("学期总评", class_name, "pdf");

    // 默认目录：`data/reports/`（相对 data_dir，即程序目录下的 data/）。
    let default_dir = state.data_dir.join("reports");
    let _ = std::fs::create_dir_all(&default_dir);

    // 弹原生「另存为」对话框，让老师自己决定存到哪（桌面、U盘、微信文件夹…）。
    // 取消时返回 None —— 不做任何落盘，不留下半成品。
    let picked = tauri_plugin_dialog::DialogExt::dialog(app)
        .file()
        .set_file_name(&default_name)
        .set_directory(&default_dir)
        .add_filter("PDF 文件", &["pdf"])
        .blocking_save_file();

    let Some(target) = picked else {
        return Ok(None);
    };

    let path = target
        .into_path()
        .map_err(|e| format!("无法解析所选路径：{e}"))?;

    // 兜底：若用户选了只读位置/磁盘满，这里报错而不是静默失败。
    std::fs::write(&path, bytes).map_err(|e| format!("保存失败：{e}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

// ─────────────────────────────── 本地成绩分析仪（G9 切片） ───────────────────────────────

/// 本地成绩分析仪：选一份阅卷系统导出的成绩表 → 本地分析 → 另存为**单文件 HTML 报告**。
///
/// 文件交互与导入/导出同构（原生对话框、取消 = `None`）。隐私默认最严格：
/// 不输出全班排名（设计方案 §七），学号不脱敏但报告只留在老师自己选的位置。
///
/// 列映射规则：优先用成绩表同目录同名 `.grade.json` 模板（可复现导入）；
/// 没有则**自动识别**写草稿——答案无法从学生作答里猜出，草稿里用 `?` 占位，
/// 校验失败时把草稿路径与缺的答案一并告诉老师，补填后重试即可。
#[tauri::command(rename_all = "camelCase")]
async fn analyze_grades_to_html(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    // 1) 原生「打开文件」选成绩表（取消 = None）
    let Some(picked) = DialogExt::dialog(&app)
        .file()
        .add_filter("成绩表 Excel", &["xlsx", "xls"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let xlsx = picked.into_path().map_err(|e| format!("无法解析所选路径：{e}"))?;

    // 2) 列映射：同名模板优先，否则自动识别写草稿
    let draft_path = xlsx.with_extension("grade.json");
    let (spec, is_draft) = if draft_path.exists() {
        let json =
            std::fs::read_to_string(&draft_path).map_err(|e| format!("读列映射失败：{e}"))?;
        (
            ga_core::ImportSpec::from_json(&json).map_err(|e| format!("列映射解析失败：{e}"))?,
            false,
        )
    } else {
        let grid = ga_core::import::read_grid_first_sheet(&xlsx).map_err(|e| e.to_string())?;
        let draft = ga_core::spec::autodetect(&grid).spec;
        std::fs::write(&draft_path, draft.to_json().map_err(|e| e.to_string())?)
            .map_err(|e| format!("写草稿失败：{e}"))?;
        (draft, true)
    };
    if let Err(e) = spec.validate() {
        if is_draft {
            return Err(format!(
                "自动识别草稿尚未补齐（{}）。\n{e}\n\
                 请用文本编辑器打开草稿：把每道客观题的 answer 从 \"?\" 改成正确选项、\
                 核对各题分值与 full_score，然后重新生成。",
                draft_path.display()
            ));
        }
        return Err(format!("列映射校验失败：{e}"));
    }

    // 3) 本地分析（毫秒级，直接算）
    let data = ga_core::import::read_exam(&xlsx, &spec).map_err(|e| e.to_string())?;
    let title = xlsx
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let report = ga_core::AnalysisReport::build(&data, &title, &Default::default())
        .map_err(|e| e.to_string())?;

    // 4) 原生「另存为」写单文件 HTML（默认进 data/reports/，与 PDF 导出同目录约定）
    let default_name = default_file_name("成绩分析", &title, "html");
    let default_dir = state.data_dir.join("reports");
    let _ = std::fs::create_dir_all(&default_dir);
    let Some(target) = DialogExt::dialog(&app)
        .file()
        .set_file_name(&default_name)
        .set_directory(&default_dir)
        .add_filter("HTML 报告", &["html"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = target
        .into_path()
        .map_err(|e| format!("无法解析所选路径：{e}"))?;
    let privacy = ga_core::PrivacyOptions::default();
    std::fs::write(&path, ga_core::html::render_html(&report, &privacy))
        .map_err(|e| format!("保存失败：{e}"))?;

    // 5) 存入分析库（data/analyzer.db）——跨考次追踪的数据源；放在另存为之前，
    //    存档失败早失败，不留「HTML 已导但曲线缺考次」的暗坑。
    //    注意：命令本身跑在 tokio 上，直接 await，**不能**再嵌套 block_on。
    let date = ga_core::store::today_iso();
    let db_path = state.data_dir.join("analyzer.db");
    let db_str = db_path.to_string_lossy().to_string();
    let pool = ga_core::store::open_db(&db_str)
        .await
        .map_err(|e| e.to_string())?;
    ga_core::store::save_exam(&pool, &report, &data, &date)
        .await
        .map_err(|e| e.to_string())?;

    Ok(Some(path.to_string_lossy().to_string()))
}

/// 分析库里已存考次（倒序），供「跨考次追踪」面板选择。
#[tauri::command(rename_all = "camelCase")]
async fn analyzer_list_exams(state: State<'_, AppState>) -> Result<Vec<AnalyzerExamDto>, String> {
    use sqlx::Row; // SqliteRow::get 是 trait 方法
    let pool = open_analyzer_pool(&state).await?;
    let rows = sqlx::query(
        "SELECT e.id, e.name, e.exam_date, IFNULL(s.n, 0) AS n
         FROM exam e LEFT JOIN exam_stat s ON s.exam_id = e.id
         ORDER BY e.exam_date DESC, e.id DESC",
    )
    .fetch_all(&pool)
    .await
    .map_err(|e| format!("读考次失败：{e}"))?;
    Ok(rows
        .into_iter()
        .map(|r| AnalyzerExamDto {
            id: r.get::<i64, _>("id"),
            name: r.get::<String, _>("name"),
            date: epoch_to_date_iso(r.get::<Option<i64>, _>("exam_date")),
            n: r.get::<i64, _>("n"),
        })
        .collect())
}

/// 分析库里出现过的学生（下拉选人用，按 code 排序）。
#[tauri::command(rename_all = "camelCase")]
async fn analyzer_list_students(
    state: State<'_, AppState>,
) -> Result<Vec<AnalyzerStudentDto>, String> {
    use sqlx::Row;
    let pool = open_analyzer_pool(&state).await?;
    let rows = sqlx::query(
        "SELECT code, MAX(name) AS name FROM student GROUP BY code ORDER BY code",
    )
    .fetch_all(&pool)
    .await
    .map_err(|e| format!("读学生失败：{e}"))?;
    Ok(rows
        .into_iter()
        .map(|r| AnalyzerStudentDto {
            code: r.get::<String, _>("code"),
            name: r.get::<Option<String>, _>("name").unwrap_or_default(),
        })
        .collect())
}

/// 某学生的跨考次成长数据 + 现成的 T 分数曲线 SVG（前端 v-html 直接渲染）。
#[tauri::command(rename_all = "camelCase")]
async fn analyzer_growth_curve(
    state: State<'_, AppState>,
    code: String,
) -> Result<AnalyzerCurveDto, String> {
    let pool = open_analyzer_pool(&state).await?;
    let points = ga_core::store::growth_curve(&pool, &code)
        .await
        .map_err(|e| e.to_string())?;
    let svg = ga_core::svg::growth_curve_svg(&points);
    Ok(AnalyzerCurveDto { points, svg })
}

/// 打开（必要时建表）`data/analyzer.db` 连接。调用方都在 tokio async 命令里，直接 await。
async fn open_analyzer_pool(state: &State<'_, AppState>) -> Result<sqlx::SqlitePool, String> {
    let db_path = state.data_dir.join("analyzer.db");
    let db_str = db_path.to_string_lossy().to_string();
    ga_core::store::open_db(&db_str)
        .await
        .map_err(|e| e.to_string())
}

fn epoch_to_date_iso(secs: Option<i64>) -> String {
    // ga_core::store 的换算是私有的；这里用同款 Hinnant 算法的只读副本
    let Some(secs) = secs else { return "—".into() };
    let days = secs.div_euclid(86400);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Serialize)]
struct AnalyzerExamDto {
    id: i64,
    name: String,
    date: String,
    n: i64,
}

#[derive(Serialize)]
struct AnalyzerStudentDto {
    code: String,
    name: String,
}

#[derive(Serialize)]
struct AnalyzerCurveDto {
    points: Vec<ga_core::GrowthPoint>,
    svg: String,
}

// ─────────────────────────────── 学期评语（教师寄语） ───────────────────────────────

/// 读一名学生的学期评语（教师寄语）。没写过返回 `null`。
///
/// 学期名由后端按班级推导——和总评 PDF 用的是同一个 [`facade::resolve_semester`]，
/// 前端不必自己拼字符串，也就不可能出现「面板存在 A 学期、报告画在 B 学期」。
///
/// 这是唯一一处「按学生单独写」的录入：老师点开某个学生，改这一段话即可，
/// 不做整班批量面板（2026-10-03 的产品确认）。
#[tauri::command(rename_all = "camelCase")]
async fn get_teacher_comment(
    state: State<'_, AppState>,
    class_id: i32,
    student_id: i32,
) -> Result<Option<TeacherCommentDto>, String> {
    if let Some(client) = use_server_backend(&state) {
        let c = client
            .get_teacher_comment(class_id, student_id)
            .await
            .map_err(|e| format!("服务端读评语失败：{e}"))?;
        return Ok(c.map(|c| TeacherCommentDto {
            student_id: c.student_id,
            semester: c.semester,
            text: c.text,
            updated_at: c.updated_at,
        }));
    }
    let teacher_id = current_teacher_id(&state)?;
    let c = facade::get_teacher_comment(&state.pool, teacher_id, class_id, student_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(c.map(|c| TeacherCommentDto {
        student_id: c.student_id,
        semester: c.semester,
        text: c.text,
        updated_at: c.updated_at,
    }))
}

/// 写（或清空）一名学生的学期评语。`text` 为空白时清空：删行，不留空壳。
///
/// 长度上限由内核 [`facade::MAX_COMMENT_LEN`] 把关（PDF 版式只留 4 行位置），
/// 超长直接报错而不是截断保存——悄悄截掉老师的句子比报错更伤。
#[tauri::command(rename_all = "camelCase")]
async fn save_teacher_comment(
    state: State<'_, AppState>,
    class_id: i32,
    student_id: i32,
    text: String,
) -> Result<(), String> {
    if let Some(client) = use_server_backend(&state) {
        return client
            .save_teacher_comment(class_id, student_id, &text)
            .await
            .map_err(|e| format!("服务端存评语失败：{e}"));
    }
    let teacher_id = current_teacher_id(&state)?;
    let semester = facade::resolve_semester(&state.pool, class_id)
        .await
        .map_err(|e| e.to_string())?;
    facade::upsert_teacher_comment(
        &state.pool,
        teacher_id,
        class_id,
        student_id,
        &semester,
        &text,
    )
    .await
    .map_err(|e| e.to_string())
}

/// 在资源管理器里打开导出好的文件（或其所在文件夹）。
///
/// 为什么需要：`export_semester_pdf` 返回的是一串路径字符串，老师看到
/// 「已导出：D:\...\学期总评-XXX班-20261002.pdf」时仍需自己去找文件。
/// 加这个命令让提示行可点击，一键直达。
#[tauri::command(rename_all = "camelCase")]
fn reveal_path(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("文件不存在：{path}"));
    }
    // 用 explorer 打开所在目录并选中该文件——比直接打开 PDF 更稳妥：
    // 即使文件正被别的程序占用，目录也总能打开，老师能看到文件并存手动双击。
    tauri_plugin_opener::OpenerExt::opener(&app)
        .reveal_item_in_dir(p)
        .map_err(|e| e.to_string())
}

/// 读取当前生效的服务器地址（含来源，供登录页展示）。
/// 环境变量优先于配置文件——与 apply_hub_config 的口径一致。
#[tauri::command(rename_all = "camelCase")]
fn get_hub_api_url(state: State<'_, AppState>) -> serde_json::Value {
    let env_url = std::env::var("HUB_API_URL").ok().filter(|s| !s.trim().is_empty());
    let file_url = std::fs::read_to_string(state.data_dir.join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|c| c.get("hubApiUrl").and_then(|v| v.as_str()).map(str::to_string))
        .filter(|s| !s.trim().is_empty());
    let effective = env_url.clone().or_else(|| file_url.clone()).unwrap_or_default();
    serde_json::json!({
        "url": effective,
        "source": if env_url.is_some() { "environment" } else if file_url.is_some() { "config" } else { "none" },
    })
}

/// 保存服务器地址到 data/config.json。空串 = 清空（回到单机模式）。
/// 改地址需重启 App 生效——Mode 在启动时读一次，运行期不变。
#[tauri::command(rename_all = "camelCase")]
fn set_hub_api_url(state: State<'_, AppState>, url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.is_empty() && !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("服务器地址必须以 http:// 或 https:// 开头".into());
    }
    let path = state.data_dir.join("config.json");
    std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")))
        .map_err(|e| format!("创建配置目录失败：{e}"))?;
    let cfg = serde_json::json!({ "hubApiUrl": trimmed });
    let text = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("保存配置失败：{e}"))?;
    Ok(())
}

/// 启动时检查 Gitee release 是否有比本机构建更新的版本。
/// 本地开发构建（未注入 BUILD_TIME）返回 None，前端据此不显示任何提示。
#[tauri::command(rename_all = "camelCase")]
async fn check_app_update() -> Option<updater::UpdateInfo> {
    updater::check_update().await
}

/// 下载更新安装包到用户下载目录，返回落盘路径供前端展示。
#[tauri::command(rename_all = "camelCase")]
async fn download_app_update(asset_name: String, url: String) -> Result<String, String> {
    updater::download_update(asset_name, url).await
}

/// 订正追踪：某班每次作业的订正进度（待订正/已订正/二次订正计数，按日期倒序）。
#[tauri::command(rename_all = "camelCase")]
async fn get_correction_summary(
    state: State<'_, AppState>,
    class_id: i32,
) -> Result<Vec<homework_core::db::models::CorrectionRow>, String> {
    if let Some(client) = use_server_backend(&state) {
        let rows = client
            .correction_summary(class_id)
            .await
            .map_err(|e| format!("服务端读订正汇总失败：{e}"))?;
        return Ok(rows
            .into_iter()
            .map(|r| homework_core::db::models::CorrectionRow {
                assignment_id: r.assignment_id,
                date: r.date,
                title: r.title,
                total: r.total,
                pending: r.pending,
                done: r.done,
                re_correct: r.re_correct,
            })
            .collect());
    }
    let teacher_id = current_teacher_id(&state)?;
    facade::correction_summary(&state.pool, teacher_id, class_id)
        .await
        .map_err(|e| e.to_string())
}

/// 确认一条本机预警（Open → Acknowledged）。返回是否真的翻了状态。
#[tauri::command(rename_all = "camelCase")]
async fn ack_warning(
    state: State<'_, AppState>,
    warning_id: String,
) -> Result<bool, String> {
    if let Some(client) = use_server_backend(&state) {
        // CP 模式：确认服务端 PG local_warnings（与 class_warnings 同源），
        // 归属由服务端按 warning_id → 学生 → 班级自行校验，不传 class_id。
        client
            .ack_warning(&warning_id)
            .await
            .map_err(|e| format!("服务端确认预警失败：{e}"))?;
        return Ok(true);
    }
    let teacher_id = current_teacher_id(&state)?;
    facade::ack_warning(&state.pool, teacher_id, &warning_id)
        .await
        .map_err(|e| e.to_string())
}

// ───────────────────────────── P2P（同事同步） ─────────────────────────────

/// P2P 状态（状态栏数据源）。**未登录也能查**——界面要显示「未登录 / 未启动」。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct P2pStatusDto {
    /// `off`（未启动）/ `starting`（装配中）/ `on`（就绪）/ `error`（降级为单机）/
    /// `server`（C/S 模式：数据由服务端 PG 共享，P2P 停用）。
    state: String,
    peer_id: String,
    display_name: String,
    subject: String,
    started_at: String,
    /// 本机监听的 libp2p 地址（同事拨号用的就是这个）。
    listen_addrs: Vec<String>,
    /// 同步通道是否可用（None = 还没上报）。
    connection: Option<bool>,
    connected: usize,
    peer_names: Vec<String>,
    /// 待确认（TOFU）同事：昵称 + PeerId 前 8 位。
    pending: Vec<String>,
    trusted: Vec<p2p_runtime::PeerDto>,
    /// 通道 B 共享目录（None = 未开启）。
    sync_folder: Option<String>,
    last_file_sync: Option<(String, usize, u64)>,
    last_error: Option<String>,
    /// 装配失败时的原因（`state = "error"` 才有）。
    boot_error: Option<String>,
}

/// 克隆一份运行时句柄（`Arc` 克隆后立刻放锁，绝不跨 `.await` 持锁）。
fn p2p_runtime_of(state: &AppState) -> Option<Arc<p2p_runtime::P2pRuntime>> {
    let guard = match state.p2p.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    match &*guard {
        p2p_runtime::P2pSlot::On { rt, .. } => Some(Arc::clone(rt)),
        _ => None,
    }
}

/// 装配失败的原因（`None` = 没失败过）。
fn p2p_boot_error(state: &AppState) -> Option<String> {
    let guard = match state.p2p.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    match &*guard {
        p2p_runtime::P2pSlot::Failed(msg) => Some(msg.clone()),
        _ => None,
    }
}

/// P2P 状态快照。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_status(state: State<'_, AppState>) -> Result<P2pStatusDto, String> {
    let mut dto = P2pStatusDto {
        state: "off".to_string(),
        peer_id: String::new(),
        display_name: String::new(),
        subject: String::new(),
        started_at: String::new(),
        listen_addrs: Vec::new(),
        connection: None,
        connected: 0,
        peer_names: Vec::new(),
        pending: Vec::new(),
        trusted: Vec::new(),
        sync_folder: None,
        last_file_sync: None,
        last_error: None,
        boot_error: None,
    };
    // C/S 模式：P2P 故意不启（见 start_p2p）。明确回报 server，不再显示空转假状态。
    if is_cp_mode() {
        dto.state = "server".to_string();
        dto.boot_error = Some("C/S 模式：数据由服务端共享，无需 P2P".to_string());
        return Ok(dto);
    }
    if let Some(msg) = p2p_boot_error(&state) {
        dto.state = "error".to_string();
        dto.boot_error = Some(msg);
        return Ok(dto);
    }
    let Some(rt) = p2p_runtime_of(&state) else { return Ok(dto) };
    dto.state = "on".to_string();
    dto.peer_id = rt.peer_id.clone();
    dto.display_name = rt.display_name.clone();
    dto.subject = rt.subject.clone();
    dto.started_at = rt.started_at.clone();
    dto.sync_folder = rt.sync.sync_folder();
    dto.trusted = rt.peers.trusted().into_iter().map(Into::into).collect();
    let cache = rt
        .status
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|p| p.into_inner().clone());
    dto.connection = cache.connection;
    dto.connected = cache.connected;
    dto.peer_names = cache.peer_names;
    dto.pending = cache.pending;
    dto.last_file_sync = cache.last_file_sync;
    dto.last_error = cache.last_error;
    dto.listen_addrs = rt.node.my_addrs();
    Ok(dto)
}

/// 取 UI → worker 的命令通道（P2P 未就绪时给一句人话，而不是静默丢弃）。
async fn p2p_cmd_tx(state: &AppState) -> Result<tokio::sync::mpsc::Sender<HubCommand>, String> {
    // C/S 模式：P2P 故意不启，所有 p2p_* 操作给明确提示，绝不操作空转节点。
    if is_cp_mode() {
        return Err("C/S 模式：数据由服务端共享，无需 P2P 操作".to_string());
    }
    let tx = {
        let guard = match state.p2p.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match &*guard {
            p2p_runtime::P2pSlot::On { tx, .. } => Some(tx.clone()),
            p2p_runtime::P2pSlot::Starting => None,
            p2p_runtime::P2pSlot::Failed(msg) => {
                return Err(format!("P2P 未启动（{msg}），本机处于单机模式"));
            }
            p2p_runtime::P2pSlot::Off => None,
        }
    };
    tx.ok_or_else(|| "P2P 还在启动，请稍后再试（不影响本机使用）".to_string())
}

/// 信任一位待确认同事（TOFU）：写 peers.json + 立刻拨号开始同步。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_trust_peer(state: State<'_, AppState>, node_id: String) -> Result<(), String> {
    let tx = p2p_cmd_tx(&state).await?;
    tx.send(HubCommand::TrustPeer { node_id })
        .await
        .map_err(|e| format!("同步后台不在线：{e}"))
}

/// 忽略一位待确认同事（下次见到还会再问）。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_dismiss_peer(state: State<'_, AppState>, node_id: String) -> Result<(), String> {
    let tx = p2p_cmd_tx(&state).await?;
    tx.send(HubCommand::DismissPeer { node_id })
        .await
        .map_err(|e| format!("同步后台不在线：{e}"))
}

/// 手动触发一轮网段扫描（状态栏「🔄 刷新同事」）。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_rescan(state: State<'_, AppState>) -> Result<(), String> {
    let tx = p2p_cmd_tx(&state).await?;
    tx.send(HubCommand::RescanPeers)
        .await
        .map_err(|e| format!("同步后台不在线：{e}"))
}

/// 立即跑一轮离线事件包导入（通道 B；未配置共享目录时是空转）。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_sync_now(state: State<'_, AppState>) -> Result<(), String> {
    let tx = p2p_cmd_tx(&state).await?;
    tx.send(HubCommand::FileSyncNow)
        .await
        .map_err(|e| format!("同步后台不在线：{e}"))
}

/// 手动添加同事：对 `addr`（形如 `192.168.1.105:4001`）握手，成功即信任并拨号。
/// 老师亲手填地址 = 明确表达信任，所以不进待确认名单。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_add_peer(state: State<'_, AppState>, addr: String) -> Result<(), String> {
    let tx = p2p_cmd_tx(&state).await?;
    tx.send(HubCommand::AddPeerManual { addr })
        .await
        .map_err(|e| format!("同步后台不在线：{e}"))
}

/// 设置共享交换目录（通道 B）。空串 = 关闭文件同步。
#[tauri::command(rename_all = "camelCase")]
async fn p2p_set_sync_folder(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let tx = p2p_cmd_tx(&state).await?;
    tx.send(HubCommand::SetSyncFolder { path })
        .await
        .map_err(|e| format!("同步后台不在线：{e}"))
}

// ───────────────────────────── 启动 ─────────────────────────────

/// 登录后拉起 P2P 全套（身份 → hub.db → 节点 → 信任闸门 → 发现层 → 两条后台循环）。
///
/// 真正的装配与状态机在 [p2p_runtime::ensure_started]（可单测）；这里只做转发。
///
/// C/S 模式（配了 HUB_API_URL）直接跳过：班级/成绩都在服务端 PG，
/// 本地 hw.db 没有班级行，`load_class_keys` 只会拿到空 topic——节点是空转的。
/// 启它只会让状态栏谎报「已连接同事」，还占一个发现端口。见迁移方案阶段 A。
fn start_p2p(state: &State<'_, AppState>, display_name: &str) {
    if is_cp_mode() {
        tracing::info!("C/S 模式：数据由服务端 PG 共享，P2P 停用（单机模式不受影响）");
        return;
    }
    p2p_runtime::ensure_started(
        &state.p2p,
        state.pool.clone(),
        state.data_dir.clone(),
        display_name.to_string(),
    );
}

/// 把刚改过的成绩广播给同事（P2P 未就绪时静默跳过——本机数据已落库，
/// 同步是可选项，绝不能因为它没启动就让老师存不进去）。
///
/// 只广播「成绩/缺交」两类：订正状态、等第是本机教学细节，同事不需要。
async fn broadcast_grades(state: &State<'_, AppState>, pairs: &[(i32, i32)]) {
    if pairs.is_empty() {
        return;
    }
    let tx = {
        let guard = match state.p2p.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match &*guard {
            p2p_runtime::P2pSlot::On { tx, .. } => Some(tx.clone()),
            _ => None,
        }
    };
    let Some(tx) = tx else { return };

    let mut items: Vec<HubSyncItem> = Vec::with_capacity(pairs.len());
    for (assignment_id, student_id) in pairs {
        // 读**落库后**的那一行：前端可能只改了「订正」而没碰分数，
        // 成绩没变就不该重发事件。
        let row = sqlx::query(
            "SELECT s.student_number, a.exam_type, sub.score, sub.status
             FROM submissions sub
             JOIN students s ON s.id = sub.student_id
             JOIN assignments a ON a.id = sub.assignment_id
             WHERE sub.assignment_id = ? AND sub.student_id = ?",
        )
        .bind(assignment_id)
        .bind(student_id)
        .fetch_optional(&state.pool)
        .await;
        let Ok(Some(row)) = row else { continue };
        use sqlx::Row;
        let status: String = row.get("status");
        let score_text: Option<String> = row.get("score");
        items.push(HubSyncItem {
            student_number: row.get("student_number"),
            assignment_id: assignment_id.to_string(),
            exam_type: parse_exam_type(row.get::<String, _>("exam_type").as_str()),
            // 未交/无分 → 缺交事件；A/B/C 等第文本这里传 None（不当成 0 分发出去）。
            score: if status == "未交" {
                None
            } else {
                score_text.as_deref().and_then(|s| s.trim().parse::<f32>().ok())
            },
        });
    }
    if items.is_empty() {
        return;
    }
    // 通道满了就丢掉这一批：广播失败不该阻塞界面（worker 下个心跳会再报健康状态）。
    if let Err(e) = tx.send(HubCommand::SyncBatch { items }).await {
        println!("⚠️ 成绩广播未送出（{e}）：本机数据已保存，同事稍后靠重传补齐");
    }
}

/// 落库字符串 → `ExamType`（认不出一律 `Regular`，与内核 `parse_work_type` 同款兜底）。
fn parse_exam_type(s: &str) -> ExamType {
    ExamType::from_str(s).unwrap_or(ExamType::Regular)
}

/// 从 `sqlite://<path>` 形式的 URL 取 hw.db 所在目录，拼出 `data/backups`。
fn backups_dir_of(db_url: &str) -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(db_url.trim_start_matches("sqlite://"));
    path.parent().map(|p| p.join("backups"))
}

/// 后台备份循环：启动先试一次，之后每小时检查「今天是否已有快照」，
/// 没有（跨天/当天首次启动）就补一份并滚动清理。任何失败只打印，绝不打扰主流程。
async fn backup_loop(pool: SqlitePool, dir: std::path::PathBuf) {
    if let Some(p) = homework_core::backup::snapshot_if_due(&pool, &dir).await {
        println!("✅ 已生成今日数据库快照：{}", p.display());
    }
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(3600));
    ticker.tick().await; // 第一次 tick 立即返回，跳过
    loop {
        ticker.tick().await;
        if let Some(p) = homework_core::backup::snapshot_if_due(&pool, &dir).await {
            println!("✅ 跨天自动备份完成：{}", p.display());
        }
    }
}

/// 服务器地址配置文件：与 hw.db 同目录的 `config.json`。
/// 老师从登录页填地址后写这里；启动时在 `Mode::from_env()` 之前注入环境变量。
fn hub_config_path(db_url: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(db_url.trim_start_matches("sqlite://"))
        .parent()
        .unwrap_or(std::path::Path::new("."));
    dir.join("config.json")
}

/// 启动时把配置文件里的 HUB_API_URL 注入环境变量（仅当环境变量未显式设置）。
/// 系统环境变量优先——部署脚本/CI 设的值不该被 UI 配置覆盖。
fn apply_hub_config(db_url: &str) {
    if std::env::var("HUB_API_URL").is_ok() {
        return;
    }
    let path = hub_config_path(db_url);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(cfg) = serde_json::from_str::<serde_json::Value>(&text) else {
        eprintln!("⚠️ 服务器配置 {} 不是合法 JSON，忽略", path.display());
        return;
    };
    if let Some(url) = cfg.get("hubApiUrl").and_then(|v| v.as_str()) {
        if !url.trim().is_empty() {
            std::env::set_var("HUB_API_URL", url.trim());
        }
    }
}

fn main() {
    // DB 路径：默认与 egui 桌面端共享 `./data/hw.db`，可用 `HW_DB_URL` 覆盖
    // （例如 `sqlite:///abs/path/to/hw.db`）以便只读网格直接看真实教师数据。
    let db_url =
        std::env::var("HW_DB_URL").unwrap_or_else(|_| "sqlite://./data/hw.db".to_string());

    // 必须在 Builder/setup 之前：AppState.mode 与 is_cp_mode() 都从环境变量读，
    // 晚注入会导致本次启动仍按单机模式运行（老师改了地址却要重启两次）。
    apply_hub_config(&db_url);

    tauri::Builder::default()
        // 原生「另存为」对话框：导出学期总评时让用户自己挑保存位置。
        .plugin(tauri_plugin_dialog::init())
        // 打开导出的文件 / 所在目录：让"已导出：xxx.pdf"可点击直达。
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            // 同步初始化连接池（本地 SQLite 连库 + 跑迁移很快），
            // 保证 State 在所有命令被调用前就绪，避免“还没连上库就进网格”。
            let pool = tauri::async_runtime::block_on(facade::init_db(&db_url)).unwrap_or_else(
                |e| {
                    eprintln!("❌ homework-core init_db 失败（{db_url}）：{e}");
                    std::process::exit(1);
                },
            );
            let data_dir = std::path::Path::new(db_url.trim_start_matches("sqlite://"))
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .to_path_buf();
            app.manage(AppState {
                pool: pool.clone(),
                current_user: Mutex::new(None),
                data_dir,
                p2p: Arc::new(Mutex::new(p2p_runtime::P2pSlot::Off)),
                hub_client: Arc::new(Mutex::new(None)),
                mode: Mode::from_env(),
            });            // 自动备份：启动补当天快照 + 每小时检查跨天（data/backups/，保留 14 份）
            if let Some(backups) = backups_dir_of(&db_url) {
                tauri::async_runtime::spawn(backup_loop(pool.clone(), backups));
            }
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
            import_students_file,
            delete_class,
            // 错题分析（P1 内核 + P2 复习调度）
            add_wrong_question,
            get_student_mastery,
            get_review_queue,
            record_redo,
            // 知识点管理
            list_knowledge_points,
            create_knowledge_point,
            delete_knowledge_point,
            // 班级热力图
            get_class_heatmap,
            // 工具：导出 / 备份（备份在 setup 后台循环，无命令）
            export_grades_xlsx,
            export_grades_ods,
            export_semester_pdf,
            analyze_grades_to_html,
            analyzer_list_exams,
            analyzer_list_students,
            analyzer_growth_curve,
            reveal_path,
            // 服务器地址配置（登录页）：读当前生效值 / 保存后重启生效
            get_hub_api_url,
            set_hub_api_url,
            // 启动时更新检测（Gitee release）：检测 + 下载安装包
            check_app_update,
            download_app_update,
            // 学期评语（教师寄语，按学生单独写）
            get_teacher_comment,
            save_teacher_comment,
            // 订正追踪 / 预警确认
            get_correction_summary,
            ack_warning,
            // P2P 同事同步（登录后自动启动；未就绪时单机模式照常）
            p2p_status,
            p2p_trust_peer,
            p2p_dismiss_peer,
            p2p_rescan,
            p2p_sync_now,
            p2p_add_peer,
            p2p_set_sync_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running drafftink tauri application");
}

#[cfg(test)]
mod mode_tests {
    use super::{cp_mode_from_url, Mode};

    #[test]
    fn mode_is_decided_by_hub_api_url_only() {
        // 阶段 D：唯一开关。配了 URL = C/S（认证与数据同源），未配 = 单机。
        assert_eq!(
            Mode::from_url(Some("http://127.0.0.1:8000")),
            Mode::Server
        );
        assert_eq!(Mode::from_url(None), Mode::Local);
        assert_eq!(Mode::from_url(Some("")), Mode::Local);
    }

    #[test]
    fn cp_mode_is_decided_by_hub_api_url_only() {
        // 阶段 A：P2P 启停与状态回报都以此为准——配了 URL 就是 C/S，P2P 必须停。
        assert!(cp_mode_from_url(Some("http://127.0.0.1:8000")));
        assert!(cp_mode_from_url(Some(" https://hub.example.com/ ")), "空白包裹也算配了");
        assert!(!cp_mode_from_url(Some("")), "空串 = 单机");
        assert!(!cp_mode_from_url(Some("   ")), "全空白 = 单机");
        assert!(!cp_mode_from_url(None), "未配 = 单机");
    }

    #[test]
    fn mode_and_cp_mode_never_disagree() {
        // 防回归：历史上 `Mode`（认证源）与 `cp_mode`（数据源）是两个独立判定，
        // 允许出现「认证在服务端、数据在本地」的分裂配置。
        // 阶段 D 统一后两者必须对同一 URL 给出同一答案。
        for url in [
            None,
            Some(""),
            Some("   "),
            Some("http://127.0.0.1:8000"),
            Some(" https://hub.example.com/ "),
            Some("http://x"),
        ] {
            assert_eq!(
                Mode::from_url(url),
                if cp_mode_from_url(url) {
                    Mode::Server
                } else {
                    Mode::Local
                },
                "URL = {url:?} 时 mode 与 cp_mode 判定必须一致"
            );
        }
    }
}
