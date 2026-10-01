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
    Assignment, Class, ExamType, LocalWarning, Student, Submission, SubmissionDelta, User,
    XlsxImportReport,
};
use crate::db::worker::{
    add_assignment as worker_add_assignment, add_class as worker_add_class,
    aggregate_semester, delete_class as worker_delete_class, get_all_submissions,
    get_assignments, get_classes, get_students, import_students_from_bytes,
    login_user as worker_login, register_user as worker_register,
    save_submission as worker_save_submission,
    save_submissions_bulk as worker_save_submissions_bulk,
};
use crate::db;
use crate::hub;
use crate::p2p::peers::PeerStore;
use crate::p2p::sync::P2pSync;
use crate::report::semester_pdf::{AssignmentScoreRow, DimensionData, SemesterReport, resolve_cjk_font_path};
use crate::report::{build_report, compute_dimensions};
use anyhow::{Context, Result};
use sqlx::SqlitePool;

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
pub async fn add_assignment(
    pool: &SqlitePool,
    class_id: i32,
    date: &str,
    content: &str,
    exam_type: ExamType,
) -> Result<Assignment> {
    worker_add_assignment(pool, class_id, date, content, exam_type).await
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
pub async fn get_warnings(pool: &SqlitePool, class_id: i32) -> Result<Vec<LocalWarning>> {
    hub::evaluate_class_warnings(pool, class_id).await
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
/// 数据准备（`aggregate_semester` + `compute_dimensions` + `build_report`）与渲染
/// （`SemesterReport::render_class_pdf`）全在本 crate 内完成，egui / Tauri 共享同一份。
pub async fn export_pdf(pool: &SqlitePool, class_id: i32) -> Result<Vec<u8>> {
    let stats = aggregate_semester(pool, class_id).await?;
    if stats.is_empty() {
        anyhow::bail!("班级没有学生，无法导出 PDF");
    }
    let class_name: String = sqlx::query_scalar::<_, String>("SELECT name FROM classes WHERE id = ?")
        .bind(class_id)
        .fetch_optional(pool)
        .await?
        .unwrap_or_default();

    let assignments = get_assignments(pool, class_id).await?;
    let submissions = get_all_submissions(pool, class_id).await?;

    let reports: Vec<SemesterReport> = stats
        .iter()
        .map(|s| {
            // 6 维数据准备（纯函数，与 egui 端同一份实现）
            let dims = compute_dimensions(&stats, s.student_id)
                .unwrap_or_else(|| core::array::from_fn(|_| DimensionData::default()));
            // 该生每次作业的“成绩/等第/订正”明细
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
            build_report(s, dims, &class_name, rows)
        })
        .collect();

    let font = resolve_cjk_font_path()
        .context("找不到可用的中文字体（SourceHanSans-Regular.ttf 或系统 TTF）")?;
    SemesterReport::render_class_pdf(&reports, &font)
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
}
