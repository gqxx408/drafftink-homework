//! 请求处理：调用 Store/EventBus，返回 JSON，并把 HubError 映射为 HTTP 状态码。

use std::str::FromStr;

use chrono::Utc;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::Json;

use hub_core::auth::{UserClaims, claims_for, create_token, jwt_secret};
use hub_core::error::HubError;
use hub_core::logging::audit_log;
use hub_core::models::{AlertStatus, DomainEvent, TeacherNote, UserId, Visibility};
use hub_core::rules::WarningRule;
use hub_core::{TraceId, new_id};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::routes::AppState;

/// 把 HubError 映射为 (HTTP 状态码, JSON 错误体)。
fn hub_err(e: HubError) -> (StatusCode, Json<Value>) {
    let (code, msg) = match e {
        HubError::NotFound(_) => (StatusCode::NOT_FOUND, "not found".to_string()),
        HubError::PermissionDenied => (StatusCode::FORBIDDEN, "permission denied".to_string()),
        HubError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_string()),
        HubError::InvalidInput(m) => (StatusCode::BAD_REQUEST, m),
        HubError::Auth(m) => (StatusCode::UNAUTHORIZED, m),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal server error".to_string()),
    };
    (code, Json(json!({ "error": msg })))
}

/// 2xx 类快捷错误（如 NOT_FOUND 但还没到 Store 层）。
fn err(status: StatusCode, msg: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg })))
}

/// 权限检查：查看者能否查看目标班级学生的画像。
/// Admin 全通；HeadTeacher / Teacher 需拥有该班级。
fn can_view_profile(user: &UserClaims, student_class: &str) -> bool {
    match user.role.as_str() {
        "Admin" => true,
        "HeadTeacher" | "Teacher" => user.class_ids.iter().any(|c| c == student_class),
        _ => false,
    }
}

/// 从领域事件中提取学生 id；无学生维度的事件返回 `None`。
fn event_student_id(event: &DomainEvent) -> Option<String> {
    match event {
        DomainEvent::AssignmentGraded { student_id, .. }
        | DomainEvent::AssignmentMissing { student_id, .. }
        | DomainEvent::VisualizerCaptured { student_id, .. } => Some(student_id.0.clone()),
        DomainEvent::WhiteboardSaved { .. } => None,
    }
}

/// 班级归属校验：查出学生所在班级，确认用户有权访问该学生。
/// 学生档案缺失时班级视为空串，Admin 仍放行，其余角色拒绝（无法证明归属）。
async fn require_student_scope(
    state: &AppState,
    user: &UserClaims,
    student_id: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    let class = state
        .store
        .get_profile(student_id)
        .await
        .map_err(hub_err)?
        .and_then(|p| p.class_id)
        .unwrap_or_default();
    if !can_view_profile(user, &class) {
        return Err(err(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(())
}

/// POST /api/auth/login —— 登录并返回 JWT。
#[derive(Debug, Deserialize)]
pub struct LoginReq {
    username: String,
    password: String,
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    Json(req): Json<LoginReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let ip = addr.ip().to_string();
    // 本请求一条溯源 id，跟随本次访问的所有审计日志。
    let tid = TraceId::new();
    // 限流键：IP + 用户名（同一 NAT 下的不同用户互不牵连；同用户暴力尝试被拦截）。
    let limit_key = format!("{ip}|{}", req.username);

    // 先做限流判断：窗口内失败已达上限 → 直接 429，不执行密码校验。
    if state.login_limiter.is_blocked(&limit_key) {
        audit_log(
            "login_rate_limited",
            "",
            "auth",
            &format!("username={}, ip={}", req.username, ip),
            Some(tid.as_str()),
        );
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "too many attempts"));
    }

    // 认证源：配了 PG 业务库则查 PG（sub=username），否则查中枢库（sub=user.id）。
    // 用户名不存在与口令错统一返回 401（不回显具体原因，§6）；存储异常返回 500。
    let identity = crate::auth_source::authenticate(&state, &req.username, &req.password)
        .await
        .map_err(|e| {
            tracing::error!("认证源异常：{e:#}");
            err(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
        })?;
    let Some(identity) = identity else {
        audit_log(
            "login_failed",
            "",
            "auth",
            &format!("username={}, ip={}, reason=bad_credentials", req.username, ip),
            Some(tid.as_str()),
        );
        state.login_limiter.record_failure(&limit_key);
        return Err(err(StatusCode::UNAUTHORIZED, "invalid credentials"));
    };

    audit_log(
        "login_success",
        &identity.sub,
        "auth",
        &format!("username={}, ip={}", req.username, ip),
        Some(tid.as_str()),
    );

    let claims = claims_for(
        &identity.sub,
        &identity.role,
        identity.subjects,
        identity.class_ids,
    );
    let secret = jwt_secret().map_err(hub_err)?;
    let token = create_token(&claims, &secret).map_err(hub_err)?;
    // userId：业务库主键（PG = users.id）。桌面端 CP 登录用它当 UserDto.id，
    // 替代历史上的本地影子账号 id（阶段 D 删除影子账号）。
    Ok(Json(json!({ "token": token, "userId": identity.user_id })))
}

/// POST /api/auth/register —— 开放注册（对齐桌面单机注册体验）。
///
/// 认证源与 login 一致：PG 模式写 PG.users（role 默认 Teacher），
/// 中枢库模式写 school-hub.db。注册成功直接返回 JWT（注册即登录），
/// `sub` 语义与 login 完全相同（PG=username，中枢库=user.id）。
///
/// 开放注册有被刷风险：复用 login_limiter 按 IP+用户名限流；
/// 用户名/口令校验失败与 login 同样不回显细节（§6）。
#[derive(Debug, Deserialize)]
pub struct RegisterReq {
    username: String,
    password: String,
    #[serde(default)]
    display_name: String,
}

pub async fn register(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    Json(req): Json<RegisterReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let ip = addr.ip().to_string();
    let tid = TraceId::new();
    let limit_key = format!("{}|{}", ip, req.username);

    if state.login_limiter.is_blocked(&limit_key) {
        audit_log(
            "register_rate_limited",
            "",
            "auth",
            &format!("username={}, ip={}", req.username, ip),
            Some(tid.as_str()),
        );
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "too many attempts"));
    }
    // 基础校验：空用户名/口令或口令过短直接拒（口令不回显）。
    if req.username.trim().is_empty() || req.password.len() < 6 {
        state.login_limiter.record_failure(&limit_key);
        return Err(err(
            StatusCode::BAD_REQUEST,
            "用户名不能为空且口令至少 6 位",
        ));
    }

    let (sub, user_id) = match crate::auth_source::register(
        &state,
        &req.username,
        &req.password,
        if req.display_name.trim().is_empty() {
            &req.username
        } else {
            &req.display_name
        },
    )
    .await
    {
        Ok((sub, user_id)) => (sub, user_id),
        Err(crate::auth_source::RegisterError::Exists) => {
            state.login_limiter.record_failure(&limit_key);
            return Err(err(StatusCode::CONFLICT, "用户名已存在"));
        }
        Err(crate::auth_source::RegisterError::Storage) => {
            return Err(err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal server error",
            ));
        }
    };

    audit_log(
        "register_success",
        &sub,
        "auth",
        &format!("username={}, ip={}", req.username, ip),
        Some(tid.as_str()),
    );
    let claims = claims_for(&sub, "Teacher", vec![], vec![]);
    let secret = jwt_secret().map_err(hub_err)?;
    let token = create_token(&claims, &secret).map_err(hub_err)?;
    Ok(Json(json!({ "token": token, "userId": user_id })))
}

/// POST /api/students/{id}/notes —— 保存教师备注。
/// 安全约束：
/// - 班级归属校验（无权访问该学生返回 403）；
/// - `student_id`/`author`/`timestamp` 一律以服务端为准，忽略请求体中的同名字段；
/// - Teacher 角色的可见范围仅限 Private / SubjectGroup。
pub async fn add_note(
    State(state): State<AppState>,
    Path(id): Path<String>,
    user: Extension<UserClaims>,
    Json(mut note): Json<TeacherNote>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_student_scope(&state, &user, &id).await?;
    let tid = TraceId::new();

    note.student_id = id;
    note.author = UserId(user.sub.clone());
    note.timestamp = Utc::now().to_rfc3339();

    if user.role == "Teacher"
        && !matches!(note.visibility, Visibility::Private | Visibility::SubjectGroup)
    {
        return Err(err(
            StatusCode::FORBIDDEN,
            "teacher may only set private or subject_group visibility",
        ));
    }

    if note.id.is_empty() {
        note.id = new_id("note");
    }
    state.store.add_note(&note).await.map_err(hub_err)?;
    // 审计：笔记写入。
    audit_log(
        "note_write",
        &user.sub,
        "student",
        &format!(
            "student_id={}, note_id={}, subject={}",
            note.student_id, note.id, note.subject
        ),
        Some(tid.as_str()),
    );
    Ok(Json(json!({ "status": "ok" })))
}

/// GET /api/students/{id}/profile —— 返回学生档案（需有班级权限）。
pub async fn get_profile(
    State(state): State<AppState>,
    Path(id): Path<String>,
    user: Extension<UserClaims>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let profile = state
        .store
        .get_profile(&id)
        .await
        .map_err(hub_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "student not found"))?;

    let class = profile.class_id.as_deref().unwrap_or("");
    if !can_view_profile(&user, class) {
        return Err(err(StatusCode::FORBIDDEN, "forbidden"));
    }
    // 审计：学生档案访问（只追加落库 + 文件日志双留痕）。
    let tid = TraceId::new();
    audit_log("profile_access", &user.sub, "student", &format!("student_id={}", id), Some(tid.as_str()));
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_STUDENT,
        &format!("student:{id}"),
        Some("scope=profile"),
    )
    .await?;
    Ok(Json(json!(profile)))
}

/// GET /api/warnings[?status=open] —— 返回警告列表（HeadTeacher/Admin）。
#[derive(Debug, Deserialize)]
pub struct WarningsQuery {
    status: Option<String>,
}

pub async fn list_warnings(
    State(state): State<AppState>,
    Query(query): Query<WarningsQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let filter = query
        .status
        .as_deref()
        .and_then(|s| AlertStatus::from_str(s).ok())
        .map(|s| s.to_string());
    let warnings = state
        .store
        .get_warnings(filter.as_deref())
        .await
        .map_err(hub_err)?;
    Ok(Json(json!(warnings)))
}

/// POST /api/warnings/{id}/ack —— 确认警告（操作人取自 JWT）。
pub async fn acknowledge_warning(
    State(state): State<AppState>,
    Path(id): Path<String>,
    user: Extension<UserClaims>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state
        .store
        .acknowledge_warning(&id, &UserId(user.sub.clone()))
        .await
        .map_err(hub_err)?;
    // 审计：预警确认。
    let tid = TraceId::new();
    audit_log("warning_ack", &user.sub, "warning", &format!("warning_id={}", id), Some(tid.as_str()));
    Ok(Json(json!({ "status": "acknowledged" })))
}

/// POST /api/events —— 接收领域事件并通过事件总线发布。
/// 安全约束：
/// - 带学生维度的事件：先校验发布者对目标学生所在班级的访问权；无权返回 403；
/// - WhiteboardSaved：教师自身白板内容，不涉学生数据，任意已登录用户可发布；
/// - 其余无学生维度的事件（未来新增）：仅 Admin 可发布（无法做归属校验）。
pub async fn publish_event(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(event): Json<DomainEvent>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match event_student_id(&event) {
        Some(sid) => require_student_scope(&state, &user, &sid).await?,
        None if matches!(&event, DomainEvent::WhiteboardSaved { .. }) => {}
        None if user.role == "Admin" => {}
        None => return Err(err(StatusCode::FORBIDDEN, "forbidden")),
    }

    // 审计：事件发布（在 event 被 move 进总线前提取事件类型）。
    let tid = TraceId::new();
    let event_id = new_id("ev");
    let kind = match &event {
        DomainEvent::AssignmentGraded { .. } => "assignment_graded",
        DomainEvent::AssignmentMissing { .. } => "assignment_missing",
        DomainEvent::WhiteboardSaved { .. } => "whiteboard_saved",
        DomainEvent::VisualizerCaptured { .. } => "visualizer_captured",
    };
    audit_log(
        "event_publish",
        &user.sub,
        "event",
        &format!("event_type={kind}, event_id={event_id}"),
        Some(tid.as_str()),
    );

    state
        .bus
        .publish_with_trace(event, tid.as_str(), &event_id)
        .map_err(|_| hub_err(HubError::Msg("event bus full or closed".to_string())))?;
    Ok(Json(json!({ "status": "ok" })))
}

/// GET /api/rules —— 列出全部预警规则（Admin）。
pub async fn list_rules(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let rules = state.store.get_rules().await.map_err(hub_err)?;
    Ok(Json(json!(rules)))
}

/// POST /api/rules —— 新增规则（Admin）。
pub async fn create_rule(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(mut rule): Json<WarningRule>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if rule.id.is_empty() {
        rule.id = new_id("rule");
    }
    state.store.add_rule(&rule).await.map_err(hub_err)?;
    // 审计：规则新增。
    let tid = TraceId::new();
    audit_log("rule_create", &user.sub, "rule", &format!("rule_id={}", rule.id), Some(tid.as_str()));
    Ok(Json(json!({ "status": "ok", "id": rule.id })))
}

/// PUT /api/rules/{id} —— 更新规则（Admin）。
pub async fn update_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
    user: Extension<UserClaims>,
    Json(mut rule): Json<WarningRule>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    rule.id = id;
    state.store.update_rule(&rule).await.map_err(hub_err)?;
    // 审计：规则更新。
    let tid = TraceId::new();
    audit_log("rule_update", &user.sub, "rule", &format!("rule_id={}", rule.id), Some(tid.as_str()));
    Ok(Json(json!({ "status": "ok" })))
}

/// DELETE /api/rules/{id} —— 删除规则（Admin）。
pub async fn delete_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
    user: Extension<UserClaims>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state.store.delete_rule(&id).await.map_err(hub_err)?;
    // 审计：规则删除。
    let tid = TraceId::new();
    audit_log("rule_delete", &user.sub, "rule", &format!("rule_id={}", id), Some(tid.as_str()));
    Ok(Json(json!({ "status": "ok" })))
}

// ───────────────────────── C/S 权威读路径：成绩单快照 ─────────────────────────

/// 把端口的稳定错误码映射为 HTTP 状态。
///
/// 契约（与 `HttpGradeStore` 客户端严格对称）：
/// - FORBIDDEN → 403、NOT_FOUND → 404、INVALID_INPUT → 400
/// - TRANSPORT / UNAVAILABLE（含业务库未配置）→ 503
/// - STORAGE / INTERNAL → 500
///
/// 响应体只有稳定的 `code` 与固定文案，**不回显**底层错误细节（§5/§6）。
fn core_error_response(e: &homework_ports::error::CoreError) -> (StatusCode, Json<Value>) {
    use homework_ports::error::CoreError;
    let status = match e {
        CoreError::Forbidden(_) => StatusCode::FORBIDDEN,
        CoreError::NotFound(_) => StatusCode::NOT_FOUND,
        CoreError::InvalidInput(_) => StatusCode::BAD_REQUEST,
        CoreError::Transport(_) | CoreError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        CoreError::Storage(_) | CoreError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::INTERNAL_SERVER_ERROR, // non_exhaustive：新变体默认 500
    };
    // 用固定文案，不用 e.message()——防止服务端内部细节泄漏（§6）。
    let message = match status {
        StatusCode::FORBIDDEN => "无权访问该成绩单",
        StatusCode::NOT_FOUND => "成绩单不存在",
        StatusCode::BAD_REQUEST => "成绩单请求被拒绝",
        StatusCode::SERVICE_UNAVAILABLE => "服务暂不可用",
        _ => "服务端错误",
    };
    (status, Json(json!({ "code": e.code(), "error": message })))
}

/// GET /api/classes/{class_id}/grade-snapshot —— 服务端权威业务库读成绩单快照（C/S 迁移）。
///
/// 身份链路（§6 硬红线：`teacher_id` 绝不来自前端）：
/// 1. `Extension<UserClaims>` 来自 auth 中间件（已验签 + 确认未吊销）；
/// 2. JWT `sub`（hub 账号 id，String）在**业务库** `users.username` 查本地 teacher_id；
/// 3. 查不到 → FORBIDDEN（不自动开号、不回显归属细节）；
/// 4. `SqliteGradeStore` 用它逐班校验归属并出快照。
///
/// 这样 hub 账号体系与业务库账号体系保持解耦，又共用一次身份注入。
pub async fn grade_snapshot(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
) -> Result<Json<homework_ports::grade::GradeSnapshot>, (StatusCode, Json<Value>)> {
    use homework_ports::error::CoreError;
    use homework_ports::grade::GradeStore;

    let business = state
        .business
        .as_ref()
        .ok_or_else(|| core_error_response(&CoreError::Unavailable("业务库未配置".into())))?;

    // JWT sub(String) → 业务库 teacher_id(i32)。查不到 = 无业务账号 → 403，
    // **不自动建号**：自动开号等于让任意登录用户凭空获得一个 teacher 身份。
    // 按 driver 分支查（占位符 PG=$1 / SQLite=?），与下方 GradeStore 注入保持同库。
    let snapshot = match business {
        crate::routes::BusinessDb::Pg(pool) => {
            let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
                .bind(&user.sub)
                .fetch_optional(pool)
                .await
                .map_err(|e| core_error_response(&CoreError::Storage(e.to_string())))?
                .ok_or_else(|| core_error_response(&CoreError::Forbidden("无业务账号".into())))?;
            let store = crate::pg_grade_store::PgGradeStore::new(pool.clone(), teacher_id);
            store
                .grade_snapshot(class_id)
                .await
                .map_err(|e| core_error_response(&e))?
        }
        crate::routes::BusinessDb::Sqlite(pool) => {
            let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = ?")
                .bind(&user.sub)
                .fetch_optional(pool)
                .await
                .map_err(|e| core_error_response(&CoreError::Storage(e.to_string())))?
                .ok_or_else(|| core_error_response(&CoreError::Forbidden("无业务账号".into())))?;
            let store = homework_core::grade_store::SqliteGradeStore::new(pool.clone(), teacher_id);
            store
                .grade_snapshot(class_id)
                .await
                .map_err(|e| core_error_response(&e))?
        }
    };

    // 审计：谁在什么时候读了哪个班的成绩单（只追加落库 + 文件日志双留痕）。
    let tid = TraceId::new();
    audit_log(
        "grade_snapshot_read",
        &user.sub,
        "class",
        &format!("class_id={class_id}"),
        Some(tid.as_str()),
    );
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_CLASS,
        &format!("class:{class_id}"),
        Some("scope=grade_snapshot"),
    )
    .await?;
    Ok(Json(snapshot))
}