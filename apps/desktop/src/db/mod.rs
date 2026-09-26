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
    ensure_parent_dir(&database_url);

    let opts = SqliteConnectOptions::from_str(&database_url)?
        .create_if_missing(true)
        .foreign_keys(true);

    let pool = SqlitePoolOptions::new().connect_with(opts).await?;
    // 自动跑 ./migrations 下的迁移脚本（自带 IF NOT EXISTS，重复启动也无害）
    sqlx::migrate!("./migrations").run(&pool).await?;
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