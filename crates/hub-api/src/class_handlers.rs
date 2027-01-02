//! C/S 模式下的班级/学生/作业/提交读写入口（阶段 B）。
//!
//! 桌面端对应的 8 个命令在 CP 模式全部改走这里，不再读写本地 hw.db——
//! 消除「影子账号无班级归属」这个遗留。所有端点 JWT + teacher 归属校验，
//! 复用 `write_handlers::authorize`（§6：teacher_id 从 JWT 推导，绝不信任请求体）。
//!
//! DTO 与桌面端 ClassDto/StudentDto/AssignmentDto/SubmissionDto 字段一一对应，
//! hub-sdk 的 Wire 结构直接使用同名字段（camelCase）。

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::Json;
use hub_core::auth::UserClaims;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::routes::AppState;
use crate::write_handlers::err;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClassWire {
    pub id: i32,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StudentWire {
    pub id: i32,
    pub class_id: i32,
    pub name: String,
    pub student_number: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentWire {
    pub id: i32,
    pub date: String,
    pub title: String,
    pub subject: String,
    pub exam_type: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionWire {
    pub assignment_id: i32,
    pub student_id: i32,
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
    pub wrong_questions: Option<String>,
    pub grade_level: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateClassReq {
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAssignmentReq {
    pub date: String,
    pub content: String,
    pub exam_type: String,
    pub subject: Option<String>,
}

/// JWT sub → PG teacher_id + 班级归属校验；复用 write_handlers 的同款语义。
async fn authorize_class(
    state: &AppState,
    sub: &str,
    class_id: i32,
) -> Result<(PgPool, i32), (StatusCode, Json<Value>)> {
    crate::write_handlers::authorize(state, sub, class_id).await
}

/// 写路径：叠加学期边界，上届班级自动只读。
async fn authorize_class_write(
    state: &AppState,
    sub: &str,
    class_id: i32,
) -> Result<(PgPool, i32), (StatusCode, Json<Value>)> {
    crate::write_handlers::authorize_write(state, sub, class_id).await
}

/// 当前教师名下的班级。无归属校验（列表本身就是按 teacher 过滤）。
pub async fn list_classes(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    sem: Option<Extension<crate::semester::SemesterContext>>,
) -> Result<Json<Vec<ClassWire>>, (StatusCode, Json<Value>)> {
    let Some(crate::routes::BusinessDb::Pg(pool)) = state.business.as_ref() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "UNAVAILABLE",
            "服务端权威库未配置（需 PG）",
        ));
    };
    let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(&user.sub)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问"))?;
    let rows = sqlx::query("SELECT id, name, semester FROM classes WHERE teacher_id = $1 ORDER BY id")
        .bind(teacher_id)
        .fetch_all(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(
        rows.iter()
            .filter(|r| {
                let semester: Option<String> = r.get("semester");
                sem.as_ref()
                    .map(|s| s.visible_in_list(semester.as_deref()))
                    .unwrap_or(true)
            })
            .map(|r| ClassWire {
                id: r.get("id"),
                name: r.get("name"),
            })
            .collect(),
    ))
}

pub async fn list_students(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
) -> Result<Json<Vec<StudentWire>>, (StatusCode, Json<Value>)> {
    let (pool, _) = authorize_class(&state, &user.sub, class_id).await?;
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_CLASS,
        &format!("class:{class_id}"),
        Some("scope=student_roster"),
    )
    .await?;
    let rows = sqlx::query(
        "SELECT id, class_id, student_number, name FROM students WHERE class_id = $1 ORDER BY student_number",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(
        rows.iter()
            .map(|r| StudentWire {
                id: r.get("id"),
                class_id: r.get("class_id"),
                student_number: r.get("student_number"),
                name: r.get("name"),
            })
            .collect(),
    ))
}

pub async fn list_assignments(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
) -> Result<Json<Vec<AssignmentWire>>, (StatusCode, Json<Value>)> {
    let (pool, _) = authorize_class(&state, &user.sub, class_id).await?;
    let rows = sqlx::query(
        "SELECT id, date::text AS date, title, subject, exam_type
         FROM assignments WHERE class_id = $1 ORDER BY date, id",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(
        rows.iter()
            .map(|r| AssignmentWire {
                id: r.get("id"),
                date: r.get("date"),
                title: r.get("title"),
                subject: r.get("subject"),
                exam_type: r.get("exam_type"),
            })
            .collect(),
    ))
}

pub async fn get_submissions(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
) -> Result<Json<Vec<SubmissionWire>>, (StatusCode, Json<Value>)> {
    let (pool, _) = authorize_class(&state, &user.sub, class_id).await?;
    let rows = sqlx::query(
        "SELECT sub.assignment_id, sub.student_id, sub.status, sub.score,
                sub.correction_status, sub.wrong_questions, sub.grade_level
         FROM submissions sub
         JOIN assignments a ON a.id = sub.assignment_id
         WHERE a.class_id = $1
         ORDER BY sub.assignment_id, sub.student_id",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(
        rows.iter()
            .map(|r| SubmissionWire {
                assignment_id: r.get("assignment_id"),
                student_id: r.get("student_id"),
                status: r.get("status"),
                score: r.get("score"),
                correction_status: r.get("correction_status"),
                wrong_questions: r.get("wrong_questions"),
                grade_level: r.get("grade_level"),
            })
            .collect(),
    ))
}

pub async fn create_class(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(req): Json<CreateClassReq>,
) -> Result<Json<ClassWire>, (StatusCode, Json<Value>)> {
    let Some(crate::routes::BusinessDb::Pg(pool)) = state.business.as_ref() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "UNAVAILABLE",
            "服务端权威库未配置（需 PG）",
        ));
    };
    if req.name.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "班级名不能为空"));
    }
    let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(&user.sub)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问"))?;
    let row = sqlx::query(
        "INSERT INTO classes (teacher_id, name) VALUES ($1,$2) RETURNING id, name",
    )
    .bind(teacher_id)
    .bind(req.name.trim())
    .fetch_one(pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(ClassWire {
        id: row.get("id"),
        name: row.get("name"),
    }))
}

pub async fn create_assignment(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
    Json(req): Json<CreateAssignmentReq>,
) -> Result<Json<AssignmentWire>, (StatusCode, Json<Value>)> {
    let (pool, _) = authorize_class_write(&state, &user.sub, class_id).await?;
    if req.date.trim().is_empty() || req.content.trim().is_empty() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "INVALID_INPUT",
            "日期与内容不能为空",
        ));
    }
    // 与桌面同口径：未知 exam_type 回退 regular（ExamType::from_str 的约定）。
    let exam = match req.exam_type.trim() {
        "regular" | "homework" | "quiz" | "mock" | "midterm" | "final" | "competition" => {
            req.exam_type.trim().to_string()
        }
        _ => "regular".to_string(),
    };
    let date: chrono::NaiveDate = chrono::NaiveDate::parse_from_str(req.date.trim(), "%Y-%m-%d")
        .map_err(|_| err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "日期格式应为 YYYY-MM-DD"))?;
    let row = sqlx::query(
        "INSERT INTO assignments (class_id, date, subject, title, exam_type)
         VALUES ($1,$2,$3,$4,$5) RETURNING id, date::text AS date, title, subject, exam_type",
    )
    .bind(class_id)
    .bind(date)
    .bind(req.subject.unwrap_or_default())
    .bind(req.content.trim())
    .bind(&exam)
    .fetch_one(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(AssignmentWire {
        id: row.get("id"),
        date: row.get("date"),
        title: row.get("title"),
        subject: row.get("subject"),
        exam_type: row.get("exam_type"),
    }))
}

pub async fn delete_class(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    let (pool, _) = authorize_class_write(&state, &user.sub, class_id).await?;
    sqlx::query("DELETE FROM classes WHERE id = $1")
        .bind(class_id)
        .execute(&pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionRowWire {
    pub assignment_id: i32,
    pub date: String,
    pub title: String,
    pub total: i64,
    pub pending: i64,
    pub done: i64,
    pub re_correct: i64,
}

/// 订正追踪：某班每次作业的订正进度（待订正/已订正/二次订正计数，按日期倒序）。
pub async fn correction_summary(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(class_id): Path<i32>,
) -> Result<Json<Vec<CorrectionRowWire>>, (StatusCode, Json<Value>)> {
    let (pool, _) = crate::write_handlers::authorize(&state, &user.sub, class_id).await?;
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_CLASS,
        &format!("class:{class_id}"),
        Some("scope=correction_summary"),
    )
    .await?;
    let rows = sqlx::query(
        "SELECT a.id AS assignment_id, a.date::text AS date, a.title,
                COUNT(*) AS total,
                COUNT(*) FILTER (WHERE sub.correction_status = '待订正') AS pending,
                COUNT(*) FILTER (WHERE sub.correction_status = '已订正') AS done,
                COUNT(*) FILTER (WHERE sub.correction_status = '二次订正') AS re_correct
           FROM submissions sub
           JOIN assignments a ON a.id = sub.assignment_id
          WHERE a.class_id = $1
          GROUP BY a.id, a.date, a.title
          ORDER BY a.date DESC, a.id DESC",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(rows
        .iter()
        .map(|r| CorrectionRowWire {
            assignment_id: r.get("assignment_id"),
            date: r.get("date"),
            title: r.get("title"),
            total: r.get("total"),
            pending: r.get("pending"),
            done: r.get("done"),
            re_correct: r.get("re_correct"),
        })
        .collect()))
}

/// 确认一条服务端预警（与 class_warnings 同源的 PG local_warnings）。
/// 桌面 ack_warning 只传 warning_id，服务端按 warning_id 定位学生→班级→归属校验，
/// 不要求调用方传 class_id（避免客户端伪造班级归属）。
pub async fn acknowledge_class_warning(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let warning_id = req
        .get("warningId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "缺 warningId"))?;
    let Some(crate::routes::BusinessDb::Pg(pool)) = state.business.as_ref() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "UNAVAILABLE",
            "服务端权威库未配置（需 PG）",
        ));
    };
    let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(&user.sub)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问"))?;
    // warning_id → students → classes.teacher_id，服务端自己算归属。
    let owner: Option<i32> = sqlx::query_scalar(
        "SELECT c.teacher_id FROM local_warnings w
         JOIN students s ON s.id = w.student_id
         JOIN classes c ON c.id = s.class_id
         WHERE w.warning_id = $1",
    )
    .bind(warning_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    match owner {
        Some(t) if t == teacher_id => {}
        Some(_) => return Err(err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问该预警")),
        None => return Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "预警不存在")),
    }
    sqlx::query(
        "UPDATE local_warnings SET status='Acknowledged' WHERE warning_id=$1 AND status='Open'",
    )
    .bind(warning_id)
    .execute(pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(json!({ "ok": true })))
}
