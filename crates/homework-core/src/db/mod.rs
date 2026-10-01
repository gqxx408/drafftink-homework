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
}