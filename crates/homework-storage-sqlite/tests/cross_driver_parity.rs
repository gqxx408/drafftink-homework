//! # 跨 driver 快照一致性（redb 侧）
//!
//! 桌面 `homework-core/tests/cross_driver_parity.rs` 用 sqlx 读同一份 `hw.db`
//! 造出快照并写成黄金 JSON；本文件用 **redb** 造**同一份**快照，
//! 与黄金文件**逐字节**比对。
//!
//! ## 为什么必须逐字节
//!
//! 快照是判定的**输入**。输入有任何细微差异（多一条/少一条成绩、
//! `sequence` 编号错位、排序不同），判定结果就会变，
//! 而且**静默**变：预警等级、圆点颜色、reason 文案都会不一样。
//! 提示词 §8 把这条列为「双端一致（最重要）」的照妖镜。
//!
//! ## 数据怎么对齐
//!
//! 旧实现用 rusqlite + 一段 `SEED_SQL`；现在 redb 没有 SQL，播种改用
//! `FjallRepo::seed_*` 原语，但**数据逐字相同**（见下面的 `seed` 函数，
//! 与桌面侧 `SEED_SQL` 的每一行一一对应）。改一边就等于换了个测试场景，
//! 比对失去意义——想加场景时两边一起改。
//!
//! ## 前提
//!
//! 桌面侧的测试必须**先跑过**（它负责写黄金文件）。跑法：
//!
//! ```bash
//! # 1) 桌面侧写黄金文件
//! cargo test -p homework-core --test cross_driver_parity
//! # 2) 移动侧比对
//! cd crates/homework-storage-sqlite && cargo test --test cross_driver_parity
//! ```
//!
//! 用 `scripts/verify-parity.sh` 可一次跑完两步。

use homework_ports::snapshot::{SnapshotRepository, StudentRow};
use std::path::PathBuf;

/// 黄金文件路径（与桌面侧**同一份**，通过 HOMEWORK_PARITY_DIR 显式对齐）。
fn golden_path() -> PathBuf {
    let dir = std::env::var("HOMEWORK_PARITY_DIR").map(PathBuf::from).unwrap_or_else(|_| {
        // crates/homework-storage-sqlite → 上三级是仓库根
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("target")
            .join("parity")
    });
    dir.join("snapshot.golden.json")
}

const SINCE: &str = "2026-09-19";
const PEER_ID: &str = "self-peer";
const CLASS_ID: i32 = 1;

/// 与桌面侧 `SEED_SQL` **逐行对应**的数据集（redb 用 seed 原语，不用 SQL）。
///
/// ⚠️ 这份数据与桌面侧必须一致。改一边就等于换了个测试场景，比对失去意义。
fn seed(repo: &homework_storage_sqlite::FjallRepo) {
    repo.seed_user(1, "t", "h", "T").unwrap();
    repo.seed_class(1, 1, "五(3)", "p2p-cls-1").unwrap();
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    repo.seed_student(2, 1, "0002", "李四").unwrap();
    repo.seed_student(3, 1, "0003", "王五").unwrap();
    repo.seed_assignment(10, 1, "2026-09-25", "语文", "语文一", "regular")
        .unwrap();
    repo.seed_assignment(11, 1, "2026-09-30", "语文", "语文二", "regular")
        .unwrap();
    repo.seed_assignment(12, 1, "2026-09-25", "数学", "数学一", "mock")
        .unwrap();
    repo.seed_assignment(13, 1, "2026-09-30", "数学", "数学二", "regular")
        .unwrap();
    repo.seed_assignment(14, 1, "2026-09-26", "英语", "英语一", "regular")
        .unwrap();
    repo.seed_assignment(15, 1, "2026-09-29", "英语", "英语二", "regular")
        .unwrap();
    repo.seed_submission(10, 1, "已交", Some("85")).unwrap();
    repo.seed_submission(11, 1, "已交", Some("70")).unwrap();
    repo.seed_submission(12, 2, "已交", Some("72")).unwrap();
    repo.seed_submission(13, 2, "已交", Some("85")).unwrap();
    repo.seed_submission(14, 3, "未交", None).unwrap();
    repo.seed_submission(15, 3, "未交", None).unwrap();
    repo.seed_remote_event(
        "e-1",
        "p2p-cls-1",
        "0001",
        "2026-09-20|同事补录",
        "语文",
        "regular",
        "grade",
        Some(95.0),
        Some(100.0),
        "peer-b",
        "李老师",
        "2026-09-20T10:00:00",
    )
    .unwrap();
    repo.seed_remote_event(
        "e-2",
        "p2p-cls-1",
        "0001",
        "2026-09-25|语文一",
        "语文",
        "regular",
        "grade",
        Some(60.0),
        Some(100.0),
        "peer-b",
        "李老师",
        "2026-09-25T10:00:00",
    )
    .unwrap();
    repo.seed_remote_event(
        "e-3",
        "p2p-cls-1",
        "0002",
        "2026-09-22|同事的数学",
        "数学",
        "regular",
        "grade",
        Some(50.0),
        Some(100.0),
        "peer-c",
        "王老师",
        "2026-09-22T10:00:00",
    )
    .unwrap();
    repo.seed_remote_event(
        "e-4",
        "p2p-cls-1",
        "0003",
        "2026-09-23|同事记的缺交",
        "英语",
        "regular",
        "missing",
        None,
        None,
        "peer-c",
        "王老师",
        "2026-09-23T10:00:00",
    )
    .unwrap();
}

#[tokio::test]
async fn test_redb_snapshot_matches_sqlx_golden() {
    let golden_file = golden_path();
    assert!(
        golden_file.exists(),
        "找不到黄金文件：{}\n\
         请先跑桌面侧（它负责写）：\n  \
         cargo test -p homework-core --test cross_driver_parity\n\
         或一次跑完：bash scripts/verify-parity.sh",
        golden_file.display()
    );

    // ── redb 侧：建库 + 播种 + 造快照 ──
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.redb");
    let backend = homework_storage_sqlite::FjallBackend::open(path).unwrap();
    backend.migrate().unwrap();
    let repo = homework_storage_sqlite::FjallRepo::new(std::sync::Arc::new(backend));
    seed(&repo);

    // 手动按与桌面侧相同的步骤读（sqlx 侧的 build_class_snapshot 在 core crate 内，
    // 这里复刻它的读序列，然后交给**同一个** domain 合并函数）
    let class = repo.class(CLASS_ID).await.unwrap().expect("班级应存在");
    let class_key = homework_domain::merge::class_key_of(class.id, &class.name, &class.class_uid);
    let subject_raws = repo.subject_raws(CLASS_ID).await.unwrap();
    let roster: Vec<StudentRow> = repo.students(CLASS_ID).await.unwrap();

    let mut per_student = Vec::new();
    for stu in &roster {
        let local = repo.local_submissions(CLASS_ID, stu.id).await.unwrap();
        let remote = repo
            .remote_events(&class_key, &stu.student_number, PEER_ID)
            .await
            .unwrap();
        per_student.push((local, remote));
    }

    // 合并走**同一个** domain 函数 —— 这正是「判定源唯一」的体现
    let snap = homework_domain::merge::build_snapshot(
        class, class_key, None, &subject_raws, &roster, &per_student, SINCE,
    );

    let mine = serde_json::to_string(&snap).unwrap();
    let golden = std::fs::read_to_string(&golden_file).unwrap();

    if mine == golden {
        return; // 一致
    }

    // 不一致时给出**可定位**的差异，而不是让用户对着一大坨 JSON 猜
    let g: serde_json::Value = serde_json::from_str(&golden).unwrap();
    let m: serde_json::Value = serde_json::from_str(&mine).unwrap();
    let diffs = diff_paths(&g, &m).join("\n");
    let first_diff = diffs.lines().next().unwrap_or("").to_string();
    panic!(
        "跨 driver 快照不一致（sqlx vs redb）——双端会算出不同预警！\n\
         黄金文件：{}\n\
         首个差异：{first_diff}\n\
         全部差异：\n{diffs}",
        golden_file.display(),
    );
}

/// 递归找出两个 JSON 值不同的地方（最多列 12 条，够定位且不刷屏）。
fn diff_paths(a: &serde_json::Value, b: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    walk("", a, b, &mut out);
    out.truncate(12);
    if out.is_empty() {
        out.push("  （结构相同但字节不同——检查浮点格式或键序）".into());
    }
    out
}

fn walk(path: &str, a: &serde_json::Value, b: &serde_json::Value, out: &mut Vec<String>) {
    match (a, b) {
        (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let pa = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(va), Some(vb)) => walk(&pa, va, vb, out),
                    (Some(va), None) => out.push(format!("  {pa}: 仅 sqlx 有 {va}")),
                    (None, Some(_)) => out.push(format!("  {pa}: 仅 redb 有")),
                    (None, None) => {}
                }
            }
        }
        (serde_json::Value::Array(x), serde_json::Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("  {path}: 数组长度 sqlx={} redb={}", x.len(), y.len()));
            }
            for (i, (va, vb)) in x.iter().zip(y).enumerate() {
                walk(&format!("{path}[{i}]"), va, vb, out);
            }
        }
        (x, y) if x != y => out.push(format!("  {path}: sqlx={x} redb={y}")),
        _ => {}
    }
}

/// 本侧的快照必须与黄金文件**结构一致**才算通过；
/// 另单独断言几条关键语义，让失败原因更直接。
#[tokio::test]
async fn test_local_snapshot_semantics_are_sane() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.redb");
    let backend = homework_storage_sqlite::FjallBackend::open(path).unwrap();
    backend.migrate().unwrap();
    let repo = homework_storage_sqlite::FjallRepo::new(std::sync::Arc::new(backend));
    seed(&repo);

    let class = repo.class(CLASS_ID).await.unwrap().unwrap();
    let class_key = homework_domain::merge::class_key_of(class.id, &class.name, &class.class_uid);
    let roster = repo.students(CLASS_ID).await.unwrap();
    let mut per_student = Vec::new();
    for stu in &roster {
        per_student.push((
            repo.local_submissions(CLASS_ID, stu.id).await.unwrap(),
            repo.remote_events(&class_key, &stu.student_number, PEER_ID)
                .await
                .unwrap(),
        ));
    }
    let snap = homework_domain::merge::build_snapshot(
        class,
        class_key,
        None,
        &repo.subject_raws(CLASS_ID).await.unwrap(),
        &roster,
        &per_student,
        SINCE,
    );

    assert_eq!(snap.subjects, vec!["Chinese", "Math", "English"]);
    let zhang = &snap.students[0];
    let zh = zhang
        .by_subject
        .iter()
        .find(|b| b.subject_key == "Chinese")
        .unwrap();
    assert_eq!(zh.records.len(), 3, "同键远端应去重（#83）");
    assert_eq!(
        zhang
            .by_subject
            .iter()
            .find(|b| b.subject_key == "Math")
            .unwrap()
            .records
            .len(),
        0,
        "语文成绩不该进数学桶"
    );
    let wang = &snap.students[2];
    assert_eq!(
        wang.by_subject
            .iter()
            .find(|b| b.subject_key == "English")
            .unwrap()
            .missing_in_window,
        3,
        "2 本机 + 1 远端"
    );
}
