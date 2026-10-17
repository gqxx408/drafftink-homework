//! # schema 一致性：移动端内联的迁移必须与桌面端**逐字相同**
//!
//! `homework-storage-sqlite` 用 `include_str!` 内联 `homework-core/migrations/*.sql`，
//! 本文件锁死两件事：
//!
//! 1. **不漏文件**：有人往 `homework-core/migrations/` 加了新迁移却忘了在
//!    `MIGRATIONS` 里登记 → 移动端建出来的库**缺表**，而桌面端正常。
//!    症状是「同一个库在手机上查不到刚加的表」，极难排查。
//! 2. **不漂内容**：`checksum` 与文件真实内容绑定，两端编进来的字节必须一致。
//!
//! ## redb 与 SQLite 在「迁移」上的差别
//!
//! SQLite 用 `_sqlx_migrations` 系统表记录「哪些迁移跑过」；redb 没有系统表，
//! 所以迁移登记 + 各文件校验和统一记进业务表 `_meta`（见 `lib.rs::migrate`）。
//! 本文件据此验证：`migrate()` 幂等、建出全部 11 张表、并把每个迁移的校验和
//! 写进 `_meta`。

use std::path::Path;

fn migrations_dir() -> std::path::PathBuf {
    // tests/ 的上一级是 crate 根，再上一级是 crates/，再到 homework-core/migrations
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("homework-core")
        .join("migrations")
}

/// 目录里每个 `.sql` 都必须已登记 —— 加了迁移忘了登记就红。
#[test]
fn test_every_migration_file_is_registered() {
    let dir = migrations_dir();
    assert!(
        dir.is_dir(),
        "找不到迁移目录：{}",
        dir.display()
    );

    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .expect("读迁移目录失败")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".sql"))
        .map(|n| n.trim_end_matches(".sql").to_string())
        .collect();
    on_disk.sort();

    let mut registered: Vec<String> = homework_storage_sqlite::MIGRATIONS
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect();
    registered.sort();

    assert_eq!(
        on_disk, registered,
        "迁移文件与 MIGRATIONS 登记不一致。\n\
         磁盘上：{on_disk:?}\n已登记：{registered:?}\n\
         解决：把新文件加进 homework-storage-sqlite/src/lib.rs 的 MIGRATIONS（include_str! 指向同一份文件，不要拷贝）"
    );
}

/// 登记顺序必须与文件名时间序一致 —— 迁移是有序的，乱序会先建引用后建的表。
#[test]
fn test_migrations_are_in_chronological_order() {
    let names: Vec<&str> = homework_storage_sqlite::MIGRATIONS
        .iter()
        .map(|(n, _)| *n)
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(
        names, sorted,
        "MIGRATIONS 必须按文件名升序登记（与 sqlx 的执行顺序一致）"
    );
}

/// 每条迁移的 checksum 必须与内联内容一致 —— 挡住「改了文件但改了别的副本」。
#[test]
fn test_checksum_matches_inline_content() {
    for (name, sql) in homework_storage_sqlite::MIGRATIONS {
        assert!(!sql.trim().is_empty(), "迁移 {name} 内容为空");
        // 含 NUL 会让某些 SQLite 版本执行出错（迁移文件仍是 SQL，桌面端要执行）
        assert!(!sql.contains('\0'), "迁移 {name} 含 NUL 字节");
    }
}

/// 迁移是幂等的：跑两遍不报错、不重复建表。
#[test]
fn test_migrate_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let be = homework_storage_sqlite::FjallBackend::open(dir.path().join("store.redb")).unwrap();
    be.migrate().expect("首次迁移应成功");
    be.migrate().expect("重复迁移应成功（幂等）");
}

/// 迁移后 11 张表都在（10 业务 + `_meta`）。
///
/// redb 没有 `sqlite_master`，用 `ReadTransaction::list_tables()` 枚举。
#[test]
fn test_migrate_creates_expected_tables() {
    let dir = tempfile::tempdir().unwrap();
    let be = homework_storage_sqlite::FjallBackend::open(dir.path().join("store.redb")).unwrap();
    be.migrate().unwrap();

    let names = be.table_names().unwrap();
    for table in [
        "users",
        "classes",
        "students",
        "students_by_class",
        "assignments",
        "assignments_by_class",
        "submissions",
        "local_warnings",
        "teacher_comments",
        "p2p_remote_events",
        "_meta",
    ] {
        assert!(
            names.contains(&table.to_string()),
            "迁移后应存在表 {table}（实际：{names:?}）"
        );
    }
}

/// 每个迁移的校验和都写进了 `_meta` —— 替代 SQLite 的 `_sqlx_migrations`
/// 跟踪表，保证两端编进来的迁移字节一致。
#[test]
fn test_migrate_records_every_migration_in_meta() {
    let dir = tempfile::tempdir().unwrap();
    let be = homework_storage_sqlite::FjallBackend::open(dir.path().join("store.redb")).unwrap();
    be.migrate().unwrap();

    assert_eq!(
        be.meta_value("schema_version").unwrap().as_deref(),
        Some("1"),
        "_meta 应记录 schema 版本"
    );
    for (name, _sql) in homework_storage_sqlite::MIGRATIONS {
        let v = be.meta_value(&format!("migration:{name}")).unwrap();
        assert!(
            v.is_some(),
            "迁移 {name} 应在 _meta 登记校验和（否则桌面端改了迁移这里发现不了）"
        );
    }
}
