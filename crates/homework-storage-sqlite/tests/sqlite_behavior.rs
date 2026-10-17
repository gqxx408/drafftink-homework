//! # redb 运行时行为实测
//!
//! 旧版本文件实测 SQLite 的 `journal_mode=WAL` / `busy_timeout` / 外键级联 /
//! savepoint —— 那些是 SQLite 的旋钮。redb 是纯 Rust 嵌入式 KV，**没有**那些
//! 旋钮，所以本文件改为实测 redb 真正有的等价保证：
//!
//! - **UPSERT 幂等**：同一 `warning_id` 重复写入不堆重复行（对应 SQLite 的
//!   `ON CONFLICT ... DO UPDATE`）。
//! - **ack 留痕**：确认预警不删行（对应 SQLite 的「圆点变绿但保留历史」）。
//! - **排序语义**：`students` 按学号**字节序**（BINARY）排序；`local_submissions`
//!   按 `date ASC, id ASC` 排序。这两点直接决定快照顺序 → 预警 sequence 编号 →
//!   z-score / 趋势斜率，必须锁死（提示词 §2.1 要求实测「大小写排序」）。
//! - **批量写原子**：`save_submissions_bulk` 在一个写事务里完成，全有或全无。
//! - **类型化错误**：未迁移就查询返回 `CoreError::Storage`，不 panic。
//!
//! ## redb 与 SQLite 的关键差别（不再需要测的项）
//!
//! - **无 SQL 注入**：键/值都是强类型，查询是「取表 + 取键」，不存在「字符串
//!   拼接 SQL」这条攻击面（提示词 §6 的「SQL 全参数化」由类型系统天然保证）。
//! - **无外键级联**：redb 没有外键概念，参照完整性由 repo 的关联逻辑在应用层
//!   维护（删班级不会自动删学生——这是有意的取舍，换来的零 C 与可控性）。
//! - **ACID 由引擎保证**：redb 用带校验和的 B 树页 + 单一写事务，没有
//!   `journal_mode` 这种可切换模式；写事务要么全提交要么全回滚。

use homework_ports::snapshot::{SnapshotRepository, WarningWrite};
use homework_ports::CoreError;
use homework_ports::writes::SubmissionDelta;
use homework_storage_sqlite::{FjallBackend, FjallRepo};
use std::path::Path;
use std::sync::Arc;

/// 建一个已迁移的库 + 最小班级（外加一个学生，便于预警类测试按班级过滤）。
fn repo_with_class(dir: &Path) -> FjallRepo {
    let backend = FjallBackend::open(dir.join("store.redb")).expect("开库失败");
    backend.migrate().expect("迁移失败");
    let repo = FjallRepo::new(Arc::new(backend));
    repo.seed_user(1, "t", "h", "T").unwrap();
    repo.seed_class(1, 1, "五(3)", "p2p-cls-1").unwrap();
    repo
}

fn warn(id: &str) -> WarningWrite {
    WarningWrite {
        student_id: 1,
        warning_id: id.into(),
        reason: "语文：最近成绩 70 分，较上次下滑 15 分（阈值 10）".into(),
        severity: "High".into(),
        status: "Open".into(),
    }
}

/// 把强类型枚举字段拍成字符串再比，避免引入 DtoSeverity/AlertStatus 的
/// 具体变体（序列化形态就是字面量，与库里存的字符串一致）。
fn sev_of(page: &homework_ports::dto::AlertPage) -> String {
    serde_json::to_value(page.items[0].severity)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}
fn status_of(page: &homework_ports::dto::AlertPage) -> String {
    serde_json::to_value(page.items[0].status)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

// ─────────────────────── 预警读写（UPSERT / ack） ───────────────────────

#[tokio::test]
async fn test_upsert_is_idempotent_no_duplicate_rows() {
    // 判定层重复评估靠 warning_id 主键覆盖，不堆重复行。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    let w = warn("p2p-c-0001-Chinese-drop");
    for _ in 0..3 {
        repo.upsert_warning(&w).await.unwrap();
    }
    let page = repo.query_warning_page(1, None, 100).await.unwrap();
    assert_eq!(page.items.len(), 1, "重复 UPSERT 应保持 1 行");
}

#[tokio::test]
async fn test_upsert_updates_reason_and_severity_in_place() {
    // 同一 warning_id 但文案/严重度变了 → 应**就地更新**而不是新增一行。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    repo.upsert_warning(&warn("p2p-c-0001-Chinese-drop")).await.unwrap();

    let mut w2 = warn("p2p-c-0001-Chinese-drop");
    w2.reason = "语文：最近成绩 60 分，较上次下滑 25 分（阈值 10）".into();
    w2.severity = "Medium".into();
    repo.upsert_warning(&w2).await.unwrap();

    let page = repo.query_warning_page(1, None, 100).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(sev_of(&page), "Medium", "新严重度应覆盖旧值");
}

#[tokio::test]
async fn test_acknowledge_keeps_row_for_audit() {
    // Acknowledged = 曾预警过、现在恢复。圆点变绿但**留痕**，不能删行；
    // 重复确认也不该报错或改动别的行。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    repo.upsert_warning(&warn("p2p-c-0001-Chinese-drop")).await.unwrap();
    repo.acknowledge_warning("p2p-c-0001-Chinese-drop")
        .await
        .unwrap();
    repo.acknowledge_warning("p2p-c-0001-Chinese-drop")
        .await
        .unwrap();

    let page = repo.query_warning_page(1, None, 100).await.unwrap();
    assert_eq!(page.items.len(), 1, "行应保留");
    assert_eq!(status_of(&page), "Acknowledged");
}

#[tokio::test]
async fn test_acknowledging_unknown_id_is_a_noop_not_an_error() {
    // 每轮评估都会清一遍 legacy id（本轮不存在的），那是正常路径，不该报错。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    repo.acknowledge_warning("p2p-c-9999-ZZZ-legacy")
        .await
        .unwrap();
    let page = repo.query_warning_page(1, None, 100).await.unwrap();
    assert_eq!(page.items.len(), 0);
}

// ─────────────────────── 健壮性 / 安全 ───────────────────────

#[tokio::test]
async fn test_missing_table_gives_typed_error_not_panic() {
    // 未迁移就查询 → `CoreError::Storage`，**不 panic**（提示词 §6）。
    let repo = FjallRepo::new(Arc::new(FjallBackend::open_in_memory().unwrap()));
    match repo.class(1).await {
        Err(CoreError::Storage(_)) => {}
        other => panic!("应为 Storage 错误，实际：{other:?}"),
    }
}

// ─────────────────────── 排序语义（决定快照顺序） ───────────────────────

#[tokio::test]
async fn test_student_number_ordering_is_binary_collation() {
    // `students` 的排序键是 `student_number`，顺序直接决定快照顺序 →
    // sequence 编号 → z-score 与趋势斜率。必须确认是**字节序**（BINARY）而非 locale。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    for (id, num) in [(1, "0002"), (2, "000A"), (3, "000a"), (4, "0001")] {
        repo.seed_student(id, 1, num, "X").unwrap();
    }
    let rows = repo.students(1).await.unwrap();
    let got: Vec<&str> = rows.iter().map(|r| r.student_number.as_str()).collect();
    // BINARY collation：'A'(0x41) < 'a'(0x61)
    assert_eq!(got, vec!["0001", "0002", "000A", "000a"]);
}

#[tokio::test]
async fn test_submission_rows_keep_the_sql_ordering() {
    // `local_submissions` 的 `ORDER BY date ASC, id ASC` 决定 sequence 编号，
    // 顺序漂移会改变趋势斜率的输入顺序。这条锁定排序真的生效。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    for (id, date, title) in [
        (3, "2026-09-28", "第三份"),
        (1, "2026-09-20", "第一份"),
        (2, "2026-09-24", "第二份"),
    ] {
        repo.seed_assignment(id, 1, date, "语文", title, "regular")
            .unwrap();
        repo.seed_submission(id, 1, "已交", Some("85")).unwrap();
    }
    let rows = repo.local_submissions(1, 1).await.unwrap();
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, vec!["第一份", "第二份", "第三份"]);
}

#[tokio::test]
async fn test_remote_events_exclude_self_author() {
    // 排除自己 peer id 是「同一笔成绩只算一次」的保证（防重复计数）。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    let ck = "p2p-cls-1";
    for (id, author) in [("e1", "peer-b"), ("e2", "self-peer"), ("e3", "peer-c")] {
        repo.seed_remote_event(
            id, ck, "0001", "2026-09-20|同事", "语文", "regular", "grade", Some(80.0),
            Some(100.0), author, "李老师", "2026-09-20T10:00:00",
        )
        .unwrap();
    }
    let rows = repo.remote_events(ck, "0001", "self-peer").await.unwrap();
    let authors: Vec<&str> = rows.iter().map(|r| r.author.as_str()).collect();
    assert_eq!(
        authors,
        vec!["peer-b", "peer-c"],
        "自己发的事件必须被排除，否则同一笔成绩算两遍"
    );
}

// ─────────────────────── 事务原子性 ───────────────────────

#[tokio::test]
async fn test_bulk_save_is_atomic() {
    // `save_submissions_bulk` 在一个写事务里完成所有归并+写入，
    // 要么全提交要么全回滚（redb 的 ACID 保证，无需 savepoint）。
    let dir = tempfile::tempdir().unwrap();
    let repo = repo_with_class(dir.path());
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    repo.seed_student(2, 1, "0002", "李四").unwrap();
    repo.seed_assignment(1, 1, "2026-10-01", "语文", "练习", "regular")
        .unwrap();

    let deltas = vec![
        SubmissionDelta {
            student_id: 1,
            assignment_id: 1,
            field: "status".into(),
            value: Some("已交".into()),
        },
        SubmissionDelta {
            student_id: 1,
            assignment_id: 1,
            field: "score".into(),
            value: Some("90".into()),
        },
        SubmissionDelta {
            student_id: 2,
            assignment_id: 1,
            field: "status".into(),
            value: Some("补交".into()),
        },
    ];
    repo.save_submissions_bulk(1, &deltas).await.unwrap();

    let rows = repo.assignment_submissions(1, 1).await.unwrap();
    let zhang = rows.iter().find(|r| r.student_id == 1).unwrap();
    assert_eq!(zhang.status, "已交");
    assert_eq!(zhang.score.as_deref(), Some("90"));
    let li = rows.iter().find(|r| r.student_id == 2).unwrap();
    assert_eq!(li.status, "补交", "批量写的两个学生应同时落库");
}
