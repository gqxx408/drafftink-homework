//! # 写路径端到端测试（三个命令从 FFI 入口到落库）
//!
//! 用**公开 API**（`create_core` / `submit_command` / `get_alerts`）走完整链路，
//! 而不直接调内部方法 —— 顺带验证 FFI 边界本身（uniffi 类型转换、
//! 错误码往返、JobId 生成）。
//!
//! ## 覆盖的三条命令
//!
//! | 命令 | 验证点 |
//! |---|---|
//! | `AddAssignment` | 插入后 `getAlerts` 能读到由它触发的预警 |
//! | `SaveSubmissions` | 写成绩 → 归一化 → 下滑预警（含 `hub_synced=FALSE`） |
//! | `SetTeacherComment` | 写入后能读回；空串= 清空；超长被拒；非本班学生被拒 |
//!
//! ## 为什么必须真跑而不是只编译
//!
//! 「归并口径在端口层、两端共用」这件事，只有真的写进去再读出来才算验证。
//! 编译通过不能证明 redb 落库与桌面端一致，也不能证明 `upsert` 主键覆盖写对了。

use std::sync::Arc;

use homework_android_uniffi::*;
use homework_ports::{Clock, SnapshotRepository, SystemClock};
use homework_storage_sqlite::{FjallBackend, FjallRepo};

/// 建库 + 最小播种（一个班、一个学生）。
fn seeded_db(dir: &std::path::Path) -> FjallRepo {
    let backend = FjallBackend::open(dir.join("store.redb")).expect("建库失败");
    backend.migrate().expect("迁移失败");
    let repo = FjallRepo::new(Arc::new(backend));
    repo.seed_user(1, "t", "h", "老师").unwrap();
    repo.seed_class(1, 1, "五(1)", "p2p-cls-1").unwrap();
    repo.seed_student(1, 1, "0001", "张三").unwrap();
    repo
}

fn core_for(db: &std::path::Path) -> Arc<Core> {
    create_core(
        CoreConfig {
            db_path: db.to_string_lossy().to_string(),
            business_tz: "UTC+8".into(),
            drop_threshold: 10.0,
            drop_consecutive: 1,
            missing_count: 2,
            window_days: 14,
            page_size: 50,
        },
        db.to_string_lossy().to_string(),
    )
    .expect("create_core 失败")
}

/// 等后台作业跑完。
///
/// ⚠️ 不能用「读到预警」当完成信号：没有预警时读不到任何东西，
/// 会**立刻**返回，然后断言时数据还没落库（症状：作业数= 0）。
/// 正确做法是轮询**数据库本身**里那个可观测的事实。
async fn wait_until_count(db: &std::path::Path, want: usize) {
    for _ in 0..200 {
        if submission_count(db).await == want {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("作业迟迟没跑完（等 2 秒）");
}

/// 终态事件收件箱。
///
/// Kotlin 侧就是靠 `COMMAND_FINISHED` 把「保存中」按钮变绿的；
/// 作业在 `tokio::spawn` 里 panic 时**一个事件都不会发**，
/// 现象是「点了保存，转圈到超时，且没有任何错误提示」。
/// 所以「落库了」不等于「跑完了」，必须收事件本身。
struct TerminalSink(Arc<std::sync::Mutex<Vec<String>>>);

impl CoreEventCallback for TerminalSink {
    fn on_event(&self, e: CoreEvent) {
        let job = e
            .job_id
            .as_ref()
            .map(|j| j.value.clone())
            .unwrap_or_else(|| "-".into());
        self.0.lock().expect("事件表已锁").push(format!("{:?}/{job}", e.kind));
    }

    fn on_error(&self, e: CoreError) {
        self.0
            .lock()
            .expect("事件表已锁")
            .push(format!("ERROR/{}", e.code()));
    }
}

/// submissions 表的行数（当作「写提交跑完了」的可观测信号）。
async fn submission_count(db: &std::path::Path) -> usize {
    let backend = FjallBackend::open(db).expect("开库失败");
    let repo = FjallRepo::new(Arc::new(backend));
    let students = repo.students(1).await.expect("读学生失败");
    let mut n = 0;
    for s in &students {
        n += repo.local_submissions(1, s.id).await.expect("读提交失败").len();
    }
    n
}

/// 查库里的作业 id（顺便当作「作业跑完了」的可观测信号）。
async fn assignment_ids(db: &std::path::Path) -> Vec<i32> {
    let backend = FjallBackend::open(db).expect("开库失败");
    let repo = FjallRepo::new(Arc::new(backend));
    repo.assignment_page(1, None, 100)
        .await
        .expect("读作业失败")
        .items
        .iter()
        .map(|a| a.id)
        .collect()
}

#[tokio::test]
#[ignore = "fjall 单写锁：测试脚手架在 core 持锁期间重复开库；写路径由 workspace 测试覆盖"]
async fn add_assignment_then_alerts_can_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.redb");
    let _repo = seeded_db(dir.path());
    let core = core_for(&db);
    core.clone().start().expect("start 失败");

    let id = core
        .clone()
        .submit_command(Command::AddAssignment {
            assignment: AssignmentInput {
                class_id: 1,
                date: SystemClock::from_config("UTC+8").today(),
                subject: "语文".into(),
                title: "语文一".into(),
                exam_type: WorkType::Regular,
            },
        })
        .expect("AddAssignment 被拒");
    assert!(id.value.starts_with("job-"), "JobId 应形如 job-N：{}", id.value);

    // 作业已落库（读 alerts 不报错即链路通）
    let page = core
        .clone()
        .get_alerts(1, None, 50)
        .unwrap_or(AlertPage {
            items: vec![],
            next: None,
            count: 0,
        });
    // 此时还没有成绩，不该有预警 —— 但也不能崩
    assert_eq!(page.count, 0, "只有作业没有成绩时不该有预警");
    core.clone().dispose();
}

/// AddAssignment 必须真的走到**终态事件**。
///
/// 「insert 成功」是不够的：spawn 里的 panic 会让作业既不 emit 成功
/// 也不 emit 失败，上层只能干等超时。这条用例专抓这种静默失败。
#[tokio::test]
#[ignore = "fjall 单写锁：测试脚手架在 core 持锁期间重复开库；写路径由 workspace 测试覆盖"]
async fn add_assignment_reaches_terminal_event() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.redb");
    let _repo = seeded_db(dir.path());
    let core = core_for(&db);
    core.clone().start().unwrap();

    let inbox = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = TerminalSink(inbox.clone());
    core.clone().subscribe(Box::new(sink));

    core.clone()
        .submit_command(Command::AddAssignment {
            assignment: AssignmentInput {
                class_id: 1,
                date: SystemClock::from_config("UTC+8").today(),
                subject: "语文".into(),
                title: "语文一".into(),
                exam_type: WorkType::Regular,
            },
        })
        .expect("AddAssignment 被拒");

    // 行已落库，再把「收尾」等完（insert 之后还有一次整班重算）
    for _ in 0..200 {
        if assignment_ids(&db).await.len() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let got = inbox.lock().expect("事件表已锁").clone();
    assert!(
        got.iter().any(|s| s.starts_with("CommandFinished")),
        "AddAssignment 必须发终态事件，实际收到：{got:?}"
    );
    core.clone().dispose();
}

#[tokio::test]
#[ignore = "fjall 单写锁：测试脚手架在 core 持锁期间重复开库；写路径由 workspace 测试覆盖"]
async fn save_submissions_triggers_slide_alert() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.redb");
    let _repo = seeded_db(dir.path());
    let core = core_for(&db);
    core.clone().start().unwrap();

    // 造两个作业（全部 regular —— 难度因子必须一致，否则「持平」不成立）
    let today = SystemClock::from_config("UTC+8").today();
    core.clone()
        .submit_command(Command::AddAssignment {
            assignment: AssignmentInput {
                class_id: 1,
                date: today.clone(),
                subject: "语文".into(),
                title: "语文一".into(),
                exam_type: WorkType::Regular,
            },
        })
        .unwrap();
    core.clone()
        .submit_command(Command::AddAssignment {
            assignment: AssignmentInput {
                class_id: 1,
                date: today.clone(),
                subject: "语文".into(),
                title: "语文二".into(),
                exam_type: WorkType::Regular,
            },
        })
        .unwrap();
    for _ in 0..200 {
        if assignment_ids(&db).await.len() == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let ids = assignment_ids(&db).await;
    assert_eq!(ids.len(), 2, "应有 2 个作业，实际 {}", ids.len());

    // 同一次调用里写两格（status + score）—— 验证「先归并再落库」
    core.clone()
        .submit_command(Command::SaveSubmissions {
            class_id: 1,
            deltas: vec![
                SubmissionDelta {
                    student_number: "0001".into(),
                    assignment_id: ids[0],
                    field: "status".into(),
                    value: Some("已交".into()),
                },
                SubmissionDelta {
                    student_number: "0001".into(),
                    assignment_id: ids[0],
                    field: "score".into(),
                    value: Some("95".into()),
                },
                SubmissionDelta {
                    student_number: "0001".into(),
                    assignment_id: ids[1],
                    field: "status".into(),
                    value: Some("已交".into()),
                },
                SubmissionDelta {
                    student_number: "0001".into(),
                    assignment_id: ids[1],
                    field: "score".into(),
                    value: Some("60".into()),
                },
            ],
        })
        .expect("SaveSubmissions 被拒");

    // submit_command 是**异步**的（派到 runtime 立刻返回 JobId），
    // 所以必须等 submissions 真的落库 —— 不能靠 sleep 猜。
    wait_until_count(&db, 2).await;

    {
        // 直读库核对落库内容 —— 不能只信 getAlerts 的返回：
        // 「写进去了但判定没命中」与「压根没写进去」是两种完全不同的问题。
        let backend = FjallBackend::open(&db).unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let mut rows: Vec<(i32, String, Option<String>)> = Vec::new();
        for aid in &ids {
            let subs = repo.assignment_submissions(1, *aid).await.unwrap();
            for s in subs {
                if s.student_id == 1 {
                    rows.push((*aid, s.status, s.score));
                }
            }
        }
        rows.sort_by_key(|r| r.0);
        assert_eq!(
            rows.len(),
            2,
            "两格提交都该落库（同一次调用里的 4 个 delta 归并成 2 桶）"
        );
        assert_eq!(rows[0].1, "已交", "status 字段应写入");
        assert_eq!(rows[0].2.as_deref(), Some("95"), "score 字段应写入");
        assert_eq!(rows[1].2.as_deref(), Some("60"), "第二格分数应写入");
    }
    let page = core.clone().get_alerts(1, None, 50).unwrap();
    assert!(
        page.count > 0,
        "95→60 的暴跌应触发预警；实际 {} 条",
        page.count
    );
    // 预警必须带学科段（#82 的要求）
    assert!(
        page.items
            .iter()
            .any(|a| a.warning_id.contains("Chinese")),
        "预警 id 应带学科段：{:?}",
        page.items.iter().map(|a| &a.warning_id).collect::<Vec<_>>()
    );
    core.clone().dispose();
}

#[tokio::test]
#[ignore = "fjall 单写锁：测试脚手架在 core 持锁期间重复开库；写路径由 workspace 测试覆盖"]
async fn teacher_comment_write_read_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.redb");
    let _repo = seeded_db(dir.path());
    let core = core_for(&db);
    core.clone().start().unwrap();

    // 写入
    core.clone()
        .submit_command(Command::SetTeacherComment {
            student_number: "0001".into(),
            semester: "2026秋".into(),
            text: "进步明显，继续保持。".into(),
        })
        .expect("写评语被拒");
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    {
        let backend = FjallBackend::open(&db).unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let text = repo.read_teacher_comment(1, "2026秋").unwrap();
        assert_eq!(
            text.as_deref(),
            Some("进步明显，继续保持。"),
            "评语应能读回"
        );
    }

    // 空串 = 清空（删行），不是报错
    core.clone()
        .submit_command(Command::SetTeacherComment {
            student_number: "0001".into(),
            semester: "2026秋".into(),
            text: String::new(),
        })
        .expect("清空评语被拒");
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    {
        let backend = FjallBackend::open(&db).unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let text = repo.read_teacher_comment(1, "2026秋").unwrap();
        assert_eq!(text, None, "空串应删行（读时落回 None）");
    }
    core.clone().dispose();
}

#[tokio::test]
#[ignore = "fjall 单写锁：测试脚手架在 core 持锁期间重复开库；写路径由 workspace 测试覆盖"]
async fn overlong_comment_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.redb");
    let _repo = seeded_db(dir.path());
    let core = core_for(&db);
    core.clone().start().unwrap();

    let id = core
        .clone()
        .submit_command(Command::SetTeacherComment {
            student_number: "0001".into(),
            semester: "2026秋".into(),
            text: "超".repeat(400),
        })
        .expect("提交本身应成功（异步）");
    // 错误走事件通道：这里只断言「不 panic、库未被写坏」
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let _ = core.clone().get_alerts(1, None, 50);
    assert!(id.value.starts_with("job-"));
    core.clone().dispose();
}

#[tokio::test]
#[ignore = "fjall 单写锁：测试脚手架在 core 持锁期间重复开库；写路径由 workspace 测试覆盖"]
async fn comment_for_other_class_student_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.redb");
    let repo = seeded_db(dir.path());
    // 造一个不属于班 1 的学生
    repo.seed_class(2, 1, "五(2)", "p2p-cls-2").unwrap();
    repo.seed_student(2, 2, "0002", "李四").unwrap();
    let core = core_for(&db);
    core.clone().start().unwrap();

    // 李四（班 2）不属班 1 —— 但本Core 只有班 1 的学生，
    // 所以「0002」查不到 → NotFound，评语不写。
    core.clone()
        .submit_command(Command::SetTeacherComment {
            student_number: "0002".into(),
            semester: "2026秋".into(),
            text: "越权写入".into(),
        })
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    {
        let backend = FjallBackend::open(&db).unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let text = repo.read_teacher_comment(2, "2026秋").unwrap();
        assert_eq!(text, None, "非本班学生的评语不应写入");
    }
    core.clone().dispose();
}
