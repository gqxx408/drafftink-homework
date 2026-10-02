//! # 桌面端自动化冒烟测试（monorepo 合并后的功能回归）
//!
//! 不起 UI，走**真实生产路径**：`db::init_db`/`init_hub_db`（真迁移）+
//! `db::worker::run_db_worker`（真命令通道）+ `LocalWarningEngine`（真预警引擎，
//! 判定主体是 `hub_core::warning_model`）。验证主链路：
//! 登录 → 建班 → 导入 → 批改 → 看圆点（预警）。
//!
//! 运行（已标 `#[ignore]`，不污染默认 `cargo test`）：
//! ```bash
//! cargo test -p hw-tracker --test smoke -- --ignored --nocapture
//! ```
//!
//! 环境隔离：
//! - `DATABASE_URL` / `HUB_DATABASE_URL` 指向 `tempfile::TempDir`，**绝不碰真实 ./data**；
//! - 测试前后对真实 `./data`（相对当前工作目录）做快照对比，确认零污染；
//! - TempDir Drop 自动清理。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use sqlx::SqlitePool;
use tokio::sync::mpsc;

use homework_core::commands::{DbCommand, DbEvent};
use homework_core::db;
use homework_core::db::models::ExamType;
use homework_core::hub::{
    LocalWarningEngine, RuleThresholds, exam_type_to_work_type, hub_student_id, parse_hub_student_id,
    wire_student_id,
};
use homework_core::p2p::sync::parse_wire_student_id;

const STEP_TIMEOUT: Duration = Duration::from_secs(20);

// ===================== 数据库 worker 驱动（真实命令通道） =====================

/// 把真实的生产 worker 跑在后台任务里，测试用 `call()` 同步发命令、收事件。
struct DbWorker {
    tx: mpsc::Sender<DbCommand>,
    rx: mpsc::Receiver<DbEvent>,
}

impl DbWorker {
    fn spawn(pool: SqlitePool) -> Self {
        let (tx, rx) = mpsc::channel(32);
        let (etx, erx) = mpsc::channel(32);
        tokio::spawn(homework_core::db::worker::run_db_worker(rx, etx, pool));
        Self { tx, rx: erx }
    }

    async fn call(&mut self, cmd: DbCommand, what: &str) -> Result<DbEvent> {
        self.tx
            .send(cmd)
            .await
            .context("发送 DbCommand 失败（worker 已退出？）")?;
        tokio::time::timeout(STEP_TIMEOUT, self.rx.recv())
            .await
            .with_context(|| format!("等 DbEvent 超时：{what}"))?
            .with_context(|| format!("worker 已退出：{what}"))
    }
}

// ===================== 工具 =====================

fn ok(label: &str) {
    println!("  ✅ {label}");
}

fn assert_true(cond: bool, label: &str) {
    if cond {
        ok(label);
    } else {
        println!("  ❌ {label}");
        panic!("断言失败：{label}");
    }
}

/// 递归快照一个目录：`相对路径 → (大小, mtime秒)`。用于证明真实 ./data 未被污染。
fn snapshot_dir(root: &Path, prefix: &Path, out: &mut BTreeMap<PathBuf, (u64, String)>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            snapshot_dir(&p, &prefix.join(e.file_name()), out);
        } else if let Ok(md) = e.metadata() {
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs().to_string())
                .unwrap_or_default();
            out.insert(prefix.join(e.file_name()), (md.len(), mtime));
        }
    }
}

/// 现场生成「学号/姓名」xlsx 样本（首行表头，worker 会自动跳过）。
fn write_students_xlsx(path: &Path, rows: &[(&str, &str)]) -> Result<()> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let sheet = book.add_worksheet();
    sheet.write(0, 0, "学号")?;
    sheet.write(0, 1, "姓名")?;
    for (i, (no, name)) in rows.iter().enumerate() {
        sheet.write((i + 1) as u32, 0, *no)?;
        sheet.write((i + 1) as u32, 1, *name)?;
    }
    book.save(path).with_context(|| format!("保存 xlsx 失败：{}", path.display()))?;
    Ok(())
}

async fn sql_count(pool: &SqlitePool, sql: &str) -> Result<i64> {
    Ok(sqlx::query_scalar::<_, i64>(sql).fetch_one(pool).await?)
}

// ===================== 冒烟主链路（11 步） =====================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "冒烟要起 worker/迁移/预警引擎，跑法：cargo test -p hw-tracker --test smoke -- --ignored --nocapture"]
async fn smoke_full_chain_register_to_warnings() -> Result<()> {
    // ── 环境隔离：真实 ./data 快照（测试结束对比，证明零污染）──
    let real_data = std::env::current_dir()?.join("./data");
    let real_data_existed = real_data.exists();
    let mut before = BTreeMap::new();
    if real_data_existed {
        snapshot_dir(&real_data, Path::new(""), &mut before);
    }

    // ── 临时目录当 DATA_DIR ──
    let dir = tempfile::tempdir()?;
    let db_url = format!("sqlite://{}/hw.db", dir.path().display());
    let hub_url = format!("sqlite://{}/hub.db", dir.path().display());
    // 本测试是本 binary 里唯一的测试，进程级 env 不会互相踩。
    std::env::set_var("DATABASE_URL", &db_url);
    std::env::set_var("HUB_DATABASE_URL", &hub_url);

    // ════ 步骤 1：初始化 db（跑迁移），表建齐 ════
    println!("\n[步骤 1] 初始化 hw.db / hub.db（跑迁移）");
    let pool = db::init_db().await.context("init_db")?;
    // hub.db 的角色在步骤 9 由 LocalWarningEngine 承担（阈值默认值与播种规则一致）；
    // 这里仍然真跑一遍 init_hub_db，验证第二本账的迁移同样能建齐。
    let _hub_store = db::init_hub_db().await.context("init_hub_db")?;
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type='table'")
            .fetch_all(&pool)
            .await?;
    for t in [
        "users",
        "classes",
        "students",
        "assignments",
        "submissions",
        "local_warnings",
        "p2p_seen_events",
        "p2p_remote_events",
        "p2p_peers",
    ] {
        assert_true(tables.iter().any(|x| x == t), &format!("表 {t} 存在"));
    }
    assert_true(
        sql_count(&pool, "SELECT count(*) FROM sqlite_master WHERE type='table'").await? >= 7,
        "≥7 张表建齐",
    );

    let mut worker = DbWorker::spawn(pool.clone());

    // ════ 步骤 2：注册张老师；库里是 bcrypt 哈希，无明文 ════
    println!("\n[步骤 2] 注册张老师（密码不落明文）");
    let ev = worker
        .call(
            DbCommand::RegisterUser {
                username: "zhang_smoke".into(),
                password: "S3cur3!Smoke_2026".into(),
                display_name: "张老师".into(),
            },
            "注册",
        )
        .await?;
    let DbEvent::RegisterSuccess { user } = ev else {
        bail!("注册应成功，实际：{ev:?}");
    };
    let teacher_id = user.id;
    assert_true(teacher_id > 0, &format!("注册返回 user_id={teacher_id}"));
    let stored: String =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE username = 'zhang_smoke'")
            .fetch_one(&pool)
            .await?;
    assert_true(stored != "S3cur3!Smoke_2026", "库里无明文密码");
    assert_true(stored.starts_with("$2"), "密码是 bcrypt 哈希（$2 开头）");
    assert_true(
        bcrypt::verify("S3cur3!Smoke_2026", &stored).unwrap_or(false),
        "哈希可被 bcrypt 校验",
    );

    // ════ 步骤 3：登录（正确 / 错误密码） ════
    println!("\n[步骤 3] 登录：正确密码通过、错误密码被拒");
    let ev = worker
        .call(
            DbCommand::LoginUser {
                username: "zhang_smoke".into(),
                password: "S3cur3!Smoke_2026".into(),
            },
            "正确登录",
        )
        .await?;
    let DbEvent::LoginSuccess { user } = ev else {
        bail!("正确密码应登录成功，实际：{ev:?}");
    };
    assert_true(user.id == teacher_id, "登录返回同一 user_id");
    let ev = worker
        .call(
            DbCommand::LoginUser {
                username: "zhang_smoke".into(),
                password: "wrong-password".into(),
            },
            "错误登录",
        )
        .await?;
    assert_true(
        matches!(ev, DbEvent::LoginFailed { .. }),
        "错误密码被拒（LoginFailed）",
    );

    // ════ 步骤 4：建班「五(3)班」 ════
    println!("\n[步骤 4] 新建五(3)班（teacher_id={teacher_id}）");
    let ev = worker
        .call(
            DbCommand::AddClass {
                teacher_id,
                name: "五(3)班".into(),
            },
            "建班",
        )
        .await?;
    assert_true(matches!(ev, DbEvent::OperationComplete { success: true, .. }), "建班成功");
    // 另建一个班，验证「跨班重号学号」不触发 UNIQUE（复合键的前提）。
    let ev = worker
        .call(
            DbCommand::AddClass {
                teacher_id,
                name: "五(4)班".into(),
            },
            "建班B",
        )
        .await?;
    assert_true(matches!(ev, DbEvent::OperationComplete { success: true, .. }), "建五(4)班成功");
    let ev = worker
        .call(DbCommand::GetClasses { teacher_id }, "取班级列表")
        .await?;
    let DbEvent::ClassesLoaded(classes) = ev else {
        bail!("应返回班级列表，实际：{ev:?}");
    };
    let class_a = classes.iter().find(|c| c.name == "五(3)班").expect("五(3)班").id;
    let class_b = classes.iter().find(|c| c.name == "五(4)班").expect("五(4)班").id;

    // ════ 步骤 5：xlsx 导入（现场生成样本，含跨班重号学号） ════
    println!("\n[步骤 5] 导入 xlsx（8 名学生；同一学号也导入五(4)班）");
    let xlsx = dir.path().join("students.xlsx");
    write_students_xlsx(
        &xlsx,
        &[
            ("20240101", "张一"),
            ("20240102", "张二"),
            ("20240103", "张三"),
            ("20240104", "张四"),
            ("20240105", "张五"),
            ("20240106", "张六"),
            ("20240107", "张七"),
            ("20240108", "张八"),
        ],
    )?;
    let ev = worker
        .call(
            DbCommand::ImportStudentsFromXlsx {
                class_id: class_a,
                file_path: xlsx.display().to_string(),
            },
            "导入五(3)班",
        )
        .await?;
    let DbEvent::StudentsImported { class_id, count, skipped } = ev else {
        bail!("导入应成功，实际：{ev:?}");
    };
    assert_true(class_id == class_a && count == 8 && skipped == 0, "导入 8 行、跳过 0 行");
    assert_true(
        sql_count(&pool, &format!("SELECT count(*) FROM students WHERE class_id = {class_a}")).await? == 8,
        "students 表行数 == xlsx 数据行数",
    );
    // 跨班重号：同一个 20240101 导进另一个班必须成功（UNIQUE(class_id, student_number) 不拦）。
    let ev = worker
        .call(
            DbCommand::ImportStudentsFromXlsx {
                class_id: class_b,
                file_path: xlsx.display().to_string(),
            },
            "导入五(4)班（重号学号）",
        )
        .await?;
    let DbEvent::StudentsImported { count, .. } = ev else {
        bail!("跨班重号导入应成功（复合键），实际：{ev:?}");
    };
    assert_true(count == 8, "五(4)班也成功导入 8 行（同学号不同班不冲突）");

    // ════ 步骤 6：重复导入同一份 xlsx：不报错、不重复（UPSERT 合并语义） ════
    println!("\n[步骤 6] 重复导入同一份 xlsx（幂等）");
    let ev = worker
        .call(
            DbCommand::ImportStudentsFromXlsx {
                class_id: class_a,
                file_path: xlsx.display().to_string(),
            },
            "重复导入",
        )
        .await?;
    let DbEvent::StudentsImported { count, skipped, .. } = ev else {
        bail!("重复导入不应报错，实际：{ev:?}");
    };
    // Phase 1.5 起导入是 UPSERT：「有就更新姓名」，事件折算 inserted = 新增 + 更新。
    // 幂等的关键在下一行的「学生数仍为 8」，不在 inserted 是否为 0。
    assert_true(count == 8 && skipped == 0, "UPSERT 合并：8 行全部按「有就更新」折算（0 失败）");
    assert_true(
        sql_count(&pool, &format!("SELECT count(*) FROM students WHERE class_id = {class_a}")).await? == 8,
        "学生数仍为 8，无重复插入",
    );

    // ════ 步骤 7：AddAssignment（Mock）：全班生成默认「未交」submissions ════
    println!("\n[步骤 7] 添加作业（模考 Mock）→ 全班 8 条默认「未交」");
    let ev = worker
        .call(
            DbCommand::AddAssignment {
                class_id: class_a,
                date: "2026-09-25".into(),
                content: "九月模考".into(),
                exam_type: ExamType::Mock,
            },
            "添加作业A1",
        )
        .await?;
    let DbEvent::AssignmentAdded { assignment: a1 } = ev else {
        bail!("应返回 AssignmentAdded，实际：{ev:?}");
    };
    assert_true(a1.id > 0, &format!("返回 assignment_id={}", a1.id));
    // 第二次作业（常规）：给「下滑」预警制造两次成绩。
    let ev = worker
        .call(
            DbCommand::AddAssignment {
                class_id: class_a,
                date: "2026-09-26".into(),
                content: "每日一练".into(),
                exam_type: ExamType::Regular,
            },
            "添加作业A2",
        )
        .await?;
    let DbEvent::AssignmentAdded { assignment: a2 } = ev else {
        bail!("应返回 AssignmentAdded，实际：{ev:?}");
    };
    for aid in [a1.id, a2.id] {
        let n = sql_count(&pool, &format!("SELECT count(*) FROM submissions WHERE assignment_id = {aid}")).await?;
        let untouched = sql_count(
            &pool,
            &format!("SELECT count(*) FROM submissions WHERE assignment_id = {aid} AND status = '未交'"),
        )
        .await?;
        assert_true(n == 8 && untouched == 8, &format!("作业 {aid}：8 条默认「未交」 submissions"));
    }

    // ════ 步骤 8：批改（保存即入库——headless 里 SaveSubmission 就是「保存所有修改」的落库路径） ════
    println!("\n[步骤 8] 批改：张一/张二正常，张三下滑 15 分，张四两次缺交，张五正常");
    let students: Vec<(i32, String)> =
        sqlx::query_as("SELECT id, student_number FROM students WHERE class_id = ? ORDER BY student_number")
            .bind(class_a)
            .fetch_all(&pool)
            .await?;
    let sid_of = |no: &str| students.iter().find(|(_, n)| n == no).map(|(id, _)| *id).expect("学生存在");
    // 保存一条批改（headless 里 SaveSubmission 就是「保存所有修改」的落库路径）。
    async fn save(
        worker: &mut DbWorker,
        aid: i32,
        sid: i32,
        status: &str,
        score: Option<&str>,
        corr: &str,
    ) -> Result<()> {
        let ev = worker
            .call(
                DbCommand::SaveSubmission {
                    assignment_id: aid,
                    student_id: sid,
                    status: status.into(),
                    score: score.map(str::to_string),
                    correction_status: corr.into(),
                    wrong_questions: None,
                    grade_level: None,
                },
                "保存批改",
            )
            .await?;
        assert_true(matches!(ev, DbEvent::OperationComplete { success: true, .. }), "批改保存成功");
        Ok(())
    }
    // 张一/张二：两次都交，成绩平稳（90/91 上下）。
    let s1 = sid_of("20240101");
    let s2 = sid_of("20240102");
    save(&mut worker, a1.id, s1, "已交", Some("88"), "已订正").await?;
    save(&mut worker, a2.id, s1, "已交", Some("90"), "无需订正").await?;
    save(&mut worker, a1.id, s2, "已交", Some("92"), "已订正").await?;
    save(&mut worker, a2.id, s2, "已交", Some("91"), "无需订正").await?;
    // 张三：模考 90 → 常规 75（真下滑 >10 阈值），且待订正。
    let s3 = sid_of("20240103");
    save(&mut worker, a1.id, s3, "已交", Some("90"), "无需订正").await?;
    save(&mut worker, a2.id, s3, "已交", Some("75"), "待订正").await?;
    // 张四：两次都缺交（≥2 阈值）。
    let s4 = sid_of("20240104");
    // 默认就是「未交」，补两次显式保存，验证 SaveSubmission 的「未交」路径同样可用。
    save(&mut worker, a1.id, s4, "未交", None, "无需订正").await?;
    save(&mut worker, a2.id, s4, "未交", None, "无需订正").await?;
    // 张五：正常对照（模考 68 打折后有效 80 → 常规 80，归一化后平稳，不应有任何预警）。
    let s5 = sid_of("20240105");
    save(&mut worker, a1.id, s5, "已交", Some("68"), "已订正").await?;
    save(&mut worker, a2.id, s5, "已交", Some("80"), "无需订正").await?;
    // 落库抽查：张三第二次作业应为 75 / 待订正。
    let (score, corr): (Option<String>, String) = sqlx::query_as(
        "SELECT score, correction_status FROM submissions WHERE assignment_id = ? AND student_id = ?",
    )
    .bind(a2.id)
    .bind(s3)
    .fetch_one(&pool)
    .await?;
    assert_true(score.as_deref() == Some("75") && corr == "待订正", "批改结果已入库");

    // ════ 步骤 9：预警计算（hub_core::warning_model，唯一判定来源） ════
    println!("\n[步骤 9] 触发预警计算（LocalWarningEngine → warning_model）");
    let engine = LocalWarningEngine::new(
        pool.clone(),
        RuleThresholds::default(), // 下滑 >10 分 / 缺交 ≥2 次（与 hub.db 播种规则一致）
        "smoke-peer".into(),
    );
    let warnings = engine.evaluate_all(class_a, None).await?;
    let open = |sid: i32, suffix: &str| {
        warnings.iter().any(|w| {
            w.student_id == sid && w.status == "Open" && w.warning_id.ends_with(suffix)
        })
    };
    assert_true(open(s3, "-drop"), "张三（90→75，下滑 >10）出现 Open 下滑预警");
    assert_true(open(s4, "-missing"), "张四（缺交 2 次）出现 Open 缺交预警");
    assert_true(
        !warnings.iter().any(|w| w.student_id == s5 && w.status == "Open"),
        "张五（正常）没有 Open 预警",
    );
    let drop_warn = warnings
        .iter()
        .find(|w| w.student_id == s3 && w.warning_id.ends_with("-drop"))
        .expect("下滑预警存在");
    assert_true(drop_warn.severity == "High", &format!("下滑预警 severity=High（实际 {}）", drop_warn.severity));

    // ════ 步骤 10：复合键校验（发给中枢的 student_id 禁止裸学号） ════
    println!("\n[步骤 10] 复合键与 exam_type 映射");
    let wire = wire_student_id("五(3)班", "20240101");
    assert_true(wire == "hw-五(3)班-20240101", &format!("wire 复合键 = {wire}"));
    assert_true(hub_student_id(3, "20240101") == "hw-3-20240101", "本机复合键 = hw-3-20240101");
    assert_true(
        parse_wire_student_id(&wire, &["五(3)班".to_string()]) == Some(("五(3)班".into(), "20240101".into())),
        "wire 复合键可反解",
    );
    assert_true(
        parse_hub_student_id("20240101").is_none() && parse_hub_student_id("hw-3-20240101").is_some(),
        "裸学号被解析函数拒绝（禁止裸学号闸门有效）",
    );
    assert_true(
        exam_type_to_work_type(ExamType::Mock).as_str() == "mock",
        "ExamType::Mock → WorkType::Mock（模考打折链路）",
    );

    // ════ 步骤 11：清理（TempDir drop 自动清；真实 ./data 未被触碰） ════
    println!("\n[步骤 11] 清理与环境零污染校验");
    pool.close().await;
    drop(worker);
    let db_file = dir.path().join("hw.db");
    assert_true(db_file.exists(), "测试库写在 TempDir（随 drop 清理）");
    drop(dir); // TempDir Drop → 临时目录整个删除

    if real_data_existed {
        let mut after = BTreeMap::new();
        snapshot_dir(&real_data, Path::new(""), &mut after);
        assert_true(before == after, "真实 ./data 内容与测试前完全一致（零污染）");
    } else {
        assert_true(!real_data.exists(), "测试前不存在的 ./data 测试后依然不存在");
    }
    ok("TempDir 已清理，真实 ./data 未被触碰");

    println!("\n🎉 冒烟全链路 11 步全部通过！");
    Ok(())
}
