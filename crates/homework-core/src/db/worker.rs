//! 后台打工人：独立任务里监听命令、执行 SQL、把结果回传给界面。
//!
//! 大白话：界面前台负责接待（画界面），这个 worker 负责跑腿（查库）。
//! 前台把需求写成小纸条（`DbCommand`）递进来，worker 干完后把答复（`DbEvent`）发回去，
//! 界面永远不用干等数据库，所以不会卡。
//!
//! 数据库是 SQLite：占位符用 `?`；自增 id 用 `last_insert_rowid()` 拿（要在同一事务里，
//! 因为该函数返回的是“当前数据库连接”上一次 INSERT 的 rowid）；
//! “有就更新、没有就插入”用 `ON CONFLICT ... DO ...`。
//!
//! ## 阶段 0 重构说明
//! 原来写操作 SQL 全挤在 `handle_command` 的各个 `match` 分支里。现在把它们抽成
//! `pub(crate)` 自由函数（`add_class` / `import_students_*` / `add_assignment` /
//! `save_submission` 等），`handle_command` 只负责“调用 + 回传事件”。
//! 这样 [`crate::commands::facade`] 这套 UI 无关门面也能直接复用同一份 SQL，
//! 杜绝“worker 一份、门面一份”两处实现漂移。

use super::models::*;
use crate::commands::{DbCommand, DbEvent};
use calamine::{Data, Reader};
use sqlx::SqlitePool;
use std::io::Cursor;
use tokio::sync::mpsc;

/// 后台主循环：一直接收命令，直到发送端关闭。
pub async fn run_db_worker(mut rx: mpsc::Receiver<DbCommand>, tx: mpsc::Sender<DbEvent>, pool: SqlitePool) {
    // `recv().await` 会一直等，除非 UI 那边把通道关了才会退出循环
    while let Some(cmd) = rx.recv().await {
        if let Err(e) = handle_command(cmd, &tx, &pool).await {
            // 出错不 panic，只打印出来，程序继续跑
            eprintln!("数据库操作失败：{e}");
        }
    }
}

/// 把一条命令拆开执行，并把结果经通道发回界面。
async fn handle_command(cmd: DbCommand, tx: &mpsc::Sender<DbEvent>, pool: &SqlitePool) -> anyhow::Result<()> {
    match cmd {
        // ---------- 账户：登录 / 注册 ----------
        DbCommand::LoginUser { username, password } => {
            match login_user(pool, &username, &password).await {
                Ok(user) => send(tx, DbEvent::LoginSuccess { user }).await,
                Err(reason) => send(tx, DbEvent::LoginFailed { reason }).await,
            }
        }
        DbCommand::RegisterUser { username, password, display_name } => {
            match register_user(pool, &username, &password, &display_name).await {
                Ok(user) => send(tx, DbEvent::RegisterSuccess { user }).await,
                Err(reason) => send(tx, DbEvent::RegisterFailed { reason }).await,
            }
        }

        // ---------- 班级（都用 teacher_id 做数据隔离，只看自己的班） ----------
        DbCommand::AddClass { teacher_id, name } => {
            add_class(pool, teacher_id, &name).await?;
            send(
                tx,
                DbEvent::OperationComplete {
                    success: true,
                    message: format!("班级「{name}」已创建"),
                },
            )
            .await;
        }

        DbCommand::DeleteClass { class_id } => {
            delete_class(pool, class_id).await?;
            send(
                tx,
                DbEvent::OperationComplete {
                    success: true,
                    message: format!("班级（id={class_id}）已删除"),
                },
            )
            .await;
        }

        DbCommand::GetClasses { teacher_id } => {
            let classes = get_classes(pool, teacher_id).await?;
            send(tx, DbEvent::ClassesLoaded(classes)).await;
        }

        DbCommand::ImportStudents { class_id, students } => {
            let inserted = import_students_basic(pool, class_id, &students).await?;
            send(
                tx,
                DbEvent::OperationComplete {
                    success: true,
                    message: format!("成功导入 {inserted} 名学生"),
                },
            )
            .await;
        }

        DbCommand::ImportStudentsFromXlsx { class_id, file_path } => {
            match import_students_from_file(pool, class_id, &file_path).await? {
                ImportOutcome::Empty => {
                    send(
                        tx,
                        DbEvent::ImportFailed {
                            message: "名单里没有解析到学生行（请确认没有多余表头、且前两列是「学号/姓名」）".to_string(),
                        },
                    )
                    .await;
                }
                ImportOutcome::Done { inserted, skipped } => {
                    send(
                        tx,
                        DbEvent::StudentsImported {
                            class_id,
                            count: inserted,
                            skipped,
                        },
                    )
                    .await;
                }
            }
        }

        DbCommand::AddAssignment { class_id, date, content, exam_type } => {
            let assignment = add_assignment(pool, class_id, &date, &content, exam_type).await?;
            send(tx, DbEvent::AssignmentAdded { assignment }).await;
        }

        DbCommand::CreateAssignment { class_id, date, subject, title, exam_type } => {
            sqlx::query(
                "INSERT INTO assignments (class_id, date, subject, title, exam_type)
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(class_id)
            .bind(&date)
            .bind(&subject)
            .bind(&title)
            .bind(exam_type)
            .execute(pool)
            .await?;
            send(
                tx,
                DbEvent::OperationComplete {
                    success: true,
                    message: format!("作业「{title}」已创建"),
                },
            )
            .await;
        }

        DbCommand::SaveSubmission {
            assignment_id,
            student_id,
            status,
            score,
            correction_status,
            wrong_questions,
            grade_level,
        } => {
            save_submission(
                pool,
                assignment_id,
                student_id,
                &status,
                &score,
                &correction_status,
                &wrong_questions,
                &grade_level,
            )
            .await?;
            send(
                tx,
                DbEvent::OperationComplete {
                    success: true,
                    message: "提交记录已保存".to_string(),
                },
            )
            .await;
        }

        DbCommand::GetStudentsByClass { class_id } => {
            let students = get_students(pool, class_id).await?;
            send(tx, DbEvent::StudentsLoaded(students)).await;
        }

        DbCommand::GetAssignmentsByClass { class_id } => {
            let assignments = get_assignments(pool, class_id).await?;
            send(tx, DbEvent::AssignmentsLoaded(assignments)).await;
        }

        DbCommand::GetSubmissionsByAssignment { assignment_id } => {
            let submissions = sqlx::query_as::<_, Submission>(
                "SELECT * FROM submissions WHERE assignment_id = ?",
            )
            .bind(assignment_id)
            .fetch_all(pool)
            .await?;
            send(tx, DbEvent::SubmissionsLoaded(submissions)).await;
        }

        DbCommand::GetAllSubmissionsByClass { class_id } => {
            // 一次性取齐：学生 + 作业 + 全部分提交，打包成一条事件回传，让界面一次装进某个班级标签
            let students = sqlx::query_as::<_, Student>(
                "SELECT * FROM students WHERE class_id = ? ORDER BY student_number",
            )
            .bind(class_id)
            .fetch_all(pool)
            .await?;
            let assignments =
                sqlx::query_as::<_, Assignment>("SELECT * FROM assignments WHERE class_id = ?")
                    .bind(class_id)
                    .fetch_all(pool)
                    .await?;
            // 通过 join 作业表过滤出属于这个班的全部提交，跨作业一次性取出
            let submissions = sqlx::query_as::<_, Submission>(
                "SELECT sub.* FROM submissions sub
                 JOIN assignments a ON a.id = sub.assignment_id
                 WHERE a.class_id = ?
                 ORDER BY a.date, sub.student_id",
            )
            .bind(class_id)
            .fetch_all(pool)
            .await?;
            send(
                tx,
                DbEvent::AllSubmissionsLoaded {
                    students,
                    assignments,
                    submissions,
                },
            )
            .await;
        }

        DbCommand::GetSemesterStats { class_id } => {
            let stats = aggregate_semester(pool, class_id).await?;
            send(tx, DbEvent::SemesterStatsLoaded(stats)).await;
        }
    }

    Ok(())
}

// ===================== 班级 =====================

/// 新建一个班级（归属 `teacher_id`，做数据隔离），返回新班级的自增 id。
pub(crate) async fn add_class(pool: &SqlitePool, teacher_id: i32, name: &str) -> anyhow::Result<i32> {
    let mut tx_db = pool.begin().await?;
    sqlx::query("INSERT INTO classes (teacher_id, name) VALUES (?, ?)")
        .bind(teacher_id)
        .bind(name)
        .execute(&mut *tx_db)
        .await?;
    let new_id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx_db)
        .await?;
    tx_db.commit().await?;
    Ok(new_id as i32)
}

/// 删除一个班级；外键级联（`foreign_keys(true)`）一并删掉其学生/作业/提交/本地预警。
pub(crate) async fn delete_class(pool: &SqlitePool, class_id: i32) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM classes WHERE id = ?")
        .bind(class_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 取某位老师名下的全部班级（按 id 升序）。
pub(crate) async fn get_classes(pool: &SqlitePool, teacher_id: i32) -> anyhow::Result<Vec<Class>> {
    let classes = sqlx::query_as::<_, Class>(
        "SELECT id, name FROM classes WHERE teacher_id = ? ORDER BY id",
    )
    .bind(teacher_id)
    .fetch_all(pool)
    .await?;
    Ok(classes)
}

// ===================== 学生导入 =====================

/// 导入结果：空名单（`Empty`）与“已插入/已跳过”（`Done`）。
///
/// 区分出来是为了让界面在“文件解析不到学生”时弹 `ImportFailed`，
/// 而正常导入（可能 0 插入但跳过若干）走 `StudentsImported`。
pub(crate) enum ImportOutcome {
    Empty,
    Done { inserted: usize, skipped: usize },
}

/// 用一份显式名单（`(学号, 姓名)`）逐条插入该班（无冲突保护，原 `ImportStudents` 语义）。
///
/// 返回实际插入的行数（等于名单长度；重复主键会直接报错，沿用旧行为）。
pub(crate) async fn import_students_basic(
    pool: &SqlitePool,
    class_id: i32,
    students: &[(String, String)],
) -> anyhow::Result<usize> {
    let mut tx_db = pool.begin().await?;
    for (student_no, name) in students {
        sqlx::query(
            "INSERT INTO students (class_id, student_number, name)
             VALUES (?, ?, ?)",
        )
        .bind(class_id)
        .bind(student_no)
        .bind(name)
        .execute(&mut *tx_db)
        .await?;
    }
    tx_db.commit().await?;
    Ok(students.len())
}

/// 用「存在则更新姓名、不存在则插入」的事务导入（xlsx 专用），返回 [`XlsxImportReport`]。
///
/// 幂等：同一 (班级, 学号) 重复导入不会新增行，只会覆盖姓名（`updated++`）；
/// 名字不变也算 updated（便于老师修正名单）。单行写入失败不中断整批——记下失败行后继续。
async fn import_students_xlsx(
    pool: &SqlitePool,
    class_id: i32,
    students: &[(String, String)],
) -> anyhow::Result<XlsxImportReport> {
    let mut tx_db = pool.begin().await?;
    let mut report = XlsxImportReport::default();
    for (student_no, name) in students {
        // 先看这行学号在不在（同事务内，保证一致）
        let existing: Option<i32> = sqlx::query_scalar(
            "SELECT id FROM students WHERE class_id = ? AND student_number = ?",
        )
        .bind(class_id)
        .bind(student_no)
        .fetch_optional(&mut *tx_db)
        .await?;
        let res = match existing {
            Some(id) => {
                report.updated += 1;
                sqlx::query("UPDATE students SET name = ? WHERE id = ?")
                    .bind(name)
                    .bind(id)
                    .execute(&mut *tx_db)
                    .await
            }
            None => {
                report.added += 1;
                sqlx::query(
                    "INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?)",
                )
                .bind(class_id)
                .bind(student_no)
                .bind(name)
                .execute(&mut *tx_db)
                .await
            }
        };
        // 单行写入失败（极端约束冲突等）不中断整批：记录失败行明细，继续下一行
        if let Err(e) = res {
            report.failed += 1;
            report.failed_rows.push((student_no.clone(), name.clone()));
            eprintln!("导入学生行失败（{student_no} / {name}）：{e}");
        }
    }
    tx_db.commit().await?;
    Ok(report)
}

/// 从 xlsx 文件导入（worker 通道用）：解析 → 空则 `Empty`，否则事务导入。
///
/// 对外仍是旧的 [`ImportOutcome`] 契约（egui 端依赖），内部把 [`XlsxImportReport`]
/// 折算成 `{ inserted: 新增+更新, skipped: 失败 }`，不破坏既有事件语义。
pub(crate) async fn import_students_from_file(
    pool: &SqlitePool,
    class_id: i32,
    path: &str,
) -> anyhow::Result<ImportOutcome> {
    let students = parse_students_from_xlsx(path)?;
    if students.is_empty() {
        return Ok(ImportOutcome::Empty);
    }
    let report = import_students_xlsx(pool, class_id, &students).await?;
    Ok(ImportOutcome::Done {
        inserted: report.added + report.updated,
        skipped: report.failed,
    })
}

/// 从 xlsx 字节流导入（门面 `import_students(class_id, bytes)` 用）：内存解析、不落盘。
pub(crate) async fn import_students_from_bytes(
    pool: &SqlitePool,
    class_id: i32,
    bytes: &[u8],
) -> anyhow::Result<XlsxImportReport> {
    // 空字节流（前端传空 / 解析为 0 行）直接返回全 0 报告，避免 calamine 把空流当损坏 zip 报错。
    if bytes.is_empty() {
        return Ok(XlsxImportReport::default());
    }
    let students = parse_students_from_xlsx_bytes(bytes)?;
    if students.is_empty() {
        return Ok(XlsxImportReport::default());
    }
    import_students_xlsx(pool, class_id, &students).await
}

// ===================== 作业 =====================

/// 新增一次作业，并给该班每个学生预插一条「未交 / 无需订正」占位行，返回新作业。
pub(crate) async fn add_assignment(
    pool: &SqlitePool,
    class_id: i32,
    date: &str,
    content: &str,
    exam_type: ExamType,
) -> anyhow::Result<Assignment> {
    // 1) 用一趟事务完成：插作业 → 用 last_insert_rowid() 取回新 id
    //    （SQLite 的 last_insert_rowid 是“当前连接”上一次 INSERT 的值，必须在同一事务/连接里查）
    let mut tx_db = pool.begin().await?;
    sqlx::query(
        "INSERT INTO assignments (class_id, date, subject, title, exam_type)
         VALUES (?, ?, '', ?, ?)",
    )
    .bind(class_id)
    .bind(date)
    .bind(content)
    .bind(exam_type)
    .execute(&mut *tx_db)
    .await?;
    let new_id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx_db)
        .await?;
    let new_id = new_id as i32;

    // 2) 该班全部学生（仍在同一事务里取，避免换连接）
    let students = sqlx::query_as::<_, Student>(
        "SELECT id, class_id, name, student_number FROM students WHERE class_id = ?",
    )
    .bind(class_id)
    .fetch_all(&mut *tx_db)
    .await?;

    // 3) 为该班每个学生预插一条“未交 / 无需订正”，新列一出来就有格子
    for st in &students {
        // ON CONFLICT DO NOTHING：万一撞到 UNIQUE(assignment_id, student_id) 就跳过
        sqlx::query(
            "INSERT INTO submissions
                (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced)
             VALUES (?, ?, '未交', NULL, '无需订正', NULL, NULL, FALSE)
             ON CONFLICT (assignment_id, student_id) DO NOTHING",
        )
        .bind(new_id)
        .bind(st.id)
        .execute(&mut *tx_db)
        .await?;
    }
    tx_db.commit().await?;

    let assignment = sqlx::query_as::<_, Assignment>(
        "SELECT id, date, title, exam_type FROM assignments WHERE id = ?",
    )
    .bind(new_id)
    .fetch_one(pool)
    .await?;

    Ok(assignment)
}

// ===================== 提交明细 =====================

/// 现有提交行读出的字段元组（status, score, correction_status, wrong_questions, grade_level）。
type ExistingSubmission = (String, Option<String>, String, Option<String>, Option<String>);

/// 单条 UPSERT 的内联实现（不绑定具体 executor，pool 与事务都能调用）。
///
/// 抽出来是为了让「单条保存」与「批量事务保存」复用**同一句** SQL，
/// 杜绝两处 INSERT/UPDATE 口径漂移；`hub_synced` 恒为 FALSE，
/// 交由既有 P2P 同步路径扫描未同步行去广播（不在此处写任何 P2P/签名逻辑）。
#[allow(clippy::too_many_arguments)]
async fn upsert_one(
    exec: impl sqlx::Executor<'_, Database = sqlx::Sqlite>,
    assignment_id: i32,
    student_id: i32,
    status: &str,
    score: &Option<String>,
    correction_status: &str,
    wrong_questions: &Option<String>,
    grade_level: &Option<String>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO submissions
         (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced)
         VALUES (?, ?, ?, ?, ?, ?, ?, FALSE)
         ON CONFLICT (assignment_id, student_id) DO UPDATE SET
            status            = excluded.status,
            score             = excluded.score,
            correction_status = excluded.correction_status,
            wrong_questions   = excluded.wrong_questions,
            grade_level       = excluded.grade_level",
    )
    .bind(assignment_id)
    .bind(student_id)
    .bind(status)
    .bind(score)
    .bind(correction_status)
    .bind(wrong_questions)
    .bind(grade_level)
    .execute(exec)
    .await?;
    Ok(())
}

/// 保存一条交作业明细（成绩/状态/错题/等第）；同一 (作业, 学生) 已存在则更新，否则插入。
#[allow(clippy::too_many_arguments)]
pub(crate) async fn save_submission(
    pool: &SqlitePool,
    assignment_id: i32,
    student_id: i32,
    status: &str,
    score: &Option<String>,
    correction_status: &str,
    wrong_questions: &Option<String>,
    grade_level: &Option<String>,
) -> anyhow::Result<()> {
    upsert_one(pool, assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level).await
}

/// 批量保存 dirty 改动：把多笔 [`SubmissionDelta`](crate::db::models::SubmissionDelta)
/// 按 (student_id, assignment_id) 归并到同一行，读出现有行后只覆盖被改字段，
/// 整批在一个事务里提交；提交后跑一遍预警重算。
///
/// - `field`：`status` / `score` / `grade` / `correction` / `wrong`（与前端 GridState 字段对齐）
/// - `value`：`None` 表示清空该字段（成绩/等第/错题置空；状态/订正如为空回退默认）
/// - 复用 [`upsert_one`]（与单条保存同一句 SQL），`hub_synced` 恒 FALSE → 既有 P2P 路径广播；
///   预警重算复用 `hub::evaluate_class_warnings`，与 `get_warnings` 同源。
pub(crate) async fn save_submissions_bulk(
    pool: &SqlitePool,
    class_id: i32,
    deltas: &[SubmissionDelta],
) -> anyhow::Result<()> {
    if deltas.is_empty() {
        return Ok(());
    }

    // 按 (学生, 作业) 归并，避免同一格多次 delta 各写一遍。
    let mut grouped: std::collections::HashMap<(i32, i32), Vec<&SubmissionDelta>> =
        std::collections::HashMap::new();
    for d in deltas {
        grouped.entry((d.student_id, d.assignment_id)).or_default().push(d);
    }

    let mut tx = pool.begin().await?;
    for ((student_id, assignment_id), cell_deltas) in grouped {
        // 读现有行（事务内，保证与本次写入一致）
        let existing: Option<ExistingSubmission> =
            sqlx::query_as(
                "SELECT status, score, correction_status, wrong_questions, grade_level \
                 FROM submissions WHERE assignment_id = ? AND student_id = ?",
            )
            .bind(assignment_id)
            .bind(student_id)
            .fetch_optional(&mut *tx)
            .await?;

        let (mut status, mut score, mut correction, mut wrong, mut grade) = match existing {
            Some((s, sc, c, w, g)) => (s, sc, c, w, g),
            None => ("未交".to_string(), None, "无需订正".to_string(), None, None),
        };

        for d in cell_deltas {
            match d.field.as_str() {
                "status" => status = d.value.clone().unwrap_or_else(|| "未交".to_string()),
                "score" => score = d.value.clone(),
                "grade" => grade = d.value.clone(),
                "correction" => correction = d.value.clone().unwrap_or_else(|| "无需订正".to_string()),
                "wrong" => wrong = d.value.clone(),
                _ => {} // 未知字段忽略，不破坏事务
            }
        }

        upsert_one(&mut *tx, assignment_id, student_id, &status, &score, &correction, &wrong, &grade).await?;
    }
    tx.commit().await?;

    // 预警重算（复用既有 warning 路径；P2P 广播由 hub_synced=FALSE 触发既有同步）
    crate::hub::evaluate_class_warnings(pool, class_id).await?;
    Ok(())
}

// ===================== 查询 =====================

/// 取某班全部学生（按学号升序）。
pub(crate) async fn get_students(pool: &SqlitePool, class_id: i32) -> anyhow::Result<Vec<Student>> {
    let students = sqlx::query_as::<_, Student>(
        "SELECT * FROM students WHERE class_id = ? ORDER BY student_number",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;
    Ok(students)
}

/// 取某班全部作业。
pub(crate) async fn get_assignments(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<Assignment>> {
    let assignments =
        sqlx::query_as::<_, Assignment>("SELECT * FROM assignments WHERE class_id = ?")
            .bind(class_id)
            .fetch_all(pool)
            .await?;
    Ok(assignments)
}

/// 跨作业一次性取出某班全部提交明细（多维表格横向展示用）。
pub(crate) async fn get_all_submissions(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<Submission>> {
    let submissions = sqlx::query_as::<_, Submission>(
        "SELECT sub.* FROM submissions sub
         JOIN assignments a ON a.id = sub.assignment_id
         WHERE a.class_id = ?
         ORDER BY a.date, sub.student_id",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;
    Ok(submissions)
}

// ===================== 账户：注册 / 登录 =====================

/// 注册一位新老师：先查用户名有没有被占用，再用 bcrypt 把明文密码哈希后存库。
/// 成功时直接返回完整账号（省得前端再补一次登录）。
pub async fn register_user(
    pool: &SqlitePool,
    username: &str,
    password: &str,
    display_name: &str,
) -> Result<User, String> {
    // 1) 检查用户名是否已存在
    let existing = sqlx::query_scalar::<_, i32>("SELECT id FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("数据库错误：{e}"))?;
    if existing.is_some() {
        return Err("用户名已存在".to_string());
    }

    // 2) bcrypt 加密（cost=4 是为了 Windows 低配机器也能快速算完；正式用可调大到 10~12）
    let password_hash = bcrypt::hash(password, 4).map_err(|e| format!("密码加密失败：{e}"))?;

    // 3) 用一趟事务插入并拿回自增 id（last_insert_rowid 必须在同一连接/事务里查）
    let mut tx_db = pool
        .begin()
        .await
        .map_err(|e| format!("数据库错误：{e}"))?;
    sqlx::query(
        "INSERT INTO users (username, password_hash, display_name) VALUES (?, ?, ?)",
    )
    .bind(username)
    .bind(password_hash)
    .bind(display_name)
    .execute(&mut *tx_db)
    .await
    .map_err(|e| format!("注册失败：{e}"))?;
    let id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx_db)
        .await
        .map_err(|e| format!("注册失败：{e}"))?;
    tx_db.commit().await.map_err(|e| format!("注册失败：{e}"))?;
    let id = id as i32;

    // 4) 读回完整账号行，当作“已登录”返回
    fetch_user_by_id(pool, id)
        .await
        .map_err(|e| format!("读取账号失败:{e}"))
}

/// 登录：按用户名查出账号，再用 bcrypt 比对其存库的哈希。
pub async fn login_user(pool: &SqlitePool, username: &str, password: &str) -> Result<User, String> {
    let user: User = sqlx::query_as::<_, User>(
        "SELECT id, username, password_hash, display_name, created_at
         FROM users WHERE username = ?",
    )
    .bind(username)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("数据库错误：{e}"))?
    .ok_or_else(|| "用户名或密码错误".to_string())?;

    // 明文对比哈希，对不上就当作“账号或密码错”，不透露是哪个错了
    bcrypt::verify(password, &user.password_hash)
        .map_err(|e| format!("密码验证失败：{e}"))?
        .then_some(())
        .ok_or_else(|| "用户名或密码错误".to_string())?;

    Ok(user)
}

/// 按 id 读出一条账号（注册后回给前端用）。
pub(crate) async fn fetch_user_by_id(pool: &SqlitePool, id: i32) -> Result<User, sqlx::Error> {
    sqlx::query_as::<_, User>(
        "SELECT id, username, password_hash, display_name, created_at FROM users WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
}

// ===================== 预警缓存（local_warnings） =====================
// 这几个函数由 hub 后台 worker 调用（它手上有连接池 pool），
// 负责把中枢预警落成本机缓存、按班级读回、以及确认后把状态翻成 Acknowledged。

/// 把一条本地预警写进 `local_warnings`：按 `warning_id` 唯一，有则更新、无则插入（UPSERT）。
pub(crate) async fn upsert_local_warning(pool: &SqlitePool, w: &LocalWarning) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO local_warnings
            (student_id, warning_id, reason, severity, status, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (warning_id) DO UPDATE SET
            student_id = excluded.student_id,
            reason     = excluded.reason,
            severity   = excluded.severity,
            status     = excluded.status,
            created_at = excluded.created_at",
    )
    .bind(w.student_id)
    .bind(&w.warning_id)
    .bind(&w.reason)
    .bind(&w.severity)
    .bind(&w.status)
    .bind(w.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 读出某个班级所有学生名下缓存的预警（按学号、时间倒序排序，方便界面分组上色）。
pub(crate) async fn get_warnings_by_class(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<LocalWarning>> {
    sqlx::query_as::<_, LocalWarning>(
        "SELECT lw.student_id, lw.warning_id, lw.reason, lw.severity, lw.status, lw.created_at
         FROM local_warnings lw
         JOIN students s ON s.id = lw.student_id
         WHERE s.class_id = ?
         ORDER BY s.student_number, lw.created_at DESC",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

/// 确认预警后，把本地缓存那一行的状态改成 Acknowledged，这样下次刷新圆点就变绿。
pub(crate) async fn set_warning_status(
    pool: &SqlitePool,
    warning_id: &str,
    status: &str,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE local_warnings SET status = ? WHERE warning_id = ?")
        .bind(status)
        .bind(warning_id)
        .execute(pool)
        .await?;
    Ok(())
}

// ===================== 统计 =====================

/// 跨作业汇总一个班级整个学期的每名学生数据（供学期末总评使用）。
///
/// 步骤：先取该班所有作业（按日期排序），据此算出"前半/后半学期"分界；
/// 再取这些作业下所有提交明细，按学生分组累加次数与成绩平均。
pub(crate) async fn aggregate_semester(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<StudentSemesterStat>> {
    // 1) 学生的学期作业按日期排序
    let assignments: Vec<Assignment> =
        sqlx::query_as::<_, Assignment>("SELECT * FROM assignments WHERE class_id = ? ORDER BY date")
            .bind(class_id)
            .fetch_all(pool)
            .await?;
    let total = assignments.len() as i32;

    // 前半/后半分界：取中间位置，前半包含中点，后半从中点之后开始
    let split = assignments.len() / 2;
    let first_half_ids = assignments.iter().take(split).map(|a| a.id).collect::<Vec<_>>();
    let second_half_ids = assignments.iter().skip(split).map(|a| a.id).collect::<Vec<_>>();

    // 2) 取出这些作业下全部提交明细（通过 join 作业表过滤班级）
    let submissions: Vec<Submission> = sqlx::query_as::<_, Submission>(
        "SELECT sub.* FROM submissions sub
         JOIN assignments a ON a.id = sub.assignment_id
         WHERE a.class_id = ?",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;

    let mut students: Vec<Student> =
        sqlx::query_as::<_, Student>("SELECT * FROM students WHERE class_id = ? ORDER BY student_number")
            .bind(class_id)
            .fetch_all(pool)
            .await?;
    // 稳定排序，让同一班的出现在报告中的顺序固定
    students.sort_by(|a, b| a.student_number.cmp(&b.student_number));

    let mut stats = Vec::new();
    for st in &students {
        let rows: Vec<&Submission> = submissions.iter().filter(|s| s.student_id == st.id).collect();

        let mut submitted = 0i32;
        let mut absent = 0i32;
        let mut makeup = 0i32;
        let mut exempt = 0i32;
        let mut need_correct = 0i32;
        let mut corrected = 0i32;
        let mut score_sum = 0f32;
        let mut score_cnt = 0i32;
        let mut first_sum = 0f32;
        let mut first_cnt = 0i32;
        let mut second_sum = 0f32;
        let mut second_cnt = 0i32;

        for r in &rows {
            match r.status.as_str() {
                "已交" | "补交" => submitted += 1,
                "未交" => absent += 1,
                "免做" => exempt += 1,
                _ => {}
            }
            if r.status == "补交" {
                makeup += 1;
            }
            match r.correction_status.as_str() {
                "已订正" => {
                    corrected += 1;
                    need_correct += 1;
                }
                "待订正" => need_correct += 1,
                _ => {}
            }

            if let Some(common_score) = score_to_percent(r.score.as_deref()) {
                score_sum += common_score;
                score_cnt += 1;
                if first_half_ids.contains(&r.assignment_id) {
                    first_sum += common_score;
                    first_cnt += 1;
                }
                if second_half_ids.contains(&r.assignment_id) {
                    second_sum += common_score;
                    second_cnt += 1;
                }
            }
        }

        stats.push(StudentSemesterStat {
            student_id: st.id,
            student_name: st.name.clone(),
            student_number: st.student_number.clone(),
            assignment_count: total,
            submitted,
            absent,
            makeup,
            exempt,
            need_correct,
            corrected,
            avg_score: if score_cnt > 0 { score_sum / score_cnt as f32 } else { 0.0 },
            first_half_avg: if first_cnt > 0 { first_sum / first_cnt as f32 } else { 0.0 },
            second_half_avg: if second_cnt > 0 { second_sum / second_cnt as f32 } else { 0.0 },
            has_grades: score_cnt > 0,
        });
    }

    Ok(stats)
}

/// 用 calamine 打开 xlsx，读第一个工作表，返回 `(学号, 姓名)` 名单。
///
/// 规则：每行取前两列，第一列当学号、第二列当姓名；空行 / 表头行 / 少列的行跳过。
/// 表头判断：只要前两列里某个单元格文本含“学号 / 姓名 / 班级”一类的关键字就当表头。
pub(crate) fn parse_students_from_xlsx(path: &str) -> anyhow::Result<Vec<(String, String)>> {
    let mut workbook: calamine::Xlsx<_> = calamine::open_workbook(path)?;
    let sheet_name = workbook
        .sheet_names()
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("Excel 里没有工作表"))?;
    let range = workbook.worksheet_range(&sheet_name)?;
    Ok(parse_sheet_rows(&range))
}

/// 从 xlsx 字节流解析名单（门面 `import_students` 用，不落盘）。
pub(crate) fn parse_students_from_xlsx_bytes(bytes: &[u8]) -> anyhow::Result<Vec<(String, String)>> {
    let mut workbook: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(bytes))?;
    let sheet_name = workbook
        .sheet_names()
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("Excel 里没有工作表"))?;
    let range = workbook.worksheet_range(&sheet_name)?;
    Ok(parse_sheet_rows(&range))
}

/// 把一张表的前两列抽成 `(学号, 姓名)` 名单，跳过表头/空行/少列行。
fn parse_sheet_rows(range: &calamine::Range<Data>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for row in range.rows() {
        if row.len() < 2 {
            continue;
        }
        let no = cell_text(&row[0]);
        let name = cell_text(&row[1]);
        // 表头或空行：跳过
        let is_header = row
            .iter()
            .take(2)
            .any(|c| matches!(c, Data::String(s) if s.contains("学号") || s.contains("姓名") || s.contains("班级")));
        if is_header || no.trim().is_empty() || name.trim().is_empty() {
            continue;
        }
        out.push((no.trim().to_string(), name.trim().to_string()));
    }
    out
}

/// 把一个 Excel 单元格转成文本。数字学号如果是整数值，就按整数显示（避免出现 "007.0" 这种）。
fn cell_text(data: &Data) -> String {
    match data {
        Data::String(s) => s.clone(),
        Data::Float(f) => {
            if f.fract() == 0.0 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::DateTime(d) => format!("{d}"),
        Data::Bool(b) => b.to_string(),
        Data::DateTimeIso(d) | Data::DurationIso(d) => d.to_string(),
        _ => String::new(),
    }
}

/// 把一条成绩字符串换算成百分制数字，换算不了（空/未知）就返回 None。
/// 等级映射：A=90，B=75，C=60；"未交" 记 0 分；纯数字则取整并限制在 0~100。
///
/// `pub(crate)`：本地预警引擎也要用同一套换算，避免两处口径不一致。
pub(crate) fn score_to_percent(raw: Option<&str>) -> Option<f32> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    // 先试等级
    match s {
        "A" => return Some(90.0),
        "B" => return Some(75.0),
        "C" => return Some(60.0),
        "未交" => return Some(0.0),
        _ => {}
    }
    // 再试数字
    s.parse::<f32>().ok().map(|v| v.clamp(0.0, 100.0))
}

/// 把事件发回界面；发送失败（例如界面已关闭）就打个日志即可。
async fn send(tx: &mpsc::Sender<DbEvent>, event: DbEvent) {
    if let Err(e) = tx.send(event).await {
        eprintln!("回传结果失败：{e}");
    }
}

/// 只测纯函数（不碰数据库，任何机器上都能跑）。
#[cfg(test)]
mod tests {
    use super::*;
    use sqlx;

    #[test]
    fn score_conversion() {
        assert_eq!(score_to_percent(Some("A")), Some(90.0));
        assert_eq!(score_to_percent(Some("B")), Some(75.0));
        assert_eq!(score_to_percent(Some("未交")), Some(0.0));
        assert_eq!(score_to_percent(Some("85")), Some(85.0));
        assert_eq!(score_to_percent(Some("")), None);
        assert_eq!(score_to_percent(None), None);
    }

    /// 批量保存必须：同一格多字段归并、未改字段保持、hub_synced 置 FALSE（触发既有 P2P 广播）、
    /// 且提交后预警重算不报错（复用 evaluate_class_warnings 路径）。
    #[tokio::test]
    async fn test_save_submissions_bulk_merge_and_sync_flag() {
        // 用临时文件库（避开 sqlite::memory: 多连接各建各库的坑），跑完整迁移建表。
        let tmp = std::env::temp_dir().join(format!("hw_bulk_{}.db", std::process::id()));
        let url = tmp.to_string_lossy().to_string();
        let pool = crate::db::init_db_at(&url).await.unwrap();

        // 先建最小外键依赖：用户 → 班级 → 学生 → 作业 → 提交（submissions 外键引用它们）
        sqlx::query("INSERT INTO users (id, username, password_hash, display_name, created_at) VALUES (1, 't', 'h', 'T', '2026-01-01T00:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO classes (id, teacher_id, name) VALUES (1, 1, '测试班')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO students (id, class_id, name, student_number) VALUES (1, 1, '测试', '0001')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO students (id, class_id, name, student_number) VALUES (2, 1, '测试2', '0002')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (10, 1, '2026-01-01', '', '作业', 'homework')")
            .execute(&pool)
            .await
            .unwrap();

        // 预插一格 baseline（submissions 表已迁移存在）
        sqlx::query(
            "INSERT INTO submissions
             (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced)
             VALUES (?, ?, '未交', NULL, '无需订正', NULL, NULL, FALSE)",
        )
        .bind(10)
        .bind(1)
        .execute(&pool)
        .await
        .unwrap();

        let deltas = vec![
            SubmissionDelta { student_id: 1, assignment_id: 10, field: "status".into(), value: Some("已交".into()) },
            SubmissionDelta { student_id: 1, assignment_id: 10, field: "score".into(), value: Some("92".into()) },
            SubmissionDelta { student_id: 1, assignment_id: 10, field: "grade".into(), value: Some("优".into()) },
            SubmissionDelta { student_id: 2, assignment_id: 10, field: "score".into(), value: Some("58".into()) },
        ];
        // 不应报错（包含预警重算）
        save_submissions_bulk(&pool, 1, &deltas).await.unwrap();

        // 格(1,10)：三字段被覆盖，未改的 correction_status / wrong 保持默认，hub_synced = FALSE
        let row: (String, Option<String>, String, Option<String>, Option<String>, i64) = sqlx::query_as(
            "SELECT status, score, correction_status, wrong_questions, grade_level, hub_synced \
             FROM submissions WHERE assignment_id = ? AND student_id = ?",
        )
        .bind(10)
        .bind(1)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.0, "已交");
        assert_eq!(row.1.as_deref(), Some("92"));
        assert_eq!(row.2, "无需订正", "未改字段应保留默认值");
        assert_eq!(row.4.as_deref(), Some("优"));
        assert_eq!(row.5, 0, "hub_synced 必须为 FALSE（触发既有 P2P 广播）");

        // 格(2,10)：仅 score 被改
        let row2: (Option<String>,) = sqlx::query_as(
            "SELECT score FROM submissions WHERE assignment_id = ? AND student_id = ?",
        )
        .bind(10)
        .bind(2)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row2.0.as_deref(), Some("58"));

        let _ = std::fs::remove_file(&tmp);
    }
}
