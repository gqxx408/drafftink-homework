//! 数据库模块：建立 SQLite 连接池，并在启动时自动跑迁移(建表)。
//!
//! 大白话：程序一启动就连上 `./data/hw.db`（读环境变量 `DATABASE_URL`），
//! 然后按 `./migrations` 里文件名的先后顺序，把建表语句跑一遍。
//!
//! SQLite 就一个本地文件、随程序走，不用外起数据库服务；连 SQLite 时默认
//! 打开外键开关，保证 `ON DELETE CASCADE`（删老师→级联删班/学生/作业）真的生效。

pub mod models;
pub mod worker;

pub use models::*;

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};

/// 连接 SQLite，若表不存在则执行迁移建表。
///
/// 连接串通过环境变量 `DATABASE_URL` 配置；没配就用默认的本地库地址。
/// 默认：`sqlite://./data/hw.db`（放在运行目录的 data 下，跟 config.json 一块儿拷走）。
pub async fn init_db() -> Result<SqlitePool> {
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://./data/hw.db".to_string());
    init_db_at(&database_url).await
}

/// 在**指定路径**连库并跑迁移建表（阶段 0 抽出的 UI 无关门面 `init_db(path)` 用）。
///
/// `db_url` 可以是 `sqlite://...` 连接串，也可以是普通文件路径（两种都会自动建父目录）。
/// 返回连接池——调用方持有它，再传给 `commands::facade` 里的其它函数，保持门面无全局态、
/// 可并行测试。egui 端的 `init_db()`（读环境变量、无参）仍保留复用本函数。
pub async fn init_db_at(db_url: &str) -> Result<SqlitePool> {
    ensure_parent_dir(db_url);

    let opts = SqliteConnectOptions::from_str(db_url)?
        .create_if_missing(true)
        .foreign_keys(true);

    let pool = SqlitePoolOptions::new().connect_with(opts).await?;
    // 兼容历史库：旧版 CRLF 迁移文件与新版 LF 文件的 SHA384 不同，先做安全自愈
    reconcile_legacy_migration_checksums(&pool).await?;
    // 自动跑 ./migrations 下的迁移脚本（自带 IF NOT EXISTS，重复启动也无害）
    sqlx::migrate!("./migrations").run(&pool).await?;
    // 幂等补列：旧库可能没有 grade_level（SQLite 不支持 ADD COLUMN IF NOT EXISTS，
    // 故用 PRAGMA 判断后再 ALTER，重复执行/手动加过列都不会报错）。
    ensure_grade_level_column(&pool).await?;
    Ok(pool)
}

/// 从 `sqlite://` 连接串里取出库文件路径，确保其**父目录**存在。
///
/// 目录跟随连接串而不是写死 `./data`：exe 搬家、`DATABASE_URL` 指到别处、
/// 测试用临时目录时，都不会再把 data 目录建错地方（SQLite 不会自动建父目录）。
fn ensure_parent_dir(database_url: &str) {
    let path = database_url.trim_start_matches("sqlite://");
    if let Some(parent) = Path::new(path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
}

/// 幂等迁移：若 `submissions` 表尚无 `grade_level` 列，则补加一列。
///
/// SQLite 没有 `ALTER TABLE ... ADD COLUMN IF NOT EXISTS`，所以用 `PRAGMA
/// table_info` 先判断列是否存在，存在就跳过。无论启动多少次、或旧库被手动加过
/// 列，都不会报错（满足“幂等迁移”要求，且不会与 `./migrations` 重复执行冲突——
/// `init_db` 里本函数始终在 `sqlx::migrate!` 之后调用，列一旦存在即跳过）。
pub async fn ensure_grade_level_column(pool: &SqlitePool) -> Result<()> {
    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('submissions') WHERE name = 'grade_level'",
    )
    .fetch_one(pool)
    .await?;
    if exists == 0 {
        sqlx::query("ALTER TABLE submissions ADD COLUMN grade_level TEXT")
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// 刷新「仅换行符不同」的历史迁移校验和。
///
/// 背景（2026-12-24 覆盖安装闪退事故）：
/// - 旧库由 LF 版 `20260101000000_init.sql` 建表，`_sqlx_migrations` 存的是 LF 的 SHA384；
/// - Windows 检出 CRLF 文件构建出的 exe 编入的是 CRLF 的 SHA384；
/// - `sqlx::migrate!` 见到 checksum 不一致就报 `VersionMismatch`，桌面端 setup 直接
///   `exit(1)`；release 版带 `windows_subsystem = "windows"` 没有控制台，
///   老师看到的只是「双击闪一下就没了」。
///
/// 安全边界：只用当前迁移 SQL 的 LF / CRLF 两种变体重算 SHA384 与库里记录的旧值比对；
/// 命中才更新。若 SQL 内容真的改过，任何变体都不会命中，交回 sqlx 正常报错保护数据。
async fn reconcile_legacy_migration_checksums(pool: &SqlitePool) -> Result<()> {
    use sha2::{Digest, Sha384};
    use sqlx::Row;

    let table_exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_optional(pool)
    .await?;
    if table_exists.is_none() {
        return Ok(());
    }

    let migrator = sqlx::migrate!("./migrations");
    let applied: Vec<(i64, Vec<u8>)> = sqlx::query("SELECT version, checksum FROM _sqlx_migrations")
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|r| (r.get::<i64, _>("version"), r.get::<Vec<u8>, _>("checksum")))
        .collect();

    for (version, recorded) in applied {
        let Some(m) = migrator.migrations.iter().find(|m| m.version == version) else {
            continue; // 当前程序已移除该迁移，交给 sqlx 报 VersionMissing
        };
        if m.checksum.as_ref() == recorded.as_slice() {
            continue;
        }
        let lf = m.sql.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        let same_sql_different_eol = [lf.as_bytes(), crlf.as_bytes()]
            .iter()
            .any(|bytes| Sha384::digest(bytes).as_slice() == recorded.as_slice());
        if same_sql_different_eol {
            sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
                .bind(m.checksum.as_ref())
                .bind(version)
                .execute(pool)
                .await?;
            eprintln!("ℹ️ 迁移 {version} 历史校验和仅换行符不同，已刷新为当前构建口径");
        }
    }
    Ok(())
}

/// 连接 **hub.db**：P2P 同步层专用的第二本账。
///
/// 为什么不和 hw.db 共库：hw.db 是老师的教务本账（班级/学生/作业/成绩，按老师隔离），
/// hub.db 是 hub-core 的领域库（跨节点聚合档案、预警、预警规则、签名事件流水）。
/// 两者的表结构、迁移脚本、生命周期都不一样（hub-core 自带 migrator），
/// 混在一本库里迟早互相踩；分离后 hw.db 还能单独拷走/备份。
///
/// 连接串用 `HUB_DATABASE_URL` 覆盖，默认 `sqlite://./data/hub.db`。
pub async fn init_hub_db() -> Result<hub_core::store::SharedStore> {
    let url = std::env::var("HUB_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://./data/hub.db".to_string());
    ensure_parent_dir(&url);

    let opts = SqliteConnectOptions::from_str(&url)?
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await?;
    // hub-core 的迁移（users/students/warnings/warning_rules/signed_events/whiteboards…）
    hub_core::migrator().run(&pool).await?;
    Ok(Arc::new(hub_core::store::SqliteStore::new(pool)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn mem_pool() -> SqlitePool {
        // max_connections(1) 保证内存库在同一连接上持久化
        SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap()
    }

    /// `ensure_grade_level_column` 必须幂等：重复调用既报错也不重复加列。
    #[tokio::test]
    async fn test_ensure_grade_level_column_idempotent() {
        let pool = mem_pool().await;
        sqlx::query(
            "CREATE TABLE submissions (
                id INTEGER PRIMARY KEY,
                assignment_id INTEGER NOT NULL,
                student_id INTEGER NOT NULL,
                status TEXT NOT NULL DEFAULT '未录',
                score TEXT,
                correction_status TEXT NOT NULL DEFAULT '无需订正',
                wrong_questions TEXT,
                hub_synced INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        let col_count = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM pragma_table_info('submissions') WHERE name = 'grade_level'",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };

        // 第一次：加列
        ensure_grade_level_column(&pool).await.unwrap();
        assert_eq!(col_count().await, 1, "第一次应成功加 grade_level 列");

        // 第二次：幂等，不报错、不重复
        ensure_grade_level_column(&pool).await.unwrap();
        assert_eq!(
            col_count().await,
            1,
            "重复调用仍只有一列，证明幂等（未重复 ALTER）"
        );
    }

    /// 复现 2026-12-24 覆盖安装闪退：旧库记录 CRLF 版迁移 checksum，
    /// 当前构建是 LF 版，`init_db_at` 必须自愈成功而不是报 VersionMismatch。
    #[tokio::test]
    async fn test_init_db_at_heals_eol_only_checksum_mismatch() {
        use sha2::{Digest, Sha384};

        let dir = std::env::temp_dir().join(format!("hw-eol-{}", uuid::Uuid::new_v4()));
        let db_path = dir.join("hw.db");
        let url = format!("sqlite://{}", db_path.display());
        std::fs::create_dir_all(&dir).unwrap();

        // 先正常建库，再把前 4 条校验和改成 CRLF 口径，模拟旧版 CRLF 构建留下的库
        let opts = SqliteConnectOptions::from_str(&url)
            .unwrap()
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new().connect_with(opts).await.unwrap();
        let migrator = sqlx::migrate!("./migrations");
        migrator.run(&pool).await.unwrap();
        for m in migrator.migrations.iter().take(4) {
            let crlf = m.sql.replace("\r\n", "\n").replace('\n', "\r\n");
            sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
                .bind(Sha384::digest(crlf.as_bytes()).as_slice())
                .bind(m.version)
                .execute(&pool)
                .await
                .unwrap();
        }
        drop(pool);

        // 自愈前：直接跑 sqlx 迁移必然报 VersionMismatch
        let opts = SqliteConnectOptions::from_str(&url).unwrap();
        let raw = SqlitePoolOptions::new().connect_with(opts).await.unwrap();
        assert!(
            sqlx::migrate!("./migrations").run(&raw).await.is_err(),
            "CRLF/LF 冲突应触发 sqlx 的 VersionMismatch"
        );
        drop(raw);

        // 自愈后：init_db_at 成功，且所有校验和都与当前构建一致
        init_db_at(&url).await.unwrap();
        let pool = SqlitePoolOptions::new()
            .connect_with(SqliteConnectOptions::from_str(&url).unwrap())
            .await
            .unwrap();
        for m in migrator.migrations.iter() {
            let recorded: Vec<u8> =
                sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?")
                    .bind(m.version)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(recorded, m.checksum.as_ref(), "迁移 {} 校验和应已刷新", m.version);
        }
        drop(pool);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 自愈不能掩盖真正的 SQL 语义改动：非换行符差异的 checksum 必须原样保留。
    #[tokio::test]
    async fn test_reconcile_preserves_real_sql_changes() {
        let pool = mem_pool().await;
        sqlx::query(
            "CREATE TABLE _sqlx_migrations (
                version BIGINT PRIMARY KEY,
                description TEXT NOT NULL,
                installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                success BOOLEAN NOT NULL,
                checksum BLOB NOT NULL,
                execution_time BIGINT NOT NULL
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        let fake = vec![0xABu8; 48];
        let version = sqlx::migrate!("./migrations").migrations[0].version;
        sqlx::query(
            "INSERT INTO _sqlx_migrations
                (version, description, checksum, success, execution_time)
             VALUES (?, 'init', ?, 1, 0)",
        )
        .bind(version)
        .bind(&fake)
        .execute(&pool)
        .await
        .unwrap();

        reconcile_legacy_migration_checksums(&pool)
            .await
            .unwrap();
        let recorded: Vec<u8> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?")
                .bind(version)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(recorded, fake, "真实 SQL 差异不能被自愈覆盖");
    }
}