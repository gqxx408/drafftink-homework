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
use crate::hub::exam_type_to_work_type;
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
            // 该命令变体未带学科（旧接口），落空串 = 界面「未填」。
            let assignment = add_assignment(pool, class_id, &date, "", &content, exam_type).await?;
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
///
/// `subject` 为学科展示名（界面用）；传空串表示未填（列默认值语义一致）。
pub(crate) async fn add_assignment(
    pool: &SqlitePool,
    class_id: i32,
    date: &str,
    subject: &str,
    content: &str,
    exam_type: ExamType,
) -> anyhow::Result<Assignment> {
    // 1) 用一趟事务完成：插作业 → 用 last_insert_rowid() 取回新 id
    //    （SQLite 的 last_insert_rowid 是“当前连接”上一次 INSERT 的值，必须在同一事务/连接里查）
    let mut tx_db = pool.begin().await?;
    sqlx::query(
        "INSERT INTO assignments (class_id, date, subject, title, exam_type)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(class_id)
    .bind(date)
    .bind(subject)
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
        "SELECT id, date, subject, title, exam_type FROM assignments WHERE id = ?",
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

    // 预警重算（复用既有 warning 路径；P2P 广播由 hub_synced=FALSE 触发既有同步）。
    // 传 None = 本班各科都重算：改成绩时老师手上只有当前班，没义务指定学科。
    crate::hub::evaluate_class_warnings(pool, class_id, None).await?;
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

/// 读出某个班级**某一学科**的预警（`warning_id` 里的学科段过滤，#82）。
///
/// 界面按科目筛选时用它：只算了一科就该只看这一科，翻出别的科的行会让老师
/// 以为「我筛了数学怎么还有语文的事」。
pub(crate) async fn get_warnings_by_class_subject(
    pool: &SqlitePool,
    class_id: i32,
    subject_key: &str,
) -> anyhow::Result<Vec<LocalWarning>> {
    // 学科段是 `p2p-{班级键}-{学号}-{学科}-{类型}`，用 `%-{key}-%` 匹配中段；
    // 键由 `subject::canon` 生成（只有字母），不含 LIKE 通配符。
    sqlx::query_as::<_, LocalWarning>(
        "SELECT lw.student_id, lw.warning_id, lw.reason, lw.severity, lw.status, lw.created_at
         FROM local_warnings lw
         JOIN students s ON s.id = lw.student_id
         WHERE s.class_id = ? AND lw.warning_id LIKE '%-' || ? || '-%'
         ORDER BY s.student_number, lw.created_at DESC",
    )
    .bind(class_id)
    .bind(subject_key)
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

/// 一次考试在总评里的聚合结果（供个人报告"期中/期末分数"小节使用）。
#[derive(Debug, Clone)]
pub struct ExamAggregate {
    pub assignment_id: i32,
    pub label: String,
    pub date: String,
    /// 全班该次考试的平均分（难度归一化后）
    pub class_avg: f32,
    /// 每个学生的分数（百分制）；没成绩的不出现在表里
    pub scores: std::collections::HashMap<i32, f32>,
}

/// 跨作业汇总一个班级整个学期的每名学生数据（供学期末总评使用）。
///
/// 步骤：先取该班所有作业（按日期排序），据此算出"前半/后半学期"分界；
/// 再取这些作业下所有提交明细，按学生分组累加次数与成绩平均。
///
/// 同时返回考试聚合 [`ExamAggregate`]，因为个人报告要按"期中/期末分数"分节呈现，
/// 而这些分数无法从"平均分 + 总次数"反推出来。
pub(crate) async fn aggregate_semester(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<StudentSemesterStat>> {
    let (stats, _) = aggregate_semester_with_exams(pool, class_id).await?;
    Ok(stats)
}

/// [`aggregate_semester`] 的完整版：额外返回按考试分组的分数聚合。
///
/// 拆成两个函数是为了不改动既有 10 处调用方（`GetSemesterStats` 命令等），
/// 让"要不要考试聚合"成为调用方显式选择的事，而不是被`aggregate_semester` 强加。
pub(crate) async fn aggregate_semester_with_exams(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<(Vec<StudentSemesterStat>, Vec<ExamAggregate>)> {
    // 1) 学生的学期作业按日期排序
    let assignments: Vec<Assignment> =
        sqlx::query_as::<_, Assignment>("SELECT * FROM assignments WHERE class_id = ? ORDER BY date")
            .bind(class_id)
            .fetch_all(pool)
            .await?;
    let total = assignments.len() as i32;

    // 前半/后半分界：**按日期中点**切分（不是按作业数量对半）。
    //
    // 为什么改：按`len()/2` 切，遇到"考前密集布置复习卷"的学期会把后半段的
    // 复习卷算进"后半学期"，虚高"进步幅度"；遇到假期断层则两段长度悬殊。
    // 日期中点切分对"学期内密度不均"更鲁棒。
    let split_date: Option<String> = if assignments.is_empty() {
        None
    } else {
        // 找到中间位置的作业日期，取它作为分界日（含当日的作业归前半段）
        let mid_idx = assignments.len() / 2;
        Some(assignments[mid_idx].date.clone())
    };
    let (first_half_ids, second_half_ids): (Vec<i32>, Vec<i32>) =
        split_by_date(&assignments, split_date.as_deref());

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

    // 难度系数表：模考 0.85 / 随堂测 0.9 / 常规与期末 1.0 / 竞赛 1.2。
    // 归一化 = raw / factor，让不同类型的分数可比（详见 hub_core::warning_model）。
    let factor_of = |et: ExamType| exam_type_to_work_type(et).difficulty_factor();

    // 逐次考试聚合：只有 is_exam() 的类型（常规/模考/期末/竞赛）才进"考试分数"小节。
    // 回家作业与随堂测量太大、难度不同，混进"期中期末分数"表会让学生误解。
    let mut exam_aggregates: Vec<ExamAggregate> = Vec::new();
    for a in assignments.iter().filter(|a| a.exam_type.is_exam()) {
        let mut scores: std::collections::HashMap<i32, f32> = std::collections::HashMap::new();
        for r in submissions.iter().filter(|s| s.assignment_id == a.id) {
            if let Some(pct) = score_to_percent(r.score.as_deref()) {
                // 难度归一化：把该次考试的原始分折算到"常规考试"标尺
                scores.insert(r.student_id, (pct / factor_of(a.exam_type)).clamp(0.0, 100.0));
            }
        }
        if scores.is_empty() {
            continue;
        }
        let class_avg = scores.values().sum::<f32>() / scores.len() as f32;
        exam_aggregates.push(ExamAggregate {
            assignment_id: a.id,
            label: a.exam_type.label().to_string(),
            date: a.date.clone(),
            class_avg,
            scores,
        });
    }
    // 按日期倒序：报告里最近的考试排在最前
    exam_aggregates.sort_by(|x, y| y.date.cmp(&x.date));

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

        // assignment_id → 该次作业的类型（用于难度归一化）
        let type_of: std::collections::HashMap<i32, ExamType> =
            assignments.iter().map(|a| (a.id, a.exam_type)).collect();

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
                "待订正" | "二次订正" => need_correct += 1,
                // "二次订正"以前落在 `_` 分支被漏计，导致 need_correct 偏小、
                // 订正完成率虚高（`correction_summary` 却单独统计了它，两处口径打架）。
                _ => {}
            }

            if let Some(raw) = score_to_percent(r.score.as_deref()) {
                // 难度归一化后再平均：模考原始分虚高（系数 0.85），不折算会把
                // "考过一次模考"误读成成绩水平跳升。
                let factor = type_of
                    .get(&r.assignment_id)
                    .map(|et| factor_of(*et))
                    .unwrap_or(1.0);
                let normalized = (raw / factor).clamp(0.0, 100.0);
                score_sum += normalized;
                score_cnt += 1;
                if first_half_ids.contains(&r.assignment_id) {
                    first_sum += normalized;
                    first_cnt += 1;
                }
                if second_half_ids.contains(&r.assignment_id) {
                    second_sum += normalized;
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

    Ok((stats, exam_aggregates))
}

/// 按"分界日期"把作业切成两半：日期 < 分界日 的进前半，其余进后半。
///
/// 分界日取中间那次作业的日期（`split_date`），使前半段包含该次作业。
/// `split_date` 为 `None`（空班级）时全部归入后半段，避免出现无意义的"前半段为空"。
fn split_by_date(assignments: &[Assignment], split_date: Option<&str>) -> (Vec<i32>, Vec<i32>) {
    match split_date {
        Some(bound) => {
            let (before, after): (Vec<&Assignment>, Vec<&Assignment>) =
                assignments.iter().partition(|a| a.date.as_str() < bound);
            (
                before.into_iter().map(|a| a.id).collect(),
                after.into_iter().map(|a| a.id).collect(),
            )
        }
        None => (Vec::new(), assignments.iter().map(|a| a.id).collect()),
    }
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
///
/// 公开给服务端 hub-api 复用：C/S 迁移后导入名单可在服务端执行，
/// 解析口径必须与桌面端**同一份**（表头识别/少列跳过），否则两端导入结果会漂移。
pub fn parse_students_from_xlsx_bytes(bytes: &[u8]) -> anyhow::Result<Vec<(String, String)>> {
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
///
/// 等级映射：**A=90，B=75，C=60**（历史值，本次不动）；"未交" 记 0 分；
/// 纯数字则限制在 0~100。
///
/// 本次只做**补全**、不改既有数值：
/// - 补中文等第（优/良/及格/待及格）——老师手写这些词时原先得到 `None`，
///   该次成绩会被**静默排除出均分**，表现为"少考了一次"却无任何提示；
/// - 补 D 与 `+/-` 档——原先只有 A/B/C 三个值可解析。
///
/// 为什么不给 A/B/C 换更"合理"的分值：A/B/C 是老师填的**等级**而非百分制分数，
/// 90/75/60 是项目沿用的换算约定，已被预警引擎的阈值（下滑 10 分等）隐式依赖。
/// 改它会让所有历史数据与预警阈值失配——要调应该单独立项，连同阈值一起重校。
pub(crate) fn score_to_percent(raw: Option<&str>) -> Option<f32> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    // 先试等级（英文A/B/C/D，含常见的 +/- 档）
    match s {
        "A" => return Some(90.0),
        "B" => return Some(75.0),
        "C" => return Some(60.0),
        "D" => return Some(45.0),
        "未交" => return Some(0.0),
        _ => {}
    }
    // 再试中文等第（与 submissions.grade_level 的取值一致）
    match s {
        "优" | "优秀" => return Some(90.0),
        "良" | "良好" => return Some(75.0),
        "及格" => return Some(60.0),
        "待及格" | "不合格" => return Some(45.0),
        _ => {}
    }
    // 最后试数字
    s.parse::<f32>().ok().map(|v| v.clamp(0.0, 100.0))
}

/// 把事件发回界面；发送失败（例如界面已关闭）就打个日志即可。
async fn send(tx: &mpsc::Sender<DbEvent>, event: DbEvent) {
    if let Err(e) = tx.send(event).await {
        eprintln!("回传结果失败：{e}");
    }
}

// ─────────────────────────────────── 错题分析（P1 内核 / P2 复习调度） ───────────────────────────────────

use crate::mistake::{
    self, CauseCounts, ClassHeatmap, ErrorCause, HeatmapCell, HeatmapRow, KpMasteryView,
    QuestionType, RedoResult, ReviewItem,
};
use mistake::mastery::{params_for, update as mastery_update};

/// 今天的 `YYYY-MM-DD`（用教师本地时区，避免 UTC 在凌晨把「明天」算成今天）。
fn today_str() -> String {
    chrono::Local::now().date_naive().format("%Y-%m-%d").to_string()
}

/// 核心写入（SQL 部分）：只接受一个具体连接。
///
/// 刻意**不做成 `Acquire` 泛型**：Tauri async command 要求整个 future 满足 `Send`，
/// 泛型 `Acquire` 在调用链里会触发 rustc「implementation of `Acquire` is not
/// general enough」的已知误报；具体化成 `&mut SqliteConnection` 后推导即恢复。
/// 两条复用路径见 [`apply_mastery_tx`]（事务内）与 [`apply_mastery_pool`]（直连池）。
async fn apply_mastery_conn(
    conn: &mut sqlx::SqliteConnection,
    student_id: i32,
    kp_id: i32,
    is_correct: bool,
    error_cause: Option<ErrorCause>,
    question_type: QuestionType,
    at: &str,
) -> anyhow::Result<f64> {
    let params = params_for(error_cause, question_type);
    let cur: Option<(f64, i32)> = sqlx::query_as::<_, (f64, i32)>(
        "SELECT p_mastery, attempts FROM kp_mastery WHERE student_id = ? AND kp_id = ?",
    )
    .bind(student_id)
    .bind(kp_id)
    .fetch_optional(&mut *conn)
    .await?;
    let (p_old, attempts) = match cur {
        Some((p, a)) => (p.clamp(0.0, 1.0), a.max(0)),
        None => (params.p_init, 0),
    };
    let p_new = mastery_update(p_old, is_correct, &params);

    // 「上次错误/上次正确」时间：只在首次写入该 (学生, 知识点) 时落值，
    // 之后 COALESCE 保留原值，避免同一天多次练习把时间刷成最后一次。
    if p_old == params.p_init && attempts == 0 {
        sqlx::query(
            "INSERT INTO kp_mastery (student_id, kp_id, p_mastery, attempts, last_error_at, last_correct_at)
             VALUES (?, ?, ?, 1, ?, ?)",
        )
        .bind(student_id)
        .bind(kp_id)
        .bind(p_new)
        .bind(if is_correct { None::<&str> } else { Some(at) })
        .bind(if is_correct { Some(at) } else { None::<&str> })
        .execute(&mut *conn)
        .await?;
    } else {
        sqlx::query(
            "UPDATE kp_mastery
                SET p_mastery = ?,
                    attempts = attempts + 1,
                    last_error_at = CASE WHEN ? = 1 THEN last_error_at ELSE ? END,
                    last_correct_at = CASE WHEN ? = 1 THEN ? ELSE last_correct_at END
              WHERE student_id = ? AND kp_id = ?",
        )
        .bind(p_new)
        .bind(is_correct)
        .bind(if is_correct { "" } else { at })
        .bind(is_correct)
        .bind(if is_correct { at } else { "" })
        .bind(student_id)
        .bind(kp_id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(p_new)
}

/// 事务内路径：录错题时把「错题行 + 掌握度 + 复习队列」绑进同一事务。
async fn apply_mastery_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    student_id: i32,
    kp_id: i32,
    is_correct: bool,
    error_cause: Option<ErrorCause>,
    question_type: QuestionType,
    at: &str,
) -> anyhow::Result<f64> {
    // DerefMut 强制转换会自动执行 `&mut Transaction` → `&mut SqliteConnection`，无需显式解引用。
    apply_mastery_conn(
        tx,
        student_id,
        kp_id,
        is_correct,
        error_cause,
        question_type,
        at,
    )
    .await
}

/// 连接池路径：重做单条复习题没有多表一致性要求，直接从池里拿连接。
async fn apply_mastery_pool(
    pool: &SqlitePool,
    student_id: i32,
    kp_id: i32,
    is_correct: bool,
    error_cause: Option<ErrorCause>,
    question_type: QuestionType,
    at: &str,
) -> anyhow::Result<f64> {
    let mut conn = pool.acquire().await?;
    apply_mastery_conn(
        &mut conn,
        student_id,
        kp_id,
        is_correct,
        error_cause,
        question_type,
        at,
    )
    .await
}

/// 录入一条错题：写 `wrong_questions` + 更新 `kp_mastery` + 自动入复习队列。
///
/// 全流程一个事务：三张表要么一起成，要么一起回滚（半条错题会让掌握度与队列对不上）。
///
/// `question_hash` 传 `None` 表示这条错题没录题干指纹（教师最低负担路径）。
/// 空白题（`blank`）**不允许**入库——它是「没做」而非「做错」，走缺交/缺做预警，
/// 混进错题库会把掌握度算法带偏（见 `docs/hw-tracker-wrong-question-analysis.md` 3.2）。
pub(crate) async fn add_wrong_question(
    pool: &SqlitePool,
    student_id: i32,
    assignment_id: i32,
    kp_id: i32,
    error_cause: ErrorCause,
    score_lost: f64,
    question_hash: Option<&str>,
) -> anyhow::Result<WrongQuestion> {
    let at = today_str();
    let hash = question_hash.unwrap_or("").to_string();
    let mut tx = pool.begin().await?;

    sqlx::query(
        "INSERT INTO wrong_questions
             (student_id, assignment_id, kp_id, question_hash, error_cause, score_lost, is_redo_passed, created_at)
         VALUES (?, ?, ?, ?, ?, ?, NULL, ?)",
    )
    .bind(student_id)
    .bind(assignment_id)
    .bind(kp_id)
    .bind(&hash)
    .bind(error_cause.as_str())
    .bind(score_lost.max(0.0))
    .bind(&at)
    .execute(&mut *tx)
    .await?;
    let id: i32 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx)
        .await?;

    // 错 = 做错一题：掌握度按 BKT 往下走。
    apply_mastery_tx(
        &mut tx,
        student_id,
        kp_id,
        /*is_correct=*/ false,
        Some(error_cause),
        QuestionType::Objective,
        &at,
    )
    .await?;

    // 入复习队列：错题录入日 + 1 天到期（`next_due_at` 见 mistake::scheduler）。
    let due = mistake::scheduler::next_due_at(&at, 1);
    sqlx::query(
        "INSERT INTO review_schedule (student_id, question_hash, kp_id, ease, interval_days, due_at, streak)
         VALUES (?, ?, ?, 2.5, 1, ?, 0)",
    )
    .bind(student_id)
    .bind(&hash)
    .bind(kp_id)
    .bind(&due)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(WrongQuestion {
        id,
        student_id,
        assignment_id,
        kp_id,
        question_hash: hash,
        error_cause: error_cause.as_str().to_string(),
        score_lost: score_lost.max(0.0),
        is_redo_passed: None,
        created_at: at,
    })
}

/// 某生某知识点的掌握度视图（含沿知识点树**自底向上**加权聚合后的各级父级）。
///
/// 聚合规则（设计文档 3.1，多级树推广）：每个节点的值 = 直接子节点按「子树出题次数」
/// 的加权平均；按树深**从深到浅**处理，中间节点先聚好自己的值，祖父级再拿它当输入。
/// 返回顺序：DFS（父在前、子紧随），前端照 `depth` 缩进即可渲染任意层级。
pub(crate) async fn get_student_mastery(
    pool: &SqlitePool,
    student_id: i32,
    subject: &str,
) -> anyhow::Result<Vec<KpMasteryView>> {
    #[derive(Debug, Clone)]
    struct KpNode {
        id: i32,
        name: String,
        parent_id: Option<i32>,
    }
    let kps: Vec<KpNode> = sqlx::query_as::<_, (i32, String, Option<i32>)>(
        "SELECT id, name, parent_id FROM knowledge_points WHERE subject = ? ORDER BY id",
    )
    .bind(subject)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(id, name, parent_id)| KpNode { id, name, parent_id })
    .collect();

    #[derive(Debug, sqlx::FromRow)]
    struct MRow {
        kp_id: i32,
        p_mastery: f64,
        attempts: i32,
    }
    let rows: Vec<MRow> = sqlx::query_as::<_, MRow>(
        "SELECT m.kp_id, m.p_mastery, m.attempts
           FROM kp_mastery m
           JOIN knowledge_points k ON k.id = m.kp_id
          WHERE m.student_id = ? AND k.subject = ?",
    )
    .bind(student_id)
    .bind(subject)
    .fetch_all(pool)
    .await?;

    // 同一 kp 的 concept 类错题次数 → 系统性薄弱判定
    let concept_counts: std::collections::HashMap<i32, usize> = sqlx::query_as::<_, (i32, i64)>(
        "SELECT w.kp_id, COUNT(*)
           FROM wrong_questions w
           JOIN knowledge_points k ON k.id = w.kp_id
          WHERE w.student_id = ? AND k.subject = ? AND w.error_cause = 'concept'
          GROUP BY w.kp_id",
    )
    .bind(student_id)
    .bind(subject)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(kp_id, c)| (kp_id, c as usize))
    .collect();

    let mut by_kp: std::collections::HashMap<i32, (f64, i32)> = std::collections::HashMap::new();
    for r in rows {
        by_kp.insert(r.kp_id, (r.p_mastery.clamp(0.0, 1.0), r.attempts.max(0)));
    }

    // children[kp_id] -> 直接子节点（按 id 稳定排序）
    let mut children: std::collections::HashMap<i32, Vec<&KpNode>> =
        std::collections::HashMap::new();
    let mut roots: Vec<&KpNode> = Vec::new();
    for k in &kps {
        match k.parent_id {
            Some(pid) => children.entry(pid).or_default().push(k),
            None => roots.push(k),
        }
    }
    for kids in children.values_mut() {
        kids.sort_by_key(|k| k.id);
    }
    roots.sort_by_key(|k| k.id);

    /// 一个节点聚合后的最终值：p = 掌握度，attempts = 子树出题次数，
    /// concept = 子树 concept 类错题数（系统性薄弱沿树向上看总数）。
    #[derive(Debug, Clone, Copy)]
    struct FinalAgg {
        p: f64,
        attempts: i32,
        concept: usize,
    }
    // final[kp_id]：Some = 该节点有值（自身记录或子树聚合），None = 整棵子树都没练过
    let mut final_map: std::collections::HashMap<i32, FinalAgg> =
        std::collections::HashMap::new();

    // 自底向上：后序遍历（子先于父），父级拿「直接子节点的 final 值」做加权。
    // 权重 = 子节点的子树 attempts（至少 1，避免 0 次练习的子节点被完全忽略）。
    fn post_order(
        node: &KpNode,
        children: &std::collections::HashMap<i32, Vec<&KpNode>>,
        by_kp: &std::collections::HashMap<i32, (f64, i32)>,
        concept_counts: &std::collections::HashMap<i32, usize>,
        final_map: &mut std::collections::HashMap<i32, FinalAgg>,
    ) {
        for kid in children.get(&node.id).into_iter().flatten() {
            post_order(kid, children, by_kp, concept_counts, final_map);
        }
        // 先放自身记录（若有）
        if let Some(&(p, attempts)) = by_kp.get(&node.id) {
            final_map.insert(
                node.id,
                FinalAgg {
                    p,
                    attempts,
                    concept: concept_counts.get(&node.id).copied().unwrap_or(0),
                },
            );
        }
        // 再用直接子节点的 final 值覆盖聚合（文档 3.1：父 = 子加权；聚合优先于自身记录，
        // 因为父节点通常不单独出题，它的水位就该反映整棵子树）
        let mut sum = 0.0_f64;
        let mut wsum = 0.0_f64;
        let mut att_sum = 0_i32;
        let mut concept_sum = 0_usize;
        let mut has_child_data = false;
        if let Some(kids) = children.get(&node.id) {
            for kid in kids {
                if let Some(f) = final_map.get(&kid.id) {
                    has_child_data = true;
                    let w = f.attempts.max(1) as f64;
                    sum += f.p * w;
                    wsum += w;
                    att_sum += f.attempts;
                    concept_sum += f.concept;
                }
            }
        }
        if has_child_data {
            let agg = if wsum <= 0.0 { 0.0 } else { sum / wsum };
            final_map.insert(
                node.id,
                FinalAgg { p: agg.clamp(0.0, 1.0), attempts: att_sum, concept: concept_sum },
            );
        }
    }
    for root in &roots {
        post_order(root, &children, &by_kp, &concept_counts, &mut final_map);
    }

    // DFS 输出（父在前、子紧随），带树深；无数据的叶节点不占行，避免空行刷屏
    fn emit(
        node: &KpNode,
        depth: i32,
        children: &std::collections::HashMap<i32, Vec<&KpNode>>,
        final_map: &std::collections::HashMap<i32, FinalAgg>,
        out: &mut Vec<KpMasteryView>,
    ) {
        if let Some(f) = final_map.get(&node.id) {
            out.push(KpMasteryView {
                kp_id: node.id,
                kp_name: node.name.clone(),
                parent_id: node.parent_id,
                p_mastery: f.p,
                attempts: f.attempts,
                level: mistake::mastery::level_of(f.p).label(),
                is_systemic: mistake::mastery::is_systemic(f.concept, f.p),
                depth,
            });
        }
        if let Some(kids) = children.get(&node.id) {
            for kid in kids {
                emit(kid, depth + 1, children, final_map, out);
            }
        }
    }
    let mut views: Vec<KpMasteryView> = Vec::new();
    for root in &roots {
        emit(root, 0, &children, &final_map, &mut views);
    }
    Ok(views)
}

/// 今日复习队列：某班在 `day`（`YYYY-MM-DD`，传今天即可）该重做的错题，按学号排序。
pub(crate) async fn get_review_queue(
    pool: &SqlitePool,
    class_id: i32,
    day: &str,
) -> anyhow::Result<Vec<ReviewItem>> {
    #[derive(Debug, sqlx::FromRow)]
    struct Row {
        review_id: i32,
        student_id: i32,
        student_name: String,
        kp_id: i32,
        kp_name: String,
        question_hash: String,
        due_at: String,
        interval_days: i32,
        streak: i32,
    }
    let rows: Vec<Row> = sqlx::query_as::<_, Row>(
        "SELECT r.id AS review_id, r.student_id, s.name AS student_name,
                r.kp_id, k.name AS kp_name, r.question_hash,
                r.due_at, r.interval_days, r.streak
           FROM review_schedule r
           JOIN students s ON s.id = r.student_id
           JOIN knowledge_points k ON k.id = r.kp_id
          WHERE s.class_id = ? AND r.due_at <= ?
          ORDER BY s.student_number, r.due_at",
    )
    .bind(class_id)
    .bind(day)
    .fetch_all(pool)
    .await?;

    // 错因不存复习队列（表里没有这列），按 (学生, 知识点, 题干指纹) 回溯最新一条错题。
    let causes: std::collections::HashMap<(i32, i32, String), String> = sqlx::query_as::<_, (i32, i32, String, String)>(
        "SELECT w.student_id, w.kp_id, COALESCE(w.question_hash, ''), w.error_cause
           FROM wrong_questions w
           JOIN students s ON s.id = w.student_id
          WHERE s.class_id = ?",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(a, b, c, d)| ((a, b, c), d))
    .collect();

    Ok(rows
        .into_iter()
        .map(|r| {
            let key = (r.student_id, r.kp_id, r.question_hash.clone());
            let error_cause = causes
                .get(&key)
                .cloned()
                .or_else(|| causes.get(&(r.student_id, r.kp_id, String::new())).cloned())
                .unwrap_or_else(|| "careless".to_string());
            ReviewItem {
                review_id: r.review_id,
                student_id: r.student_id,
                student_name: r.student_name,
                kp_id: r.kp_id,
                kp_name: r.kp_name,
                error_cause,
                question_hash: r.question_hash,
                due_at: r.due_at,
                interval_days: r.interval_days,
                streak: r.streak,
            }
        })
        .collect())
}

/// 重做一条复习题：`passed` 决定 SM-2 走向（通过则间隔放大，未过则归零）。
///
/// 一次做三件事：更新（或删除已毕业的）复习项、回写错题的 `is_redo_passed`、
/// 按 BKT 更新该知识点掌握度。返回更新后的掌握度与下次间隔供前端刷新那一格。
pub(crate) async fn record_redo(
    pool: &SqlitePool,
    review_id: i32,
    passed: bool,
) -> anyhow::Result<RedoResult> {
    let row: Option<(i32, i32, String, f64, i32, i32)> = sqlx::query_as::<_, (i32, i32, String, f64, i32, i32)>(
        "SELECT student_id, kp_id, question_hash, ease, interval_days, streak
           FROM review_schedule WHERE id = ?",
    )
    .bind(review_id)
    .fetch_optional(pool)
    .await?;
    let (student_id, kp_id, hash, ease, interval_days, streak) =
        row.ok_or_else(|| anyhow::anyhow!("复习项不存在（id={review_id}）"))?;

    let today = today_str();
    let state = mistake::scheduler::Sm2State {
        ease: if ease.is_finite() { ease } else { 2.5 },
        interval_days: interval_days.max(1),
        streak,
    };
    let next = if passed {
        mistake::scheduler::after_pass(state)
    } else {
        mistake::scheduler::after_fail(state)
    };
    let due = mistake::scheduler::next_due_at(&today, next.interval_days);

    if mistake::scheduler::graduated(next) {
        // 出队：连续 ≥2 次通过且间隔 ≥14 天，这条错题从复习队列毕业。
        sqlx::query("DELETE FROM review_schedule WHERE id = ?")
            .bind(review_id)
            .execute(pool)
            .await?;
    } else {
        sqlx::query(
            "UPDATE review_schedule
                SET ease = ?, interval_days = ?, due_at = ?, streak = ?
              WHERE id = ?",
        )
        .bind(next.ease)
        .bind(next.interval_days)
        .bind(&due)
        .bind(next.streak)
        .bind(review_id)
        .execute(pool)
        .await?;
    }

    // 回写这条错题（按题干指纹取最新一条）的重做结果；NULL 指纹用 SQLite 的 `IS` 做空值安全比较。
    let hash_param = if hash.is_empty() { None::<String> } else { Some(hash.clone()) };
    sqlx::query(
        "UPDATE wrong_questions SET is_redo_passed = ?
          WHERE id = (SELECT id FROM wrong_questions
                       WHERE student_id = ? AND kp_id = ? AND question_hash IS ?
                       ORDER BY id DESC LIMIT 1)",
    )
    .bind(if passed { 1i32 } else { 0i32 })
    .bind(student_id)
    .bind(kp_id)
    .bind(hash_param)
    .execute(pool)
    .await?;

    // 通过 = 这题会了（BKT 往上涨）；未过 = 又错一次（往下走，且不再叠加概念修正）。
    let p_new = apply_mastery_pool(
        pool,
        student_id,
        kp_id,
        passed,
        None,
        QuestionType::Objective,
        &today,
    )
    .await?;

    Ok(RedoResult {
        review_id,
        passed,
        p_mastery: p_new,
        level: mistake::mastery::level_of(p_new).label(),
        interval_days: next.interval_days,
        ease: next.ease,
        due_at: due.clone(),
        graduated: mistake::scheduler::graduated(next),
    })
}

// ─────────────────────────────────── 知识点管理（查/建/删） ───────────────────────────────────

/// 某科目的全部知识点，**DFS 拓扑序**（父在前、子紧随、带树深），
/// 管理页与补标下拉照序平铺 + 缩进即可渲染任意层级，不用自己组树。
///
/// 同级按 id 排序保证顺序稳定；孤儿节点（父被手改到不存在的 id，理论不该出现）
/// 追加到末尾 depth 0，宁可顺序难看也不丢数据。
pub(crate) async fn list_knowledge_points(
    pool: &SqlitePool,
    subject: &str,
) -> anyhow::Result<Vec<KnowledgePointView>> {
    let all: Vec<KnowledgePoint> = sqlx::query_as::<_, KnowledgePoint>(
        "SELECT id, subject, parent_id, name FROM knowledge_points WHERE subject = ? ORDER BY id",
    )
    .bind(subject)
    .fetch_all(pool)
    .await?;

    // children[parent_id] -> 同级按 id 升序
    let mut children: std::collections::HashMap<Option<i32>, Vec<&KnowledgePoint>> =
        std::collections::HashMap::new();
    for k in &all {
        children.entry(k.parent_id).or_default().push(k);
    }
    for siblings in children.values_mut() {
        siblings.sort_by_key(|k| k.id);
    }

    fn walk(
        children: &std::collections::HashMap<Option<i32>, Vec<&KnowledgePoint>>,
        parent: Option<i32>,
        depth: i32,
        out: &mut Vec<KnowledgePointView>,
    ) {
        if let Some(kids) = children.get(&parent) {
            for k in kids {
                out.push(KnowledgePointView {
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

    let mut out: Vec<KnowledgePointView> = Vec::with_capacity(all.len());
    walk(&children, None, 0, &mut out);

    // 孤儿兜底：DFS 没访问到的（父 id 悬空）追加到末尾，不丢行
    let visited: std::collections::HashSet<i32> = out.iter().map(|v| v.id).collect();
    for k in &all {
        if !visited.contains(&k.id) {
            out.push(KnowledgePointView {
                id: k.id,
                subject: k.subject.clone(),
                parent_id: k.parent_id,
                name: k.name.clone(),
                depth: 0,
            });
        }
    }
    Ok(out)
}

/// 新建知识点（可挂父级形成章节→考点两级树）。返回新 id。
///
/// 校验：父知识点必须存在且**同科目**；同名（同父同科目）由 UNIQUE 约束兜底，
/// 这里转成可读错误而不是让 sqlite 错误码直接冒到教师屏幕上。
pub(crate) async fn create_knowledge_point(
    pool: &SqlitePool,
    subject: &str,
    parent_id: Option<i32>,
    name: &str,
) -> anyhow::Result<i32> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("知识点名称不能为空");
    }
    if let Some(pid) = parent_id {
        let parent: Option<(String,)> =
            sqlx::query_as("SELECT subject FROM knowledge_points WHERE id = ?")
                .bind(pid)
                .fetch_optional(pool)
                .await?;
        let (psub,): (String,) = parent.ok_or_else(|| anyhow::anyhow!("父知识点不存在（id={pid}）"))?;
        if psub != subject {
            anyhow::bail!("父知识点属于「{psub}」，不能挂到「{subject}」下");
        }
    }
    let exists: Option<(i32,)> = sqlx::query_as(
        "SELECT id FROM knowledge_points WHERE subject = ? AND parent_id IS ? AND name = ?",
    )
    .bind(subject)
    .bind(parent_id)
    .bind(name)
    .fetch_optional(pool)
    .await?;
    if exists.is_some() {
        anyhow::bail!("同章节下已有同名知识点「{name}」");
    }

    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO knowledge_points (subject, parent_id, name) VALUES (?, ?, ?)")
        .bind(subject)
        .bind(parent_id)
        .bind(name)
        .execute(&mut *tx)
        .await?;
    let id: i32 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

/// 删除知识点。**有引用就拒绝**：错题/掌握度/复习队列任一存在都说明删了会丢学生历史
/// （外键是 CASCADE，直接删会连错题记录一起蒸发），必须先清数据或留着。
/// 返回被删的 id。
pub(crate) async fn delete_knowledge_point(pool: &SqlitePool, kp_id: i32) -> anyhow::Result<i32> {
    let exists: Option<(i32,)> = sqlx::query_as("SELECT id FROM knowledge_points WHERE id = ?")
        .bind(kp_id)
        .fetch_optional(pool)
        .await?;
    if exists.is_none() {
        anyhow::bail!("知识点不存在（id={kp_id}）");
    }

    let refs: (i64, i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT COUNT(*) FROM wrong_questions WHERE kp_id = ?),
             (SELECT COUNT(*) FROM kp_mastery WHERE kp_id = ?),
             (SELECT COUNT(*) FROM review_schedule WHERE kp_id = ?)",
    )
    .bind(kp_id)
    .bind(kp_id)
    .bind(kp_id)
    .fetch_one(pool)
    .await?;
    let (wq, km, rs) = refs;
    if wq + km + rs > 0 {
        anyhow::bail!(
            "该知识点已有练习记录（错题 {wq} 条 / 掌握度 {km} 条 / 复习队列 {rs} 条），删除会连带丢学生历史，已禁止"
        );
    }
    // 子知识点先于父存在时也一并挡住（有子节点说明它还在被使用）
    let children: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM knowledge_points WHERE parent_id = ?")
        .bind(kp_id)
        .fetch_one(pool)
        .await?;
    if children > 0 {
        anyhow::bail!("该章节下还有 {children} 个子知识点，先删/移动子节点再删章节");
    }

    sqlx::query("DELETE FROM knowledge_points WHERE id = ?")
        .bind(kp_id)
        .execute(pool)
        .await?;
    Ok(kp_id)
}

// ─────────────────────────────────── 班级热力图（doc 3.4 教学盲区检测） ───────────────────────────────────

/// 班级热力图：行=学生（按学号）、列=知识点（只铺本班有掌握度记录的），格子=掌握度
/// + 错因分布 + 系统性薄弱标记。数据缺失的交点 `p_mastery = None`（≠0 分，别混）。
pub(crate) async fn get_class_heatmap(
    pool: &SqlitePool,
    class_id: i32,
    subject: &str,
) -> anyhow::Result<ClassHeatmap> {
    #[derive(Debug, sqlx::FromRow)]
    struct KpRow {
        id: i32,
        name: String,
    }
    // 列：本班有掌握度记录的该科目知识点（父子都可能，但父通常不写行）
    let kps: Vec<KpRow> = sqlx::query_as::<_, KpRow>(
        "SELECT DISTINCT k.id, k.name
           FROM knowledge_points k
           JOIN kp_mastery m ON m.kp_id = k.id
           JOIN students s ON s.id = m.student_id
          WHERE k.subject = ? AND s.class_id = ?
          ORDER BY k.id",
    )
    .bind(subject)
    .bind(class_id)
    .fetch_all(pool)
    .await?;

    #[derive(Debug, sqlx::FromRow)]
    struct StuRow {
        id: i32,
        name: String,
        student_number: String,
    }
    let stus: Vec<StuRow> = sqlx::query_as::<_, StuRow>(
        // 学号是 TEXT：纯数字按数值序（先长度后字典序，1..9 < 10..13），混入非数字的排最后
        "SELECT id, name, student_number FROM students WHERE class_id = ?
          ORDER BY (student_number GLOB '*[^0-9]*'), LENGTH(student_number), student_number",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;

    #[derive(Debug, sqlx::FromRow)]
    struct MRow {
        student_id: i32,
        kp_id: i32,
        p_mastery: f64,
        attempts: i32,
    }
    let ms: Vec<MRow> = sqlx::query_as::<_, MRow>(
        "SELECT m.student_id, m.kp_id, m.p_mastery, m.attempts
           FROM kp_mastery m
           JOIN students s ON s.id = m.student_id
          WHERE s.class_id = ?",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;

    // 错因分布：按 (学生, kp) 聚合四值计数
    let cause_rows: Vec<(i32, i32, String, i64)> = sqlx::query_as(
        "SELECT w.student_id, w.kp_id, w.error_cause, COUNT(*)
           FROM wrong_questions w
           JOIN students s ON s.id = w.student_id
          WHERE s.class_id = ?
          GROUP BY w.student_id, w.kp_id, w.error_cause",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;

    let kp_index: std::collections::HashMap<i32, usize> = kps
        .iter()
        .enumerate()
        .map(|(i, k)| (k.id, i))
        .collect();
    let row_index: std::collections::HashMap<i32, usize> = stus
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id, i))
        .collect();

    let mut rows: Vec<HeatmapRow> = stus
        .into_iter()
        .map(|s| HeatmapRow {
            student_id: s.id,
            name: s.name,
            student_number: s.student_number,
            cells: vec![HeatmapCell::default(); kps.len()],
        })
        .collect();

    for m in ms {
        let (Some(&ci), Some(&ri)) = (kp_index.get(&m.kp_id), row_index.get(&m.student_id)) else {
            continue;
        };
        rows[ri].cells[ci] = HeatmapCell {
            p_mastery: Some(m.p_mastery.clamp(0.0, 1.0)),
            attempts: m.attempts.max(0),
            causes: None,
            is_systemic: false,
        };
    }

    let mut cause_map: std::collections::HashMap<(i32, i32), CauseCounts> =
        std::collections::HashMap::new();
    for (sid, kid, cause, cnt) in cause_rows {
        let entry = cause_map.entry((sid, kid)).or_default();
        match cause.as_str() {
            "concept" => entry.concept += cnt,
            "compute" => entry.compute += cnt,
            "read" => entry.read += cnt,
            "careless" => entry.careless += cnt,
            _ => {}
        }
    }
    for ((sid, kid), counts) in cause_map {
        let (Some(&ri), Some(&ci)) = (row_index.get(&sid), kp_index.get(&kid)) else {
            continue;
        };
        let cell = &mut rows[ri].cells[ci];
        let p = cell.p_mastery.unwrap_or(0.0);
        cell.causes = Some(counts.clone());
        cell.is_systemic = mistake::is_systemic(counts.concept.max(0) as usize, p);
    }

    Ok(ClassHeatmap {
        subject: subject.to_string(),
        kp_ids: kps.iter().map(|k| k.id).collect(),
        kp_names: kps.into_iter().map(|k| k.name).collect(),
        rows,
    })
}

// ─────────────────────────────────── 订正追踪 / 预警确认 ───────────────────────────────────

/// 订正追踪聚合：某班每次作业的订正进度（按作业日期倒序，最新在前）。
pub(crate) async fn correction_summary(
    pool: &SqlitePool,
    class_id: i32,
) -> anyhow::Result<Vec<CorrectionRow>> {
    let rows: Vec<CorrectionRow> = sqlx::query_as::<_, CorrectionRow>(
        "SELECT a.id AS assignment_id, a.date AS date, a.title AS title,
                COUNT(*) AS total,
                SUM(CASE WHEN sub.correction_status = '待订正' THEN 1 ELSE 0 END) AS pending,
                SUM(CASE WHEN sub.correction_status = '已订正' THEN 1 ELSE 0 END) AS done,
                SUM(CASE WHEN sub.correction_status = '二次订正' THEN 1 ELSE 0 END) AS re_correct
         FROM submissions sub
         JOIN assignments a ON a.id = sub.assignment_id
         WHERE a.class_id = ?
         GROUP BY a.id, a.date, a.title
         ORDER BY a.date DESC, a.id DESC",
    )
    .bind(class_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// 老师确认一条本机预警：Open → Acknowledged（圆点变绿但留痕）。
///
/// 归属闸：预警的学生班级必须属于当前教师，越权/不存在的 warning_id 一律拒绝。
/// 返回是否真的翻了状态（已经是 Acknowledged 再确认返回 false，不算错误）。
pub(crate) async fn ack_warning(
    pool: &SqlitePool,
    teacher_id: i32,
    warning_id: &str,
) -> anyhow::Result<bool> {
    let owner: Option<i32> = sqlx::query_scalar(
        "SELECT c.teacher_id FROM local_warnings lw
         JOIN students s ON s.id = lw.student_id
         JOIN classes c ON c.id = s.class_id
         WHERE lw.warning_id = ? LIMIT 1",
    )
    .bind(warning_id)
    .fetch_optional(pool)
    .await?;
    if owner != Some(teacher_id) {
        anyhow::bail!("预警不存在或不属于当前教师");
    }
    let res = sqlx::query(
        "UPDATE local_warnings SET status = 'Acknowledged' WHERE warning_id = ? AND status = 'Open'",
    )
    .bind(warning_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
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
