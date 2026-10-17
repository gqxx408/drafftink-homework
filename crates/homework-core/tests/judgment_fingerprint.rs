//! # 桌面侧判定指纹（提示词 §8 双端一致的桌面一半）
//!
//! 造库 → 造快照 → `decide_class` → 把**共享库**与**指纹**写到
//! `$HOMEWORK_PARITY_DIR/`，供 `scripts/verify-judgment.sh` 里的
//! 移动侧（rusqlite）读同一份库、再算一次指纹比对。
//!
//! ## 补的是什么
//!
//! 现有 `verify-parity.sh` 验的是「两个 driver 对同一份库造出**逐字节相同的快照**」。
//! 但快照相同只是**必要条件** —— 理论上仍可能「快照一样而判定输入组装不同」。
//! 本文件补上判定结果这一环。
//!
//! ## 为什么不能同进程对跑
//!
//! sqlx（libsqlite3-sys 0.26）与 rusqlite（0.30）都链接符号 `sqlite3`，
//! 同一二进制不能共存。所以两侧分进程，用共享文件交换结果。
//!
//! ## 指纹覆盖什么
//!
//! `warning_id | severity | reason | status`。severity = 圆点颜色，
//! status = 老师是否已处理 —— 正是提示词 §8 要求「预警等级/圆点颜色一致」的部分。
//! 刻意**不含** `created_at`：墙钟时间两端差几毫秒就会让指纹不同（假阳性）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use homework_ports::clock::Clock;
use homework_ports::SystemClock;

// ── 与移动侧 judge-fingerprint.rs 必须逐字一致的参数 ──
//
// ⚠️ 任何一侧改了而另一侧没改，指纹就不同 —— 那时报错会指向
// 「判定分歧」，但真因是「参数不一致」。改的时候两处一起改。
const DROP_THRESHOLD: f32 = 10.0;
const DROP_CONSECUTIVE: usize = 1;
const MISSING_COUNT: usize = 2;
const WINDOW_DAYS: i64 = 14;
const CLASS_ID: i32 = 1;
const PEER_ID: &str = "self-peer";
/// grade：移动端不知道班级名里的年级信息，两端统一传 0。
/// 这是 `bindings/android-uniffi/src/core.rs` 里记录的**已知偏差**
/// （TODO(S3)：把年级加进 CoreConfig 由 App 传入）。
const GRADE: u8 = 0;

/// 共享工作目录。
fn work_dir() -> PathBuf {
    let dir = std::env::var("HOMEWORK_PARITY_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("target/parity"));
    std::fs::create_dir_all(&dir).expect("建 parity 目录失败");
    dir
}

fn db_url(db: &std::path::Path) -> String {
    format!("sqlite://{}", db.to_string_lossy().replace('\\', "/"))
}

/// 算出稳定指纹。
///
/// 排序用 `BTreeMap`（按 `warning_id` 字典序）：两个 driver 的行序、
/// HashMap 的 hasher 种子都可能不同，不排序会产生**假阳性**。
fn fingerprint_of(decision: &homework_ports::snapshot::WarningDecision) -> String {
    let mut rows: BTreeMap<&str, String> = BTreeMap::new();
    for w in &decision.upserts {
        // severity/status 在端口层就是 String（稳定字面量），
        // 别转成枚举——那会让指纹依赖类型的 Debug 形式。
        rows.insert(
            w.warning_id.as_str(),
            format!("{}|{}|{}", w.severity, w.reason, w.status),
        );
    }
    for id in &decision.acknowledge {
        rows.insert(id.as_str(), "ACK".to_string());
    }

    // 逐行喂进 hasher（不用「先拼再 hash」）：若某行的值里恰好含有
    // 分隔符，拼接版可能让两组不同输入产生相同的待哈希文本。
    let mut h = <sha2::Sha256 as sha2::Digest>::new();
    for (k, v) in &rows {
        sha2::Digest::update(&mut h, format!("{k}\u{1f}{v}\u{1e}").as_bytes());
    }
    format!("{:x}", sha2::Digest::finalize(h))
}

/// 播种 SQL：4 名学生 × 3 科，覆盖下滑 / 缺交 / 远端事件 / 已确认预警。
///
/// 日期用 `days_ago(n)` 相对生成 —— 写死日期的话，三个月后再跑
/// 全部数据都落到 14 天窗口外，判定结果变成空，测试会「通过」但什么都没测。
fn seed_sql() -> String {
    let d = |n: i64| SystemClock::from_config("UTC+8").days_ago(n);
    format!(
        r#"
INSERT INTO users (id, username, password_hash, display_name, created_at)
  VALUES (1, 't', 'h', '老师', '{ts}');
INSERT INTO classes (id, teacher_id, name, class_uid) VALUES (1, 1, '五(3)', 'p2p-cls-1');
INSERT INTO students (id, class_id, name, student_number) VALUES
  (1, 1, '张三', '0001'), (2, 1, '李四', '0002'),
  (3, 1, '王五', '0003'), (4, 1, '赵六', '0004');

INSERT INTO assignments (id, class_id, date, subject, title, exam_type) VALUES
  (10, 1, '{d14}', '语文', '语文一', 'regular'),
  (11, 1, '{d10}', '语文', '语文二', 'regular'),
  (12, 1, '{d6}',  '语文', '语文三', 'regular'),
  (13, 1, '{d2}',  '语文', '语文四', 'regular'),
  (20, 1, '{d12}', '数学', '数学一', 'regular'),
  (21, 1, '{d8}',  '数学', '数学二', 'regular'),
  (22, 1, '{d4}',  '数学', '数学三', 'regular'),
  (23, 1, '{d5}',  '数学', '数学四', 'mock'),
  (30, 1, '{d11}', '英语', '英语一', 'regular'),
  (31, 1, '{d7}',  '英语', '英语二', 'regular'),
  (32, 1, '{d3}',  '英语', '英语三', 'regular');

-- 张三语文 90→75→75→74：触发下滑
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES
  (10, 1, '已交', 90), (11, 1, '已交', 75), (12, 1, '已交', 75), (13, 1, '已交', 74),
  -- 数学：持平但含一次 mock（难度因子 0.85）→ 归一化后那次更高，是「上升」不是下滑
  (20, 1, '已交', 93), (21, 1, '已交', 93), (22, 1, '已交', 93), (23, 1, '已交', 93);

-- 李四数学 85→60 且有一次缺交：下滑 + 缺交
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES
  (10, 2, '已交', 82), (11, 2, '已交', 80), (12, 2, '已交', 79), (13, 2, '已交', 78),
  (20, 2, '已交', 85), (21, 2, '已交', 60), (22, 2, '已交', NULL);

-- 王五英语三次全缺交：缺交阈值
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES
  (10, 3, '已交', 70), (11, 3, '已交', 68), (12, 3, '已交', 66), (13, 3, '已交', 64),
  (20, 3, '已交', 72), (21, 3, '已交', 70), (22, 3, '已交', 69),
  (30, 3, '未交', NULL), (31, 3, '未交', NULL), (32, 3, '未交', NULL);

-- 赵六：对照组。
--
-- ⚠️⚠️ 这里踩了两次坑才做对，**别再改回去**：
--
-- 坑 1（2026-10-05）：最初写 95/94/93/92，结果触发「数学：连续3次呈下滑趋势」。
--   那是既有规则**正确**的行为—— 趋势规则看的是**斜率**，不看绝对分数高低，
--   所以 93→92→91 确实算下滑。对照组要用「持平」而不是「高分」。
--
-- 坑 2（2026-10-05）：改成 93/93/93 后**仍然**报「斜率-8.21」。
--   根因是**难度归一化按记录取因子**（warning_model.rs::regression_slope）：
--     数学一是 mock（难度因子 0.85），数学二/三是 regular（1.0）；
--     归一化后是 93/0.85=109.4, 93/1.0=93, 93/1.0=93 —— **并非持平**，斜率自然为负。
--   这是**正确**的设计（模考分数虚高，必须打折后才与常规可比）。
--
-- 结论：对照组必须**三科全部用同一 exam_type**（这里全用 regular），
--       难度因子恒为 1.0，才能得到真正的「持平」。
INSERT INTO submissions (assignment_id, student_id, status, score) VALUES
  (10, 4, '已交', 95), (11, 4, '已交', 95), (12, 4, '已交', 95), (13, 4, '已交', 95),
  (20, 4, '已交', 93), (21, 4, '已交', 93), (22, 4, '已交', 93),
  (30, 4, '已交', 91), (31, 4, '已交', 91), (32, 4, '已交', 91);

-- 一条**已确认**的旧预警：验证「老师点过处理」在两端往返后不丢
INSERT INTO local_warnings
  (student_id, warning_id, reason, severity, status, created_at)
VALUES (1, 'p2p-五(3)-0001-model-Chinese', '旧版语文预警', 'High', 'Acknowledged', '{ts}');

-- 远端 P2P 事件（author ≠ 本机 peer）：验证两端peer_id 口径一致
INSERT INTO p2p_remote_events
  (event_id, class_key, student_number, assignment_id, subject, work_type, kind, score, max_score, author, teacher_name, occurred_at)
VALUES
  ('e-1', 'p2p-cls-1', '0002', '{d9}|同事补录', '语文', 'regular', 'grade', 95.0, 100.0, 'peer-b', '李老师', '{ts}'),
  ('e-2', 'p2p-cls-1', '0003', '{d5}|同事记的缺交', '英语', 'regular', 'missing', NULL, NULL, 'peer-c', '王老师', '{ts}');
"#,
        ts = d(30),
        d2 = d(2),
        d3 = d(3),
        d4 = d(4),
        d5 = d(5),
        d6 = d(6),
        d7 = d(7),
        d8 = d(8),
        d9 = d(9),
        d10 = d(10),
        d11 = d(11),
        d12 = d(12),
        d14 = d(14),
    )
}

/// 造库 + 播种。
///
/// 必须**持久化**：移动侧要读同一个文件，用 tempdir 的话测试结束就没了。
async fn seed_persistent(db: &std::path::Path) -> anyhow::Result<()> {
    if db.exists() {
        std::fs::remove_file(db).ok();
    }
    let pool = homework_core::db::init_db_at(&db_url(db)).await?;
    for stmt in seed_sql().split(';') {
        let s = stmt.trim();
        if !s.is_empty() {
            sqlx::query(s)
                .execute(&pool)
                .await
                .map_err(|e| anyhow::anyhow!("播种失败：{s}\n{e}"))?;
        }
    }
    pool.close().await;
    Ok(())
}

/// 打开共享库 → 造快照 → 判定 →
/// 返回（指纹, 预警条数, 对照组被误判的预警描述列表）。
async fn judge(db: &std::path::Path) -> anyhow::Result<(String, usize, Vec<String>)> {
    let pool = homework_core::db::init_db_at(&db_url(db)).await?;
    let repo = homework_core::hub::sqlx_repo::SqlxSnapshotRepo::new(pool.clone());

    let since = SystemClock::from_config("UTC+8").days_ago(WINDOW_DAYS);
    let snap =
        homework_core::hub::sqlx_repo::build_class_snapshot(&repo, CLASS_ID, None, &since, PEER_ID)
            .await
            .map_err(|e| anyhow::anyhow!("造快照失败：{e}"))?;

    let decision = homework_domain::decide_class(
        &snap,
        homework_domain::Thresholds {
            drop_threshold: DROP_THRESHOLD,
            drop_consecutive: DROP_CONSECUTIVE,
            missing_count: MISSING_COUNT,
            window_days: WINDOW_DAYS,
        },
        GRADE,
    );
    let n = decision.upserts.len();
    // 0004 是「成绩完全持平」的对照组，不该被误判
    let zhao: Vec<String> = decision
        .upserts
        .iter()
        .filter(|w| w.warning_id.contains("0004"))
        .map(|w| {
            // 诊断输出：对照组被误判时，要能一眼看出是哪条、什么原因
            format!("{} | {} | {}", w.warning_id, w.severity, w.reason)
        })
        .collect();
    let fp = fingerprint_of(&decision.into_parts());
    pool.close().await;
    Ok((fp, n, zhao))
}

/// 主用例：造库 → 判定 → 写指纹（供移动侧比对）。
#[tokio::test]
async fn desktop_writes_judgment_fingerprint() {
    let dir = work_dir();
    let db = dir.join("judgment.db");
    seed_persistent(&db).await.expect("造库失败");

    let (fp, n, zhao) = judge(&db).await.expect("判定失败");

    // 指纹不能是空集合的 —— 那样比对毫无意义（空集合的哈希也是稳定的）
    assert!(n > 0, "fixture 必须真的触发预警，否则指纹比对是空转");
    assert_eq!(fp.len(), 64, "SHA-256 十六进制应 64 字符");
    assert!(
        zhao.is_empty(),
        "赵六成绩完全持平，不该有预警；实际误判: {zhao:?}"
    );

    std::fs::write(dir.join("judgment.desktop.txt"), &fp).expect("写指纹失败");
    println!("桌面侧判定: {n} 条预警");
    println!("桌面侧指纹: {fp}");
}

/// 同参数两次判定必须同指纹 —— 否则「两端一致」可能只是碰巧。
#[tokio::test]
async fn desktop_fingerprint_is_stable() {
    // ⚠️ 用**自己的**库文件，不复用 desktop_writes 的 ：
    // 那两个测试默认并行跑，而前者会删库重建 → 后者读到半截文件 → 竞态失败。
    // 症状是  偶发失败，重跑又能过（最难查的那类 flaky）。
    let dir = work_dir();
    let db = dir.join("judgment_stable.db");
    seed_persistent(&db).await.expect("造库失败");
    let a = judge(&db).await.expect("第一次判定失败").0;
    let b = judge(&db).await.expect("第二次判定失败").0;
    assert_eq!(a, b, "同参数两次判定必须同指纹");
}
