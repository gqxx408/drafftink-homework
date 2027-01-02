//! 阶段 C1：知识点树 + 教师评语的服务端端点。
//!
//! 知识点是全局科目树（无班级维度），只做登录闸；评语按 (学生, 学期) 唯一，
//! 写前必须过班级归属闸。DTO 与桌面端 KnowledgePointView/TeacherCommentDto 对齐。
//!
//! 与 SQLite 版的 DFS 算法同源（homework_core::db::worker::list_knowledge_points）：
//! children[parent_id] → 按 id 升序递归，孤儿兜底 depth=0。这里在 PG 侧等价实现，
//! 判定逻辑零业务差异——后续若 C2 抽到 domain 层可再收敛为一份。

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::Json;
use hub_core::auth::UserClaims;
use homework_core::commands::facade::MAX_COMMENT_LEN;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};

use crate::routes::{AppState, BusinessDb};
use crate::write_handlers::err;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgePointWire {
    pub id: i32,
    pub subject: String,
    pub parent_id: Option<i32>,
    pub name: String,
    pub depth: i32,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeacherCommentWire {
    pub student_id: i32,
    pub semester: String,
    pub text: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateKpReq {
    pub subject: String,
    pub parent_id: Option<i32>,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveCommentReq {
    pub student_id: i32,
    pub text: String,
}

fn pg_pool(state: &AppState) -> Result<PgPool, (StatusCode, Json<Value>)> {
    match state.business.as_ref() {
        Some(BusinessDb::Pg(pool)) => Ok(pool.clone()),
        _ => Err(err(StatusCode::SERVICE_UNAVAILABLE, "UNAVAILABLE", "服务端权威库未配置（需 PG）")),
    }
}

async fn teacher_of(pool: &PgPool, sub: &str) -> Result<i32, (StatusCode, Json<Value>)> {
    sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(sub)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问"))
}

/// 某科目全部知识点（DFS 序 + 树深）。只登录闸（知识点全局共享）。
pub async fn list_knowledge_points(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(subject): Path<String>,
) -> Result<Json<Vec<KnowledgePointWire>>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    teacher_of(&pool, &user.sub).await?;
    let rows = sqlx::query(
        "SELECT id, subject, parent_id, name FROM knowledge_points WHERE subject = $1 ORDER BY id",
    )
    .bind(&subject)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let all: Vec<KnowledgePointWire> = rows
        .iter()
        .map(|r| KnowledgePointWire {
            id: r.get("id"),
            subject: r.get("subject"),
            parent_id: r.get("parent_id"),
            name: r.get("name"),
            depth: 0,
        })
        .collect();

    use std::collections::HashMap;
    let mut children: HashMap<Option<i32>, Vec<&KnowledgePointWire>> = HashMap::new();
    for k in &all {
        children.entry(k.parent_id).or_default().push(k);
    }
    for siblings in children.values_mut() {
        siblings.sort_by_key(|k| k.id);
    }
    fn walk(
        children: &HashMap<Option<i32>, Vec<&KnowledgePointWire>>,
        parent: Option<i32>,
        depth: i32,
        out: &mut Vec<KnowledgePointWire>,
    ) {
        if let Some(kids) = children.get(&parent) {
            for k in kids {
                out.push(KnowledgePointWire {
                    id: k.id,
                    subject: k.subject.clone(),
                    parent_id: k.parent_id,
                    name: k.name.clone(),
                    depth,
                });
                walk(children, Some(k.id), depth + 1, out);
            }
        }
    }
    let mut out: Vec<KnowledgePointWire> = Vec::with_capacity(all.len());
    walk(&children, None, 0, &mut out);
    let visited: std::collections::HashSet<i32> = out.iter().map(|v| v.id).collect();
    for k in &all {
        if !visited.contains(&k.id) {
            out.push(KnowledgePointWire {
                id: k.id,
                subject: k.subject.clone(),
                parent_id: k.parent_id,
                name: k.name.clone(),
                depth: 0,
            });
        }
    }
    Ok(Json(out))
}

/// 新建知识点：父必须存在且同科目；同名由 UNIQUE 兜底（映射为 409）。
pub async fn create_knowledge_point(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(req): Json<CreateKpReq>,
) -> Result<Json<i32>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    teacher_of(&pool, &user.sub).await?; // 登录闸（知识点无班级维度）
    let name = req.name.trim();
    if name.is_empty() || req.subject.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "科目与名称不能为空"));
    }
    if let Some(pid) = req.parent_id {
        let parent: Option<(String,)> =
            sqlx::query_as("SELECT subject FROM knowledge_points WHERE id = $1")
                .bind(pid)
                .fetch_optional(&pool)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
        let (psub,) = parent.ok_or_else(|| err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "父知识点不存在"))?;
        if psub != req.subject {
            return Err(err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "父知识点不属于同一科目"));
        }
    }
    // 显式查重：UNIQUE 约束在 parent_id IS NULL（根节点）时因 NULL 语义不生效，
    // 与 SQLite 版 worker 同口径——必须在 INSERT 前查。
    let dup: bool = match req.parent_id {
        Some(pid) => sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM knowledge_points WHERE subject=$1 AND parent_id=$2 AND name=$3)",
        )
        .bind(req.subject.trim())
        .bind(pid)
        .bind(name)
        .fetch_one(&pool)
        .await,
        None => sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM knowledge_points WHERE subject=$1 AND parent_id IS NULL AND name=$2)",
        )
        .bind(req.subject.trim())
        .bind(name)
        .fetch_one(&pool)
        .await,
    }
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    if dup {
        return Err(err(StatusCode::CONFLICT, "CONFLICT", "同章节下已有同名知识点"));
    }
    let row: Result<(i32,), sqlx::Error> = sqlx::query_as(
        "INSERT INTO knowledge_points (subject, parent_id, name)
         VALUES ($1,$2,$3)
         ON CONFLICT (subject, parent_id, name) DO NOTHING
         RETURNING id",
    )
    .bind(req.subject.trim())
    .bind(req.parent_id)
    .bind(name)
    .fetch_one(&pool)
    .await;
    match row {
        Ok((id,)) => Ok(Json(id)),
        Err(sqlx::Error::RowNotFound) => Err(err(StatusCode::CONFLICT, "CONFLICT", "同章节下已有同名知识点")),
        Err(_) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误")),
    }
}

/// 删除知识点：有子节点或有错题/掌握度/复习记录引用时拒绝（C2 已补齐，
/// 与 SQLite 版 worker 同口径——外键 CASCADE 会连带丢学生历史）。
pub async fn delete_knowledge_point(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(kp_id): Path<i32>,
) -> Result<Json<i32>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    teacher_of(&pool, &user.sub).await?;
    let children: i64 =
        sqlx::query_scalar("SELECT count(*) FROM knowledge_points WHERE parent_id = $1")
            .bind(kp_id)
            .fetch_one(&pool)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    if children > 0 {
        return Err(err(StatusCode::CONFLICT, "CONFLICT", "有子知识点，不能删除"));
    }
    let refs: (i64, i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT COUNT(*) FROM wrong_questions WHERE kp_id = $1),
             (SELECT COUNT(*) FROM kp_mastery WHERE kp_id = $1),
             (SELECT COUNT(*) FROM review_schedule WHERE kp_id = $1)",
    )
    .bind(kp_id)
    .fetch_one(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    if refs.0 > 0 || refs.1 > 0 || refs.2 > 0 {
        return Err(err(
            StatusCode::CONFLICT,
            "CONFLICT",
            "该知识点已有练习记录，删除会丢学生历史",
        ));
    }
    sqlx::query("DELETE FROM knowledge_points WHERE id = $1")
        .bind(kp_id)
        .execute(&pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(kp_id))
}

/// 学期名从班级推导（与 facade::resolve_semester 同语义）：班有 semester 就用它，
/// 否则用「{当前年} 学期」兜底。
async fn resolve_semester(pool: &PgPool, class_id: i32) -> Result<String, (StatusCode, Json<Value>)> {
    let s: Option<String> = sqlx::query_scalar("SELECT semester FROM classes WHERE id = $1")
        .bind(class_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(s.filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{} 学期", chrono::Utc::now().format("%Y"))))
}

/// 某班某学期已写好的评语（按学号升序）。
/// 导出 PDF 时一次取回全班——逐生查是 N+1，45 人班多 45 次往返。
pub async fn list_class_comments(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(class_id): Path<i32>,
) -> Result<Json<Vec<TeacherCommentWire>>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    crate::write_handlers::authorize(&state, &user.sub, class_id).await?;
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_CLASS,
        &format!("class:{class_id}"),
        Some("scope=teacher_comments"),
    )
    .await?;
    let semester = resolve_semester(&pool, class_id).await?;
    let rows = sqlx::query(
        "SELECT tc.student_id, tc.semester, tc.text,
                to_char(tc.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS updated_at
           FROM teacher_comments tc
           JOIN students s ON s.id = tc.student_id
          WHERE tc.class_id = $1 AND tc.semester = $2
          ORDER BY s.student_number",
    )
    .bind(class_id)
    .bind(&semester)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(rows
        .iter()
        .map(|r| TeacherCommentWire {
            student_id: r.get("student_id"),
            semester: r.get("semester"),
            text: r.get("text"),
            updated_at: r.get("updated_at"),
        })
        .collect()))
}

/// 读学生评语；没写过返回 null。
pub async fn get_teacher_comment(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path((class_id, student_id)): Path<(i32, i32)>,
) -> Result<Json<Option<TeacherCommentWire>>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    crate::write_handlers::authorize(&state, &user.sub, class_id).await?;
    let semester = resolve_semester(&pool, class_id).await?;
    let row = sqlx::query(
        "SELECT student_id, semester, text, to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS updated_at
         FROM teacher_comments WHERE student_id = $1 AND semester = $2",
    )
    .bind(student_id)
    .bind(&semester)
    .fetch_optional(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(row.map(|r| TeacherCommentWire {
        student_id: r.get("student_id"),
        semester: r.get("semester"),
        text: r.get("text"),
        updated_at: r.get("updated_at"),
    })))
}

/// 写（或清空）评语：text 空白 = 删行。学生必须属于该班。
pub async fn save_teacher_comment(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path((class_id, student_id)): Path<(i32, i32)>,
    Json(req): Json<SaveCommentReq>,
) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    crate::write_handlers::authorize_write(&state, &user.sub, class_id).await?;
    let belongs: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM students WHERE id=$1 AND class_id=$2)")
        .bind(student_id)
        .bind(class_id)
        .fetch_one(&pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    if !belongs {
        return Err(err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "学生不属于该班"));
    }
    let semester = resolve_semester(&pool, class_id).await?;
    if req.text.trim().is_empty() {
        sqlx::query("DELETE FROM teacher_comments WHERE student_id=$1 AND semester=$2")
            .bind(student_id)
            .bind(&semester)
            .execute(&pool)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
        return Ok(StatusCode::NO_CONTENT);
    }
    if req.text.chars().count() > MAX_COMMENT_LEN {
        return Err(err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "评语过长"));
    }
    sqlx::query(
        "INSERT INTO teacher_comments (student_id, class_id, semester, kind, text, author)
         VALUES ($1,$2,$3,'teacher',$4,$5)
         ON CONFLICT (student_id, semester) DO UPDATE SET
            text=EXCLUDED.text, author=EXCLUDED.author, updated_at=now()",
    )
    .bind(student_id)
    .bind(class_id)
    .bind(&semester)
    .bind(req.text.trim())
    .bind(&user.sub)
    .execute(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(StatusCode::OK)
}
