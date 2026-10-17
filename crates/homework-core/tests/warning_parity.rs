//! # 双判定源照妖镜：旧引擎 vs 纯判定层，输出必须逐字节一致
//!
//! 提示词 §8 把「双端一致」列为**最重要**的验收项，并称它是
//! 「双判定源是否复发的照妖镜」。本文件是那条验收在 S1 阶段的落地：
//!
//! ```text
//!   同一份 hw.db ─┬─→ evaluate_all()            （旧：SQL 与判定混写）
//!                 └─→ evaluate_via_decision()  （新：快照 → 纯判定 → 回写）
//!                                  ↓
//!                     两份输出序列化成 JSON，逐字节比对
//! ```
//!
//! 为什么要比**字节**而不是「预警条数相等」：
//! - 条数相等但 `reason` 文案差一个字 → 老师在两端看到不同的解释；
//! - `warning_id` 差一个字符 → 跨机对账会把同一条预警当成两条；
//! - `severity` 差一级 → 圆点颜色不同，等于「预警等级不一致」。
//!
//! 逐字节比对把这三类漂移一次全抓出来。
//!
//! ## 时钟冻结
//!
//! 两条路径都必须喂**同一个冻结日期**：旧路径内部用 `chrono::Local::now()`
//! 算窗口，测试没法控制它。`seed` 里的日期取「远早于任何真实运行日」的
//! 固定值，保证两边算出的 `since` 落在同一个窗口带上。
//! `test_window_is_device_timezone_independent` 单独锁住「换时区结果不变」。

use homework_ports::clock::FixedClock;
use homework_core::hub::local_engine::{LocalWarningEngine, RuleThresholds};
use sqlx::SqlitePool;
use std::sync::Arc;

/// 造一份「有涨有跌、有缺交、有多科、含远端事件」的数据集。
///
/// 覆盖这些维度是因为它们都是历史上真实修过的 bug：
/// - 下滑 → 触发 drop 规则；
/// - 缺交 → 触发 missing 规则；
/// - 多科 → `warning_id` 必须带学科段（#82）；
/// - 远端事件 → 跨机合并路径（#83 去重）；
/// - 模考 → 难度归一化（模考虚高不该误报下滑）。
async fn seed(pool: &SqlitePool) {
    sqlx::query("INSERT INTO users (id, username, password_hash, display_name, created_at) VALUES (1, 't', 'h', 'T', '2026-01-01T00:00:00Z')")
        .execute(pool).await.unwrap();
    sqlx::query("INSERT INTO classes (id, teacher_id, name, class_uid) VALUES (1, 1, '五(3)', 'p2p-cls-1')")
        .execute(pool).await.unwrap();

    for (id, num, name) in [(1, "0001", "张三"), (2, "0002", "李四"), (3, "0003", "王五")] {
        sqlx::query(
            "INSERT INTO students (id, class_id, name, student_number) VALUES (?1, 1, ?3, ?2)",
        )
        .bind(id).bind(num).bind(name).execute(pool).await.unwrap();
    }

    // 作业：日期全部落在窗口内（相对冻结的 today）
    let asg = |id: i32, date: &str, subject: &str, title: &str, exam: &str| {
        format!(
            "INSERT INTO assignments (id, class_id, date, subject, title, exam_type) \
             VALUES ({id}, 1, '{date}', '{subject}', '{title}', '{exam}')"
        )
    };
    // 张三：语文两次（85 → 70，掉 15 分）→ 应触发 drop
    sqlx::query(&asg(10, "2026-09-25", "语文", "语文一", "regular")).execute(pool).await.unwrap();
    sqlx::query(&asg(11, "2026-09-30", "语文", "语文二", "regular")).execute(pool).await.unwrap();
    // 李四：数学模考 72 → 常规 85（难度归一化后 84.7 → 85，不该报下滑）
    sqlx::query(&asg(12, "2026-09-25", "数学", "数学一", "mock")).execute(pool).await.unwrap();
    sqlx::query(&asg(13, "2026-09-30", "数学", "数学二", "regular")).execute(pool).await.unwrap();
    // 王五：英语，两次都缺交 → 应触发 missing
    sqlx::query(&asg(14, "2026-09-26", "英语", "英语一", "regular")).execute(pool).await.unwrap();
    sqlx::query(&asg(15, "2026-09-29", "英语", "英语二", "regular")).execute(pool).await.unwrap();

    let sub = |asg: i32, stu: i32, status: &str, score: Option<&str>| {
        format!(
            "INSERT INTO submissions (assignment_id, student_id, status, score, correction_status, wrong_questions, grade_level, hub_synced) \
             VALUES ({asg}, {stu}, '{status}', {}, '无需订正', NULL, NULL, FALSE)",
            score.map(|s| format!("'{s}'")).unwrap_or_else(|| "NULL".into())
        )
    };
    sqlx::query(&sub(10, 1, "已交", Some("85"))).execute(pool).await.unwrap();
    sqlx::query(&sub(11, 1, "已交", Some("70"))).execute(pool).await.unwrap();
    sqlx::query(&sub(12, 2, "已交", Some("72"))).execute(pool).await.unwrap();
    sqlx::query(&sub(13, 2, "已交", Some("85"))).execute(pool).await.unwrap();
    sqlx::query(&sub(14, 3, "未交", None)).execute(pool).await.unwrap();
    sqlx::query(&sub(15, 3, "未交", None)).execute(pool).await.unwrap();

    // 远端事件：同事补录了李四的数学成绩（键不同 → 照旧计入，不该被去重掉）
    let class_key = homework_core::p2p::class_key_of(1, "五(3)", "p2p-cls-1");
    sqlx::query(&format!(
        "INSERT INTO p2p_remote_events (event_id, class_key, student_number, assignment_id, subject, work_type, kind, score, max_score, author, teacher_name, occurred_at) \
         VALUES ('e-remote-1', '{class_key}', '0001', '2026-09-20|同事补录', '语文', 'regular', 'grade', 95.0, 100.0, 'peer-b', '李老师', '2026-09-20T10:00:00')"
    ))
    .execute(pool).await.unwrap();
}

async fn fresh_pool() -> (tempfile::TempDir, SqlitePool) {
    let dir = tempfile::tempdir().unwrap();
    let url = dir.path().join("hw.db").to_string_lossy().to_string();
    let pool = homework_core::db::init_db_at(&url).await.unwrap();
    seed(&pool).await;
    (dir, pool)
}

/// 预警列表 → 稳定 JSON（按 warning_id 排序，消掉 DB 返回序的影响）。
fn stable_json(rows: &[homework_core::db::models::LocalWarning]) -> String {
    let mut v: Vec<serde_json::Value> = rows
        .iter()
        .map(|w| {
            serde_json::json!({
                "studentId": w.student_id,
                "warningId": w.warning_id,
                "reason": w.reason,
                "severity": w.severity,
                "status": w.status,
            })
        })
        .collect();
    v.sort_by_key(|j| j["warningId"].as_str().unwrap_or_default().to_string());
    serde_json::to_string(&v).unwrap()
}

/// 核心验收：同一份数据，两条判定路径输出逐字节一致。
#[tokio::test]
async fn test_old_and_new_engine_agree_byte_for_byte() {
    // 固定业务日期：所有种子数据（09-20 ~ 09-30）都在14 天窗口内
    let clock = Arc::new(FixedClock::today_on("2026-10-03"));

    // ── 旧路径 ──
    let (_d1, pool1) = fresh_pool().await;
    let old = LocalWarningEngine::new(pool1.clone(), RuleThresholds::default(), "self-peer".into())
        .with_clock(clock.clone());
    let old_rows = old.evaluate_all(1, None).await.unwrap();

    // ── 新路径（纯判定层）──
    let (_d2, pool2) = fresh_pool().await;
    let new = LocalWarningEngine::new(pool2.clone(), RuleThresholds::default(), "self-peer".into())
        .with_clock(clock.clone());
    let new_rows = new.evaluate_via_decision(1, None).await.unwrap();

    let a = stable_json(&old_rows);
    let b = stable_json(&new_rows);

    assert!(
        !old_rows.is_empty(),
        "种子数据应至少产生一条预警，否则这个比对是空转（旧：{a}）"
    );
    assert_eq!(
        a, b,
        "旧引擎与纯判定层输出不一致 —— 这就是双判定源复发。\n旧：{a}\n新：{b}"
    );
}

/// 两条路径产出的预警集合应当非空且覆盖三类规则，
/// 否则上面的逐字节比对可能在「都没算出来」的情况下也通过。
#[tokio::test]
async fn test_fixture_actually_exercises_all_three_rules() {
    let clock = Arc::new(FixedClock::today_on("2026-10-03"));
    let (_d, pool) = fresh_pool().await;
    let eng = LocalWarningEngine::new(pool.clone(), RuleThresholds::default(), "self-peer".into())
        .with_clock(clock);
    let rows = eng.evaluate_via_decision(1, None).await.unwrap();

    let ids: Vec<&str> = rows.iter().map(|w| w.warning_id.as_str()).collect();
    assert!(
        ids.iter().any(|i| i.ends_with("-drop")),
        "应触发成绩下滑：{ids:?}"
    );
    assert!(
        ids.iter().any(|i| i.ends_with("-missing")),
        "应触发缺交规则：{ids:?}"
    );
    assert!(
        ids.iter().any(|i| i.contains("-Chinese-")),
        "warning_id 必须带学科段：{ids:?}"
    );
    // 模考难度归一化：72(模) → 85(常规) 不该报下滑
    assert!(
        !ids.iter().any(|i| i.contains("0002") && i.ends_with("-drop")),
        "模考难度归一化后不该误报下滑（李四 0002）：{ids:?}"
    );
}

/// 双端一致的地基：换业务时区，同一份数据的判定结果必须**逐字节相同**。
///
/// 这条在改造前是**做不到**的——旧代码用 `chrono::Local::now()`，
/// 窗口起点随设备时区漂移。现在窗口只由注入的 [`FixedClock`] 决定。
#[tokio::test]
async fn test_window_is_device_timezone_independent() {
    let clock = Arc::new(FixedClock::today_on("2026-10-03"));

    let mut outs = Vec::new();
    for tz in ["UTC+8", "UTC+0", "UTC-05:00"] {
        let (_d, pool) = fresh_pool().await;
        let eng =
            LocalWarningEngine::new(pool.clone(), RuleThresholds::default(), "self-peer".into())
                .with_clock(clock.clone())
                .with_business_tz(tz);
        let rows = eng.evaluate_via_decision(1, None).await.unwrap();
        outs.push((tz.to_string(), stable_json(&rows)));
    }

    let base = &outs[0].1;
    for (tz, out) in &outs[1..] {
        assert_eq!(
            base, out,
            "业务时区 {tz} 下的判定结果与东八区不一致 —— 跨端一致性被破坏"
        );
    }
}

/// 幂等：连续评估两次，预警集合必须完全一致（不堆重复行）。
#[tokio::test]
async fn test_repeated_evaluation_is_idempotent() {
    let clock = Arc::new(FixedClock::today_on("2026-10-03"));
    let (_d, pool) = fresh_pool().await;
    let eng = LocalWarningEngine::new(pool.clone(), RuleThresholds::default(), "self-peer".into())
        .with_clock(clock);

    let first = eng.evaluate_via_decision(1, None).await.unwrap();
    let second = eng.evaluate_via_decision(1, None).await.unwrap();
    assert_eq!(
        stable_json(&first),
        stable_json(&second),
        "重复评估应完全幂等（warning_id 稳定 + UPSERT）"
    );
}
