//! # 跨 driver 快照一致性：sqlx 与 rusqlite 读**同一份 hw.db** 必须给出同一份快照
//!
//! ## 为什么用「黄金文件」而不是把两个 driver 塞进一个测试
//!
//! 桌面 sqlx 链 `libsqlite3-sys 0.26`，移动 rusqlite（bundled）链 `0.30`，
//! 两者都要链接原生符号 `sqlite3`，**同一二进制里不能共存**
//! （所以 `homework-storage-sqlite` 被排除出 workspace，见根 `Cargo.toml`）。
//! 于是「两个 driver 跑同一个进程」在物质上就不可能，只能换个验证方式：
//!
//! ```text
//!   1. 本文件（sqlx 侧）：造库 + 播种 → 造快照 → 写黄金 JSON 到 target/
//!   2. homework-storage-sqlite/tests（rusqlite 侧）：读同一个库
//!      → 造快照 → 与黄金 JSON 逐字节比对
//! ```
//!
//! 任何一边的查询（`WHERE` / `ORDER BY` / 类型转换）改动都会让比对失败。
//!
//! ## 为什么值得这么麻烦
//!
//! 提示词 §8：「**双端一致（最重要）** …… 这是"双判定源"是否复发的照妖镜」。
//! 快照是判定的**输入**——输入不同，判定必然不同，而且漂移会静默发生：
//! 排序少一个 `ORDER BY`、类型转换差一点，预警等级就变了。
//! 在写任何 FFI 代码之前先把这层锁死，是整个 S1 阶段的核心价值。

use homework_ports::snapshot::ClassSnapshot;
use sqlx::SqlitePool;
use std::path::PathBuf;

/// 黄金文件路径：两个 crate 的测试都读它。
///
/// ⚠️ 必须落在 **workspace 共享的 target/** 下，不能放各自的 target/
/// （两个 crate 被 workspace 排除关系隔离，target 目录不同）。
/// 顺序：`HOMEWORK_PARITY_DIR` 环境变量（CI 可指定）→ workspace target → 临时目录。
pub fn golden_dir() -> PathBuf {
    if let Ok(d) = std::env::var("HOMEWORK_PARITY_DIR") {
        return PathBuf::from(d);
    }
    // crates/homework-core/tests → 上三级是仓库根
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..");
    let d = root.join("target").join("parity");
    std::fs::create_dir_all(&d).expect("建 parity 目录失败");
    d
}

pub fn golden_path() -> PathBuf {
    golden_dir().join("snapshot.golden.json")
}

/// 播种用的确定性数据集（rusqlite 侧必须用**逐字相同**的 SQL 与数据）。
///
/// 日期固定在 2026-09-20 ~ 2026-09-30，配合 `since = 2026-09-19` 全部落在窗口内。
pub const SEED_SQL: &str = r#"
INSERT INTO users (id, username, password_hash, display_name, created_at)
VALUES (1, 't', 'h', 'T', '2026-01-01T00:00:00Z');
INSERT INTO classes (id, teacher_id, name, class_uid) VALUES (1, 1, '五(3)', 'p2p-cls-1');
INSERT INTO students (id, class_id, name, student_number) VALUES (1, 1, '张三', '0001');
INSERT INTO students (id, class_id, name, student_number) VALUES (2, 1, '李四', '0002');
INSERT INTO students (id, class_id, name, student_number) VALUES (3, 1, '王五', '0003');
INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (10, 1, '2026-09-25', '语文', '语文一', 'regular');
INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (11, 1, '2026-09-30', '语文', '语文二', 'regular');
INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (12, 1, '2026-09-25', '数学', '数学一', 'mock');
INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (13, 1, '2026-09-30', '数学', '数学二', 'regular');
INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (14, 1, '2026-09-26', '英语', '英语一', 'regular');
INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES (15, 1, '2026-09-29', '英语', '英语二', 'regular');
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (10, 1, '已交', '85');
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (11, 1, '已交', '70');
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (12, 2, '已交', '72');
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (13, 2, '已交', '85');
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (14, 3, '未交', NULL);
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES (15, 3, '未交', NULL);
INSERT INTO p2p_remote_events
  (event_id, class_key, student_number, assignment_id, subject, work_type, kind, score, max_score, author, teacher_name, occurred_at)
VALUES
  ('e-1', 'p2p-cls-1', '0001', '2026-09-20|同事补录', '语文', 'regular', 'grade', 95.0, 100.0, 'peer-b', '李老师', '2026-09-20T10:00:00'),
  ('e-2', 'p2p-cls-1', '0001', '2026-09-25|语文一', '语文', 'regular', 'grade', 60.0, 100.0, 'peer-b', '李老师', '2026-09-25T10:00:00'),
  ('e-3', 'p2p-cls-1', '0002', '2026-09-22|同事的数学', '数学', 'regular', 'grade', 50.0, 100.0, 'peer-c', '王老师', '2026-09-22T10:00:00'),
  ('e-4', 'p2p-cls-1', '0003', '2026-09-23|同事记的缺交', '英语', 'regular', 'missing', NULL, NULL, 'peer-c', '王老师', '2026-09-23T10:00:00');
"#;

pub const SINCE: &str = "2026-09-19";
pub const PEER_ID: &str = "self-peer";
pub const CLASS_ID: i32 = 1;

/// 造库 + 播种，返回连接池。
pub async fn seeded_pool() -> (tempfile::TempDir, SqlitePool) {
    let dir = tempfile::tempdir().expect("建临时目录失败");
    let url = dir.path().join("hw.db").to_string_lossy().to_string();
    let pool = homework_core::db::init_db_at(&url).await.expect("建库失败");
    for stmt in SEED_SQL.split(';') {
        let s = stmt.trim();
        if s.is_empty() {
            continue;
        }
        sqlx::query(s)
            .execute(&pool)
            .await
            .unwrap_or_else(|e| panic!("播种失败：{s}\n{e}"));
    }
    (dir, pool)
}

/// 快照 → 稳定 JSON。
///
/// 用 `serde_json::to_string`（紧凑、无键序问题因为字段是 struct 而非 map）。
pub fn snapshot_json(snap: &ClassSnapshot) -> String {
    serde_json::to_string(snap).expect("快照序列化失败")
}

/// 桌面侧（sqlx）：造快照并写黄金文件。
#[tokio::test]
async fn test_sqlx_snapshot_is_written_as_golden() {
    let (_dir, pool) = seeded_pool().await;
    let repo = homework_core::hub::sqlx_repo::SqlxSnapshotRepo::new(pool.clone());
    let snap = homework_core::hub::sqlx_repo::build_class_snapshot(
        &repo, CLASS_ID, None, SINCE, PEER_ID,
    )
    .await
    .expect("造快照失败");

    let json = snapshot_json(&snap);

    // 前置断言：快照非空且含多科（否则黄金文件没意义）
    assert_eq!(snap.subjects, vec!["Chinese", "Math", "English"]);
    assert_eq!(snap.students.len(), 3);
    assert_eq!(snap.class_key, "p2p-cls-1");

    // 锁定几条关键语义（这些正是历史上出过 bug 的地方）
    let zhang = &snap.students[0];
    let chinese = zhang
        .by_subject
        .iter()
        .find(|b| b.subject_key == "Chinese")
        .unwrap();
    // 本机 2 条 + 异键远端 1 条 = 3；同键远端（e-2，键= 2026-09-25|语文一）被去重
    assert_eq!(
        chinese.records.len(),
        3,
        "同键远端事件应被去重（#83），实际记录：{:?}",
        chinese.records.iter().map(|r| &r.date).collect::<Vec<_>>()
    );
    // sequence 按日期升序
    let seqs: Vec<usize> = chinese.records.iter().map(|r| r.sequence).collect();
    assert_eq!(seqs, vec![1, 2, 3]);
    let dates: Vec<&str> = chinese.records.iter().map(|r| r.date.as_str()).collect();
    assert_eq!(dates, vec!["2026-09-20", "2026-09-25", "2026-09-30"]);

    // 数学桶不该有语文的成绩（#82 漏网 bug 的回归锁）
    let math = zhang
        .by_subject
        .iter()
        .find(|b| b.subject_key == "Math")
        .unwrap();
    assert_eq!(math.records.len(), 0, "语文成绩不该跑进数学桶");

    // 王五：英语本机缺交 2 次 + 远端 missing 1 次 = 3
    let wang = &snap.students[2];
    let en = wang
        .by_subject
        .iter()
        .find(|b| b.subject_key == "English")
        .unwrap();
    assert_eq!(en.missing_in_window, 3, "2 本机 + 1 远端");

    // 快照必须可重复生成（逐字节稳定是跨 driver 比对的前提）
    let repo2 = homework_core::hub::sqlx_repo::SqlxSnapshotRepo::new(pool.clone());
    let snap2 = homework_core::hub::sqlx_repo::build_class_snapshot(
        &repo2, CLASS_ID, None, SINCE, PEER_ID,
    )
    .await
    .unwrap();
    assert_eq!(json, snapshot_json(&snap2), "同输入两次快照必须逐字节相同");

    std::fs::write(golden_path(), &json).expect("写黄金文件失败");
    assert!(
        golden_path().exists(),
        "黄金文件应已写入：{}",
        golden_path().display()
    );
}

/// 桌面侧自己也必须能读回黄金文件并复现（防止黄金文件被手改后无人发现）。
#[tokio::test]
async fn test_golden_file_is_reproducible() {
    let (_dir, pool) = seeded_pool().await;
    let repo = homework_core::hub::sqlx_repo::SqlxSnapshotRepo::new(pool);
    let snap = homework_core::hub::sqlx_repo::build_class_snapshot(
        &repo, CLASS_ID, None, SINCE, PEER_ID,
    )
    .await
    .unwrap();
    let json = snapshot_json(&snap);

    if golden_path().exists() {
        let golden = std::fs::read_to_string(golden_path()).unwrap();
        assert_eq!(
            json, golden,
            "sqlx 侧输出与黄金文件不一致——\
             若这是**预期的**行为变更，请同时更新 homework-storage-sqlite 侧的黄金比对"
        );
    } else {
        // 首次运行（并行测试时另一个用例还没写）：写一份让rusqlite 侧能用
        std::fs::write(golden_path(), &json).unwrap();
    }
}
