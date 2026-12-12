//! C/S 服务端预警重算：成绩落到 PG 后，用**同一份判定源**重算本班预警。
//!
//! 与桌面版 `LocalWarningEngine::evaluate_via_decision` 走完全相同的链路：
//! `build_class_snapshot`（取数）→ `decide_class`（纯判定）→ repo upsert/acknowledge。
//! 差别只在仓储：服务端是 `PgSnapshotRepo`，桌面是 `SqlxSnapshotRepo`。
//! 判定逻辑零重复，两端口径不会漂移。
//!
//! 失败语义与本地 worker 一致：**预警重算失败不回滚成绩**——成绩是权威数据，
//! 预警是可重建的派生缓存；记 error 让运维看到，但老师的保存操作必须成功。

use homework_core::hub::sqlx_repo::{build_class_snapshot, window_days};
use homework_core::hub::{decide_class, Thresholds};
use homework_ports::clock::{Clock, SystemClock};
use homework_ports::snapshot::SnapshotRepository;
use sqlx::PgPool;

use crate::pg_warning_repo::PgSnapshotRepo;

/// 年级推断与桌面端同源（homework_core::p2p::sync 的 pub 函数）。
use homework_core::p2p::sync::grade_from_class_name;

/// 为本班重算预警。`subject=Some` 只算那一科；`None` 算全部学科（保存成绩时用）。
pub async fn recompute_class_warnings(
    pg: &PgPool,
    class_id: i32,
    subject: Option<&str>,
) -> anyhow::Result<usize> {
    let repo = PgSnapshotRepo::new(pg.clone());
    // 业务时区用默认东八区（与桌面版 SystemClock::default 一致，避免跨端窗口漂移）。
    let clock = SystemClock::default();
    let since = clock.days_ago(window_days());

    let snap = build_class_snapshot(&repo, class_id, subject, &since, "server").await?;
    if snap.class.name.is_empty() {
        return Ok(0); // 班级不存在 → 空快照，判定自然产出空决策
    }
    let grade = grade_from_class_name(&snap.class.name).unwrap_or(0);
    let decision = decide_class(&snap, Thresholds::default(), grade);

    let written = decision.upserts.len();
    for w in &decision.upserts {
        repo.upsert_warning(w).await?;
    }
    for id in &decision.acknowledge {
        repo.acknowledge_warning(id).await?;
    }
    Ok(written)
}
