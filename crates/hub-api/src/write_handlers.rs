//! C/S 写路径：服务端权威业务库上的「保存成绩」与「导入名单」。
//!
//! 与本地 `homework_core::db::worker` 的写入语义逐条对齐：
//! - 保存成绩：按 (学生, 作业) 归并 delta、事务内读改写、未知字段忽略；
//! - 导入名单：按 (班级, 学号) 判存在 → UPDATE / INSERT，单行失败不中断整批。
//!
//! 差异只在 SQL 方言（$n 占位符、hub_synced BOOLEAN）与身份来源
//! （teacher_id 由 JWT sub 映射，绝不来自请求体，§6）。
//! 归属校验复用 `PgGradeStore` 的同款查询：班级不属于该老师 → 403。

use std::collections::HashMap;

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::Json;
use hub_core::auth::UserClaims;
use hub_core::logging::audit_log;
use hub_core::TraceId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::routes::{AppState, BusinessDb};

/// 提交行的当前字段（读改写用）：status / score / correction / wrong / grade_level。
type SubmissionFields = (String, Option<String>, String, Option<String>, Option<String>);

/// 成绩格子的一次修改（与桌面端 `SubmissionDeltaDto` 字段一致）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionDeltaWire {
    pub student_id: i32,
    pub assignment_id: i32,
    /// status / score / grade / correction / wrong
    pub field: String,
    /// `None` = 清空该字段
    pub value: Option<String>,
}

/// 导入名单报告（与桌面端 `XlsxImportReportDto` 字段一致）。
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportReportWire {
    pub added: usize,
    pub updated: usize,
    pub failed: usize,
    pub failed_rows: Vec<(String, String)>,
}

pub(crate) fn err(status: StatusCode, code: &str, msg: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "code": code, "error": msg })))
}

/// JWT sub → 业务库 teacher_id + 班级归属校验。返回 403/404/503 的稳定错误。
pub(crate) async fn authorize(
    state: &AppState,
    sub: &str,
    class_id: i32,
) -> Result<(PgPool, i32), (StatusCode, Json<Value>)> {
    let Some(BusinessDb::Pg(pool)) = state.business.as_ref() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "UNAVAILABLE",
            "服务端权威库未配置（需 PG）",
        ));
    };
    let teacher_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(sub)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问该班级"))?;
    let owner: Option<i32> = sqlx::query_scalar("SELECT teacher_id FROM classes WHERE id = $1")
        .bind(class_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    match owner {
        Some(t) if t == teacher_id => Ok((pool.clone(), teacher_id)),
        Some(_) => Err(err(StatusCode::FORBIDDEN, "FORBIDDEN", "无权访问该班级")),
        None => Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "班级不存在")),
    }
}

/// 写路径归属校验：在 `authorize` 之上叠加学期边界，上届班级自动只读（403 `SEMESTER_EXPIRED`），
/// 并留一条 `denied` 审计。读路径仍走 `authorize`，保证换届后可读不可改。
pub(crate) async fn authorize_write(
    state: &AppState,
    sub: &str,
    class_id: i32,
) -> Result<(PgPool, i32), (StatusCode, Json<Value>)> {
    let (pool, teacher_id) = authorize(state, sub, class_id).await?;
    ensure_semester_writable(state, sub, &pool, class_id).await?;
    Ok((pool, teacher_id))
}

/// 仅检查学期写边界（供非 `authorize` 归属口径的写端点复用）。
pub(crate) async fn ensure_semester_writable(
    state: &AppState,
    sub: &str,
    pool: &PgPool,
    class_id: i32,
) -> Result<(), (StatusCode, Json<Value>)> {
    let semester: Option<String> =
        sqlx::query_scalar("SELECT semester FROM classes WHERE id = $1")
            .bind(class_id)
            .fetch_optional(pool)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    let ctx = crate::semester::resolve(state, sub, hub_core::models::Role::Teacher)
        .await
        .map_err(|_| err(StatusCode::FORBIDDEN, "SEMESTER_EXPIRED", "角色任期已过期"))?;
    if !ctx.can_write(semester.as_deref()) {
        let detail = semester.as_deref().map(|s| format!("semester={s}"));
        crate::audit::record_denied(
            state,
            sub,
            "class.write",
            &format!("class:{class_id}"),
            detail.as_deref(),
        )
        .await?;
        return Err(err(
            StatusCode::FORBIDDEN,
            "SEMESTER_EXPIRED",
            "上届班级数据只读，不得修改",
        ));
    }
    Ok(())
}

/// 一条本地预警（与桌面端 `WarningDto` 字段对齐；不是中枢库的 `Warning`）。
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WarningWire {
    pub student_id: i32,
    pub warning_id: String,
    pub reason: String,
    pub severity: String,
    pub status: String,
    pub created_at: String,
}

/// GET /api/classes/{class_id}/warnings —— 读服务端权威预警（C/S 模式桌面预警页数据源）。
pub async fn class_warnings(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
) -> Result<Json<Vec<WarningWire>>, (StatusCode, Json<Value>)> {
    let (pool, _teacher_id) = authorize(&state, &user.sub, class_id).await?;
    let rows = sqlx::query(
        "SELECT w.student_id, w.warning_id, COALESCE(w.reason,'') AS reason,
                COALESCE(w.severity,'') AS severity, w.status,
                to_char(w.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM local_warnings w
         JOIN students s ON s.id = w.student_id
         WHERE s.class_id = $1
         ORDER BY w.student_id, w.warning_id",
    )
    .bind(class_id)
    .fetch_all(&pool)
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    Ok(Json(
        rows.iter()
            .map(|r| WarningWire {
                student_id: r.get("student_id"),
                warning_id: r.get("warning_id"),
                reason: r.get("reason"),
                severity: r.get("severity"),
                status: r.get("status"),
                created_at: r.get("created_at"),
            })
            .collect(),
    ))
}

/// POST /api/classes/{class_id}/submissions —— 批量保存成绩（dirty 矩阵落库）。
pub async fn save_submissions(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
    Json(deltas): Json<Vec<SubmissionDeltaWire>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (pool, _teacher_id) = authorize_write(&state, &user.sub, class_id).await?;
    if deltas.is_empty() {
        return Ok(Json(json!({ "status": "ok", "saved": 0 })));
    }

    // 按 (学生, 作业) 归并，与本地 save_submissions_bulk 同口径。
    let mut grouped: HashMap<(i32, i32), Vec<&SubmissionDeltaWire>> = HashMap::new();
    for d in &deltas {
        grouped.entry((d.student_id, d.assignment_id)).or_default().push(d);
    }

    let mut tx = pool
        .begin()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    for ((student_id, assignment_id), cell) in grouped {
        // 确认该学生/作业确属本班（防止跨班 id 注入写别人的成绩）。
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM students WHERE id=$1 AND class_id=$2)
             AND EXISTS(SELECT 1 FROM assignments WHERE id=$3 AND class_id=$2)",
        )
        .bind(student_id)
        .bind(class_id)
        .bind(assignment_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
        if !valid {
            continue; // 越界格子静默跳过，与本地 worker 的"未知字段忽略"同精神
        }

        // 等第（grade_level）与 score 相互独立：列由 pg_schema 幂等补齐，
        // 与 SQLite 的 submissions.grade_level 语义一致（优/良/及格/待及格）。
        let existing: Option<SubmissionFields> = sqlx::query_as(
                "SELECT status, score, correction_status, wrong_questions, grade_level
                 FROM submissions WHERE assignment_id=$1 AND student_id=$2",
            )
            .bind(assignment_id)
            .bind(student_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
        let (mut status, mut score, mut correction, mut wrong, mut grade) = existing
            .unwrap_or_else(|| ("未交".into(), None, "无需订正".into(), None, None));
        for d in cell {
            match d.field.as_str() {
                "status" => status = d.value.clone().unwrap_or_else(|| "未交".into()),
                "score" => score = d.value.clone(),
                "grade" => grade = d.value.clone(),
                "correction" => correction = d.value.clone().unwrap_or_else(|| "无需订正".into()),
                "wrong" => wrong = d.value.clone(),
                _ => {}
            }
        }
        sqlx::query(
            "INSERT INTO submissions (assignment_id, student_id, status, score,
                                      correction_status, wrong_questions, grade_level, hub_synced)
             VALUES ($1,$2,$3,$4,$5,$6,$7,FALSE)
             ON CONFLICT (assignment_id, student_id) DO UPDATE SET
               status=EXCLUDED.status, score=EXCLUDED.score,
               correction_status=EXCLUDED.correction_status,
               wrong_questions=EXCLUDED.wrong_questions,
               grade_level=EXCLUDED.grade_level, hub_synced=FALSE",
        )
        .bind(assignment_id)
        .bind(student_id)
        .bind(&status)
        .bind(&score)
        .bind(&correction)
        .bind(&wrong)
        .bind(&grade)
        .execute(&mut *tx)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    }
    tx.commit()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;

    // 预警重算：与本地 worker 同语义——成绩已提交，重算失败只记日志不回滚。
    // 预警是可重建的派生缓存，不能因为它出错就让老师的保存操作失败。
    match crate::warning_recompute::recompute_class_warnings(&pool, class_id, None).await {
        Ok(n) => tracing::info!("预警重算完成：class_id={class_id}, written={n}"),
        Err(e) => tracing::error!("预警重算失败（不影响成绩）：class_id={class_id}, {e:#}"),
    }

    let tid = TraceId::new();
    audit_log(
        "grade_saved",
        &user.sub,
        "class",
        &format!("class_id={class_id}, cells={}", grouped_len(&deltas)),
        Some(tid.as_str()),
    );
    Ok(Json(json!({ "status": "ok", "saved": grouped_len(&deltas) })))
}

fn grouped_len(deltas: &[SubmissionDeltaWire]) -> usize {
    let mut pairs: Vec<(i32, i32)> = deltas
        .iter()
        .map(|d| (d.assignment_id, d.student_id))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs.len()
}

/// POST /api/classes/{class_id}/students/import —— 导入 xlsx 名单（字节流）。
pub async fn import_students(
    State(state): State<AppState>,
    Path(class_id): Path<i32>,
    user: Extension<UserClaims>,
    body: axum::body::Bytes,
) -> Result<Json<ImportReportWire>, (StatusCode, Json<Value>)> {
    let (pool, _teacher_id) = authorize_write(&state, &user.sub, class_id).await?;
    if body.is_empty() {
        return Ok(Json(ImportReportWire {
            added: 0,
            updated: 0,
            failed: 0,
            failed_rows: vec![],
        }));
    }
    // 解析口径与桌面端共用同一份函数，避免双解析源漂移。
    let students = homework_core::db::worker::parse_students_from_xlsx_bytes(&body).map_err(|_| {
        err(
            StatusCode::BAD_REQUEST,
            "INVALID_INPUT",
            "名单文件格式错误（需 xlsx）",
        )
    })?;
    let mut report = ImportReportWire {
        added: 0,
        updated: 0,
        failed: 0,
        failed_rows: vec![],
    };
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
    for (number, name) in students {
        let existing: Option<i32> =
            sqlx::query_scalar("SELECT id FROM students WHERE class_id=$1 AND student_number=$2")
                .bind(class_id)
                .bind(&number)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;
        let res = match existing {
            Some(id) => {
                report.updated += 1;
                sqlx::query("UPDATE students SET name=$1 WHERE id=$2")
                    .bind(&name)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
            }
            None => {
                report.added += 1;
                sqlx::query("INSERT INTO students (class_id, student_number, name) VALUES ($1,$2,$3)")
                    .bind(class_id)
                    .bind(&number)
                    .bind(&name)
                    .execute(&mut *tx)
                    .await
            }
        };
        if res.is_err() {
            report.failed += 1;
            report.failed_rows.push((number, name));
        }
    }
    tx.commit()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE", "存储错误"))?;

    // 名单变更（新增学生 → 缺交预警计数变化）同样触发重算；失败不回滚导入。
    if report.added > 0 {
        match crate::warning_recompute::recompute_class_warnings(&pool, class_id, None).await {
            Ok(n) => tracing::info!("导入后预警重算完成：class_id={class_id}, written={n}"),
            Err(e) => tracing::error!("导入后预警重算失败（不影响导入）：{e:#}"),
        }
    }

    let tid = TraceId::new();
    audit_log(
        "students_imported",
        &user.sub,
        "class",
        &format!("class_id={class_id}, added={}, updated={}", report.added, report.updated),
        Some(tid.as_str()),
    );
    Ok(Json(report))
}
