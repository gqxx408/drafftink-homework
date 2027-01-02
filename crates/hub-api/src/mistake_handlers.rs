//! 阶段 C2：错题库 / 掌握度 / 复习队列 / 班级热力图的服务端端点。
//!
//! SQL（$n 方言）在本文件；**算法零复制**——BKT/SM-2 直接调 `homework_core::mistake`
//! 纯函数，掌握度聚合与热力图组装调 `mistake::aggregate`（与 SQLite worker 共用
//! 单一判定源，C2-1 抽取）。
//!
//! 录错题的事务语义与 SQLite worker 逐条对齐：错题行 + BKT 掌握度 + 复习入队
//! 绑同一事务，任一失败全部回滚。`record_redo` 的毕业出队/回写/掌握度更新同口径。

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::Json;
use homework_core::mistake::{self, aggregate, QuestionType};
use hub_core::auth::UserClaims;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};

use crate::routes::{AppState, BusinessDb};
use crate::write_handlers::err;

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

async fn authorize_class(
    state: &AppState,
    sub: &str,
    class_id: i32,
) -> Result<PgPool, (StatusCode, Json<Value>)> {
    let (pool, _) = crate::write_handlers::authorize(state, sub, class_id).await?;
    Ok(pool)
}

fn today_str() -> String {
    chrono::Local::now().date_naive().format("%Y-%m-%d").to_string()
}

/// 复习队列查询行的拍平形式（review_id, student_id, 学生名, kp_id, kp 名, 指纹, 到期, 间隔, streak）。
type ReviewQueueRow = (
    i32,
    i32,
    String,
    i32,
    String,
    String,
    String,
    i32,
    i32,
);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddWrongQuestionReq {
    pub student_id: i32,
    pub assignment_id: i32,
    pub kp_id: i32,
    pub error_cause: String,
    pub score_lost: Option<f64>,
    pub question_hash: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WrongQuestionWire {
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

/// 录入一条错题（事务：错题行 + BKT 掌握度下调 + 复习队列入队）。
/// 归属校验：学生与作业必须同属一个班，且该班属于当前教师。
pub async fn add_wrong_question(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(req): Json<AddWrongQuestionReq>,
) -> Result<Json<WrongQuestionWire>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    let teacher_id = teacher_of(&pool, &user.sub).await?;
    let cause = homework_core::mistake::ErrorCause::parse(&req.error_cause).ok_or_else(|| {
        err(StatusCode::BAD_REQUEST, "INVALID_INPUT", "错因只接受 concept/compute/read/careless")
    })?;
    let score_lost = req.score_lost.unwrap_or(0.0).max(0.0);
    let hash = req.question_hash.unwrap_or_default();
    let at = today_str();

    // 学生与作业必须同班，且班是老师的——防止把错题记到别的班学生头上。
    let owner: Option<i32> = sqlx::query_scalar(
        "SELECT c.teacher_id FROM students s
         JOIN assignments a ON a.class_id = s.class_id
         JOIN classes c ON c.id = s.class_id
         WHERE s.id = $1 AND a.id = $2",
    )
    .bind(req.student_id)
    .bind(req.assignment_id)
    .fetch_optional(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    match owner {
        Some(t) if t == teacher_id => {}
        _ => return Err(err(StatusCode::FORBIDDEN, "FORBIDDEN", "学生与作业不属于你的班级")),
    }
    let class_id: Option<i32> =
        sqlx::query_scalar("SELECT class_id FROM students WHERE id = $1")
            .bind(req.student_id)
            .fetch_optional(&pool)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    if let Some(class_id) = class_id {
        crate::write_handlers::ensure_semester_writable(&state, &user.sub, &pool, class_id).await?;
    }

    let mut tx = pool
        .begin()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let row = sqlx::query(
        "INSERT INTO wrong_questions
             (student_id, assignment_id, kp_id, question_hash, error_cause, score_lost, is_redo_passed, created_at)
         VALUES ($1,$2,$3,$4,$5,$6,NULL,$7) RETURNING id",
    )
    .bind(req.student_id)
    .bind(req.assignment_id)
    .bind(req.kp_id)
    .bind(&hash)
    .bind(cause.as_str())
    .bind(score_lost)
    .bind(&at)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let id: i32 = row.get("id");

    apply_mastery(&mut tx, req.student_id, req.kp_id, false, Some(cause), &at).await?;
    let due = mistake::scheduler::next_due_at(&at, 1);
    sqlx::query(
        "INSERT INTO review_schedule (student_id, question_hash, kp_id, ease, interval_days, due_at, streak)
         VALUES ($1,$2,$3,2.5,1,$4,0)",
    )
    .bind(req.student_id)
    .bind(&hash)
    .bind(req.kp_id)
    .bind(&due)
    .execute(&mut *tx)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    tx.commit()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;

    Ok(Json(WrongQuestionWire {
        id,
        student_id: req.student_id,
        assignment_id: req.assignment_id,
        kp_id: req.kp_id,
        question_hash: hash,
        error_cause: cause.as_str().to_string(),
        score_lost,
        is_redo_passed: None,
        created_at: at,
    }))
}

/// BKT 掌握度读改写（与 worker::apply_mastery_conn 同语义，PG 方言）。
/// 返回更新后的 p_mastery。
async fn apply_mastery(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    student_id: i32,
    kp_id: i32,
    is_correct: bool,
    error_cause: Option<homework_core::mistake::ErrorCause>,
    at: &str,
) -> Result<f64, (StatusCode, Json<Value>)> {
    let storage = || err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误");
    let params = homework_core::mistake::mastery::params_for(error_cause, QuestionType::Objective);
    let cur: Option<(f64, i32)> =
        sqlx::query_as("SELECT p_mastery, attempts FROM kp_mastery WHERE student_id=$1 AND kp_id=$2")
            .bind(student_id)
            .bind(kp_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|_| storage())?;
    let (p_old, attempts) = match cur {
        Some((p, a)) => (p.clamp(0.0, 1.0), a.max(0)),
        None => (params.p_init, 0),
    };
    let p_new = homework_core::mistake::mastery::update(p_old, is_correct, &params);

    // 首次写入落「上次错误/正确」时间；之后 COALESCE 保留原值（与 SQLite 同口径）。
    if p_old == params.p_init && attempts == 0 {
        sqlx::query(
            "INSERT INTO kp_mastery (student_id, kp_id, p_mastery, attempts, last_error_at, last_correct_at)
             VALUES ($1,$2,$3,1,$4,$5)",
        )
        .bind(student_id)
        .bind(kp_id)
        .bind(p_new)
        .bind(if is_correct { None::<&str> } else { Some(at) })
        .bind(if is_correct { Some(at) } else { None::<&str> })
        .execute(&mut **tx)
        .await
        .map_err(|_| storage())?;
    } else {
        sqlx::query(
            "UPDATE kp_mastery
                SET p_mastery = $1,
                    attempts = attempts + 1,
                    last_error_at = CASE WHEN $2 THEN last_error_at ELSE $3 END,
                    last_correct_at = CASE WHEN $2 THEN $4 ELSE last_correct_at END
              WHERE student_id = $5 AND kp_id = $6",
        )
        .bind(p_new)
        .bind(is_correct)
        .bind(if is_correct { "" } else { at })
        .bind(if is_correct { at } else { "" })
        .bind(student_id)
        .bind(kp_id)
        .execute(&mut **tx)
        .await
        .map_err(|_| storage())?;
    }
    Ok(p_new)
}

/// 某生某科目掌握度（查询 + mistake::aggregate 纯函数组装）。
pub async fn get_student_mastery(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(student_id): Path<i32>,
    axum::extract::Query(q): axum::extract::Query<SubjectQuery>,
) -> Result<Json<Vec<homework_core::mistake::KpMasteryView>>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    // 学生所在班必须属于该教师（掌握度按学生粒度读）。
    let owner: Option<i32> = sqlx::query_scalar(
        "SELECT c.teacher_id FROM students s JOIN classes c ON c.id = s.class_id WHERE s.id = $1",
    )
    .bind(student_id)
    .fetch_optional(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let t = teacher_of(&pool, &user.sub).await?;
    match owner {
        Some(x) if x == t => {}
        _ => return Err(err(StatusCode::FORBIDDEN, "FORBIDDEN", "学生不属于你的班级")),
    }
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_STUDENT,
        &format!("student:{student_id}"),
        Some("scope=mastery"),
    )
    .await?;
    let subject = q.subject;
    let kps: Vec<aggregate::KpNode> = sqlx::query_as::<_, (i32, String, Option<i32>)>(
        "SELECT id, name, parent_id FROM knowledge_points WHERE subject = $1 ORDER BY id",
    )
    .bind(&subject)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
    .into_iter()
    .map(|(id, name, parent_id)| aggregate::KpNode { id, name, parent_id })
    .collect();
    let rows: Vec<aggregate::MasteryRow> = sqlx::query_as::<_, (i32, i32, f64, i32)>(
        "SELECT m.student_id, m.kp_id, m.p_mastery, m.attempts
           FROM kp_mastery m JOIN knowledge_points k ON k.id = m.kp_id
          WHERE m.student_id = $1 AND k.subject = $2",
    )
    .bind(student_id)
    .bind(&subject)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
    .into_iter()
    .map(|(student_id, kp_id, p_mastery, attempts)| aggregate::MasteryRow {
        student_id,
        kp_id,
        p_mastery,
        attempts,
    })
    .collect();
    let concept_counts: std::collections::HashMap<i32, usize> = sqlx::query_as::<_, (i32, i64)>(
        "SELECT w.kp_id, COUNT(*) FROM wrong_questions w
           JOIN knowledge_points k ON k.id = w.kp_id
          WHERE w.student_id = $1 AND k.subject = $2 AND w.error_cause = 'concept'
          GROUP BY w.kp_id",
    )
    .bind(student_id)
    .bind(&subject)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
    .into_iter()
    .map(|(kp_id, c)| (kp_id, c as usize))
    .collect();
    Ok(Json(aggregate::aggregate_student_mastery(&kps, &rows, &concept_counts)))
}

/// 今日复习队列（归属闸在 authorize）。`day` 可预览其它天（与本地命令同语义），
/// 缺省 = 服务器本地今天。
#[derive(Debug, Deserialize)]
pub struct ReviewDayQuery {
    pub day: Option<String>,
}

pub async fn get_review_queue(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(class_id): Path<i32>,
    axum::extract::Query(q): axum::extract::Query<ReviewDayQuery>,
) -> Result<Json<Vec<homework_core::mistake::ReviewItem>>, (StatusCode, Json<Value>)> {
    let pool = authorize_class(&state, &user.sub, class_id).await?;
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_CLASS,
        &format!("class:{class_id}"),
        Some("scope=review_queue"),
    )
    .await?;
    let day = match q.day.as_deref() {
        Some(d) if !d.trim().is_empty() => d.trim().to_string(),
        _ => today_str(),
    };
    let rows: Vec<ReviewQueueRow> = sqlx::query_as(
        "SELECT r.id, r.student_id, s.name, r.kp_id, k.name, r.question_hash,
                r.due_at, r.interval_days, r.streak
           FROM review_schedule r
           JOIN students s ON s.id = r.student_id
           JOIN knowledge_points k ON k.id = r.kp_id
          WHERE s.class_id = $1 AND r.due_at <= $2
          ORDER BY s.student_number, r.due_at",
    )
    .bind(class_id)
    .bind(&day)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;

    // 错因回溯：按 (学生, 知识点, 指纹) 取最新一条错题（与 SQLite 同口径）。
    let cause_rows: Vec<(i32, i32, String, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (w.student_id, w.kp_id, COALESCE(w.question_hash, ''))
                w.student_id, w.kp_id, COALESCE(w.question_hash, ''), w.error_cause
           FROM wrong_questions w JOIN students s ON s.id = w.student_id
          WHERE s.class_id = $1
          ORDER BY w.student_id, w.kp_id, COALESCE(w.question_hash, ''), w.id DESC",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let causes: std::collections::HashMap<(i32, i32, String), String> = cause_rows
        .into_iter()
        .map(|(a, b, c, d)| ((a, b, c), d))
        .collect();

    Ok(Json(rows
        .into_iter()
        .map(|(review_id, student_id, student_name, kp_id, kp_name, question_hash, due_at, interval_days, streak)| {
            let key = (student_id, kp_id, question_hash.clone());
            let error_cause = causes
                .get(&key)
                .cloned()
                .or_else(|| causes.get(&(student_id, kp_id, String::new())).cloned())
                .unwrap_or_else(|| "careless".to_string());
            homework_core::mistake::ReviewItem {
                review_id,
                student_id,
                student_name,
                kp_id,
                kp_name,
                error_cause,
                question_hash,
                due_at,
                interval_days,
                streak,
            }
        })
        .collect()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordRedoReq {
    pub passed: bool,
}

/// 重做一条复习题（SM-2 + BKT，毕业出队）。语义与 worker::record_redo 对齐。
/// 端点：POST /api/reviews/:id/redo，body {passed}。归属经复习项→学生→班级链路校验。
pub async fn record_redo(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(review_id): Path<i32>,
    Json(req): Json<RecordRedoReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = pg_pool(&state)?;
    let teacher_id = teacher_of(&pool, &user.sub).await?;
    let row: Option<(i32, i32, String, f64, i32, i32, i32)> = sqlx::query_as(
        "SELECT r.student_id, r.kp_id, r.question_hash, r.ease, r.interval_days, r.streak,
                s.class_id
           FROM review_schedule r JOIN students s ON s.id = r.student_id
          WHERE r.id = $1",
    )
    .bind(review_id)
    .fetch_optional(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let Some((student_id, kp_id, hash, ease, interval_days, streak, class_id)) = row else {
        return Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "复习项不存在"));
    };
    let class_owner: Option<i32> =
        sqlx::query_scalar("SELECT teacher_id FROM classes WHERE id = $1")
            .bind(class_id)
            .fetch_optional(&pool)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    match class_owner {
        Some(t) if t == teacher_id => {}
        _ => return Err(err(StatusCode::FORBIDDEN, "FORBIDDEN", "学生不属于你的班级")),
    }

    let today = today_str();
    let sm2 = mistake::scheduler::Sm2State {
        ease: if ease.is_finite() { ease } else { 2.5 },
        interval_days: interval_days.max(1),
        streak,
    };
    let next = if req.passed {
        mistake::scheduler::after_pass(sm2)
    } else {
        mistake::scheduler::after_fail(sm2)
    };
    let due = mistake::scheduler::next_due_at(&today, next.interval_days);
    let graduated = mistake::scheduler::graduated(next);

    let mut tx = pool
        .begin()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    if graduated {
        sqlx::query("DELETE FROM review_schedule WHERE id = $1")
            .bind(review_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    } else {
        sqlx::query(
            "UPDATE review_schedule SET ease=$1, interval_days=$2, due_at=$3, streak=$4 WHERE id=$5",
        )
        .bind(next.ease)
        .bind(next.interval_days)
        .bind(&due)
        .bind(next.streak)
        .bind(review_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    }
    // 回写最新一条同指纹错题的重做结果（NULL 用 IS NOT DISTINCT 做空值安全比较）。
    sqlx::query(
        "UPDATE wrong_questions SET is_redo_passed = $1
          WHERE id = (SELECT id FROM wrong_questions
                       WHERE student_id = $2 AND kp_id = $3
                         AND question_hash IS NOT DISTINCT FROM $4
                       ORDER BY id DESC LIMIT 1)",
    )
    .bind(if req.passed { 1i32 } else { 0i32 })
    .bind(student_id)
    .bind(kp_id)
    .bind(if hash.is_empty() { None::<String> } else { Some(hash.clone()) })
    .execute(&mut *tx)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let p_new = apply_mastery(&mut tx, student_id, kp_id, req.passed, None, &today).await?;
    tx.commit()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;

    Ok(Json(serde_json::json!({
        "reviewId": review_id,
        "passed": req.passed,
        "pMastery": p_new,
        "level": mistake::mastery::level_of(p_new).label(),
        "intervalDays": next.interval_days,
        "ease": next.ease,
        "dueAt": due,
        "graduated": graduated,
    })))
}

/// 班级热力图（组装走 mistake::aggregate，与 SQLite 共用单一判定源）。
pub async fn get_class_heatmap(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(class_id): Path<i32>,
    axum::extract::Query(q): axum::extract::Query<SubjectQuery>,
) -> Result<Json<homework_core::mistake::ClassHeatmap>, (StatusCode, Json<Value>)> {
    let pool = authorize_class(&state, &user.sub, class_id).await?;
    crate::audit::record_read(
        &state,
        &user.sub,
        crate::audit::VIEW_CLASS,
        &format!("class:{class_id}"),
        Some("scope=heatmap"),
    )
    .await?;
    let subject = q.subject.clone();
    let kps: Vec<(i32, String)> = sqlx::query_as(
        "SELECT DISTINCT k.id, k.name
           FROM knowledge_points k
           JOIN kp_mastery m ON m.kp_id = k.id
           JOIN students s ON s.id = m.student_id
          WHERE k.subject = $1 AND s.class_id = $2
          ORDER BY k.id",
    )
    .bind(&subject)
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let stus: Vec<aggregate::StudentRow> = sqlx::query_as::<_, (i32, String, String)>(
        // 与 SQLite 同口径：纯数字学号按数值序，非数字排最后。
        "SELECT id, name, student_number FROM students WHERE class_id = $1
          ORDER BY (student_number !~ '^[0-9]+$'), LENGTH(student_number), student_number",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
    .into_iter()
    .map(|(id, name, student_number)| aggregate::StudentRow { id, name, student_number })
    .collect();
    let ms: Vec<aggregate::MasteryRow> = sqlx::query_as::<_, (i32, i32, f64, i32)>(
        "SELECT m.student_id, m.kp_id, m.p_mastery, m.attempts
           FROM kp_mastery m JOIN students s ON s.id = m.student_id
          WHERE s.class_id = $1",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
    .into_iter()
    .map(|(student_id, kp_id, p_mastery, attempts)| aggregate::MasteryRow {
        student_id,
        kp_id,
        p_mastery,
        attempts,
    })
    .collect();
    let cause_rows: Vec<aggregate::CauseRow> = sqlx::query_as(
        "SELECT w.student_id, w.kp_id, w.error_cause, COUNT(*)
           FROM wrong_questions w JOIN students s ON s.id = w.student_id
          WHERE s.class_id = $1
          GROUP BY w.student_id, w.kp_id, w.error_cause",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(aggregate::build_class_heatmap(&subject, &kps, &stus, &ms, &cause_rows)))
}

#[derive(Debug, Deserialize)]
pub struct SubjectQuery {
    pub subject: String,
}
