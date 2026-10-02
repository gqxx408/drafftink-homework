//! # hw.db 滚动快照（兑现 README「建议定期备份」的承诺）
//!
//! 设计：
//! - **在线备份用 `VACUUM INTO`**：SQLite 内置语句，在连接上执行即产出一份紧凑、
//!   完整的单文件副本，不需要停机、不需要拷贝 WAL 三件套，也不用引入 rusqlite 的
//!   backup API。目标文件必须不存在，所以文件名带秒级时间戳。
//! - **每日一份**：启动时检查 + 桌面壳每小时定时器检查「今天是否已有快照」，
//!   没有才补一份（老师开一整天软件最多 1 份/天，关掉重开也不重复）。
//! - **滚动保留 N 份**：超过 [`KEEP_SNAPSHOTS`] 删最旧的（按文件名即时间序）。
//! - 备份是**尽力而为的后台动作**：任何失败都不该影响主流程，调用方只 log。
//!
//! 目录 `data/backups/`（相对 hw.db 所在目录），`.gitignore` 的 `**/data/` 已覆盖。

use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

/// 滚动保留的快照份数（一天一份 ≈ 最近两周，磁盘占用几十 MB 量级）。
pub const KEEP_SNAPSHOTS: usize = 14;

/// 今天的 `YYYYMMDD`（本地时区），用作快照文件名的日期段。
fn today_compact() -> String {
    chrono::Local::now().format("%Y%m%d").to_string()
}

/// `hw-20261002-143005.db` 风格的文件名（秒级时间戳，天然按名排序 = 按时间排序）。
fn snapshot_file_name(now: chrono::DateTime<chrono::Local>) -> String {
    format!("hw-{}.db", now.format("%Y%m%d-%H%M%S"))
}

/// 今天是否已有快照（目录里存在 `hw-{今天日期}-*.db`）。
pub fn snapshot_exists_today(dir: &Path) -> bool {
    let prefix = format!("hw-{}-", today_compact());
    std::fs::read_dir(dir)
        .map(|entries| {
            entries.flatten().any(|e| {
                e.file_name().to_string_lossy().starts_with(&prefix)
                    && e.file_name().to_string_lossy().ends_with(".db")
            })
        })
        .unwrap_or(false)
}

/// 立即做一次在线快照，返回快照文件路径。
///
/// `VACUUM INTO` 要求目标不存在；秒级时间戳撞名时追加 `-1/-2/…` 序号兜底。
pub async fn backup_now(pool: &SqlitePool, dir: &Path) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let base = snapshot_file_name(chrono::Local::now());
    let mut dest = dir.join(&base);
    let mut seq = 1;
    while dest.exists() {
        let stem = base.trim_end_matches(".db");
        dest = dir.join(format!("{stem}-{seq}.db"));
        seq += 1;
    }
    let dest_str = dest.to_string_lossy().to_string();
    // VACUUM INTO 是单条语句：在线执行，读出的是一致性强快照
    sqlx::query(&format!("VACUUM INTO '{}'", dest_str.replace('\'', "''")))
        .execute(pool)
        .await?;
    Ok(dest)
}

/// 滚动清理：只保留最新 `keep` 份 `*.db` 快照，删更旧的。返回删除的份数。
///
/// 按文件名降序（= 时间降序）排序后跳过前 `keep` 个。**只删 `hw-*.db` 前缀**，
/// 目录里万一有老师手动放的其他文件不动它。
pub fn prune_old(dir: &Path, keep: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut snaps: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string());
            name.map(|n| n.starts_with("hw-") && n.ends_with(".db"))
                .unwrap_or(false)
        })
        .collect();
    snaps.sort();
    snaps.reverse();
    let mut removed = 0;
    for old in snaps.into_iter().skip(keep) {
        if std::fs::remove_file(&old).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// 调度入口：今天没备份过才备份，随后滚动清理。今天已备份 → 返回 `None`。
pub async fn snapshot_if_due(pool: &SqlitePool, dir: &Path) -> Option<PathBuf> {
    if snapshot_exists_today(dir) {
        return None;
    }
    match backup_now(pool, dir).await {
        Ok(path) => {
            prune_old(dir, KEEP_SNAPSHOTS);
            Some(path)
        }
        // 备份失败不重试不报错——下次定时器/下次启动自然会再试
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn temp_pool() -> (sqlx::SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let url = dir.path().join("hw.db").to_string_lossy().to_string();
        let pool = crate::db::init_db_at(&url).await.unwrap();
        (pool, dir)
    }

    /// 快照链路：首备 → 同日不重复 → 数据变更后次日（模拟文件名）再备 → 内容可查 → 滚动清理。
    #[tokio::test]
    async fn test_snapshot_roundtrip_and_prune() {
        let (pool, dir) = temp_pool().await;
        let backups = dir.path().join("backups");

        // 首次：无快照 → 备份成功
        assert!(!snapshot_exists_today(&backups));
        let p1 = backup_now(&pool, &backups).await.unwrap();
        assert!(p1.exists());
        assert!(snapshot_exists_today(&backups), "当天已有快照");

        // 同日再调调度入口 → None（不重复备份）
        assert!(snapshot_if_due(&pool, &backups).await.is_none());

        // 快照内容可独立打开：students 空表存在（迁移已跑全）
        let snap = sqlx::SqlitePool::connect(&format!("sqlite://{}", p1.to_string_lossy()))
            .await
            .unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM students")
            .fetch_one(&snap)
            .await
            .unwrap();
        snap.close().await;
        assert_eq!(n, 0, "快照里的 students 应为空");

        // 滚动：伪造 12 份「旧快照」+ 真快照 1 份 = 13 份 → 保留 14 份全在
        for i in 0..12u32 {
            let f = backups.join(format!("hw-20260901-0000{i:02}.db"));
            std::fs::write(&f, b"stale").unwrap();
        }
        assert_eq!(prune_old(&backups, KEEP_SNAPSHOTS), 0, "13 < 14 份，不删");
        // 再伪造 3 份凑 16 份 → 删最旧 2 份
        for i in 0..3u32 {
            let f = backups.join(format!("hw-20260801-0000{i:02}.db"));
            std::fs::write(&f, b"stale").unwrap();
        }
        assert_eq!(prune_old(&backups, KEEP_SNAPSHOTS), 2, "16 - 14 = 2 份被清理");
        assert!(
            !backups.join("hw-20260801-000000.db").exists(),
            "最旧的应被删"
        );
        assert!(
            backups.join("hw-20260901-000000.db").exists(),
            "较新的保留"
        );
    }
}
