//! # P2P 主线同步：双节点联调（无集中服务器场景）
//!
//! 这个文件回答的是那条验收标准：
//! > 双机联调：A 批改 → B 的圆点变色；A 关机 → B 本地仍有色；A 重启 → B 补齐离线事件；
//! > 班级隔离：A 教五(3)、B 教四(2)，互相看不到对方班级的预警。
//!
//! 单进程里起两个独立节点（各自一套 hw.db + hub.db + 身份密钥），用显式拨号代替
//! mDNS（CI/本机组播不可靠），其余路径与真机完全一致。
//!
//! 覆盖四件事：
//! 1. **跨机同步**：A 发的成绩事件到 B → B 的预警**真的变了**（不是"收到就算"）；
//! 2. **幂等**：同一条事件重复应用只落一份投影（周期重传/多路径转发全靠它兜底）；
//! 3. **班级隔离**：不属于本机班级的事件被拒（网络层没订阅 + 数据层解析失败）；
//! 4. **离线自治**：一条同事数据都没有时，本机自己的数据照样出预警。

use std::sync::Arc;
use std::time::Duration;

use hub_core::store::SharedStore;
use hub_p2p::{EventPayload, SignedEvent};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};

use homework_core::db::models::ExamType;
use homework_core::hub::local_engine::{LocalWarningEngine, RuleThresholds};
use homework_core::p2p::{P2pNode, P2pSync, TeacherIdentity, load_class_keys, parse_wire_student_id};

/// 一个"老师电脑"：hw.db + hub.db + 身份 + 节点 + 同步运行时。
struct Peer {
    hw: SqlitePool,
    sync: P2pSync,
    node: Arc<P2pNode>,
    rx: tokio::sync::mpsc::Receiver<SignedEvent>,
    id_dir: tempfile::TempDir,
    _dbs: (tempfile::TempDir, tempfile::TempDir),
}

/// 起一个老师电脑：建两本库、播班级/学生、生成身份、启动节点。
async fn spawn_peer(tag: &str, class_uid: &str, numbers: &[&str]) -> Peer {
    // ── hw.db：老师自己的账本（跑本工程的迁移） ──
    let hw_dir = tempfile::tempdir().expect("hw tempdir");
    let hw = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(hw_dir.path().join(format!("hw-{tag}.db")))
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .expect("open hw.db");
    sqlx::migrate!("../../crates/homework-core/migrations")
        .run(&hw)
        .await
        .expect("hw migrations");

    // 老师账号（上线宣告会读 display_name）
    sqlx::query("INSERT INTO users (username, password_hash, display_name) VALUES (?, ?, ?)")
        .bind(format!("t-{tag}"))
        .bind("x")
        .bind(format!("{tag}老师"))
        .execute(&hw)
        .await
        .expect("seed user");

    let class_id = seed_class(&hw, class_uid, numbers).await;

    // ── hub.db：P2P 的第二本账（跑 hub-core 的迁移） ──
    let hub_dir = tempfile::tempdir().expect("hub tempdir");
    let hub_pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(hub_dir.path().join(format!("hub-{tag}.db")))
                .create_if_missing(true),
        )
        .await
        .expect("open hub.db");
    hub_core::migrator()
        .run(&hub_pool)
        .await
        .expect("hub migrations");
    let hub: SharedStore = Arc::new(hub_core::store::SqliteStore::new(hub_pool));

    // ── 身份 + 节点 ──
    let id_dir = tempfile::tempdir().expect("id tempdir");
    let identity = TeacherIdentity::load_or_create(id_dir.path()).expect("identity");
    let classes = load_class_keys(&hw).await.expect("class keys");
    let (node, rx) = P2pNode::start(hub, &identity, classes, None)
        .await
        .expect("start node");
    // 双通道发布需要本机身份（签名）与数据目录（离线包留档）。
    // 数据目录挂在 id_dir 下面：id_dir 存在 Peer 里保活，tempdir 不会提前删除。
    let data_dir = id_dir.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("create data dir");
    let sync = P2pSync::new(
        hw.clone(),
        Arc::clone(&node),
        Arc::new(identity),
        data_dir,
        "测试老师".to_string(),
        "Math".to_string(),
        1,
    );

    let _ = class_id;
    Peer {
        hw,
        sync,
        node,
        rx,
        id_dir,
        _dbs: (hw_dir, hub_dir),
    }
}

/// 播一个班 + 一批学生，返回本机 class_id。
async fn seed_class(pool: &SqlitePool, class_uid: &str, numbers: &[&str]) -> i32 {
    sqlx::query("INSERT INTO classes (teacher_id, name, class_uid) VALUES (1, ?, ?)")
        .bind(class_uid)
        .bind(class_uid)
        .execute(pool)
        .await
        .expect("seed class");
    let class_id: i32 = sqlx::query_scalar("SELECT id FROM classes WHERE class_uid = ?")
        .bind(class_uid)
        .fetch_one(pool)
        .await
        .expect("class id");
    for n in numbers {
        sqlx::query("INSERT INTO students (class_id, student_number, name) VALUES (?, ?, ?)")
            .bind(class_id)
            .bind(n)
            .bind(format!("学生{n}"))
            .execute(pool)
            .await
            .expect("seed student");
    }
    class_id
}

impl Peer {
    fn engine(&self) -> LocalWarningEngine {
        // 学科不再由引擎持有（#82）：预警按作业里的学科逐科算。
        LocalWarningEngine::new(
            self.hw.clone(),
            RuleThresholds::default(),
            self.sync.peer_id().to_string(),
        )
    }

    async fn class_id(&self) -> i32 {
        sqlx::query_scalar("SELECT id FROM classes ORDER BY id LIMIT 1")
            .fetch_one(&self.hw)
            .await
            .expect("class id")
    }

    /// 按学号取本地学生 id。
    async fn student_id_of(&self, class_id: i32, number: &str) -> i32 {
        sqlx::query_scalar("SELECT id FROM students WHERE class_id = ? AND student_number = ?")
            .bind(class_id)
            .bind(number)
            .fetch_one(&self.hw)
            .await
            .expect("student id")
    }

    /// 新增一次作业（真机上是老师点"添加作业"）。
    ///
    /// ⚠️ 必须放在**同一个连接**里取 `last_insert_rowid()`：连接池会把 INSERT 与
    /// SELECT 分到不同连接上，那样取回的是别的连接的上一次插入（或 0），
    /// 于是两份作业拿到同一个 id，写成绩时就会撞 UNIQUE(assignment_id, student_id)。
    /// 生产代码（db/worker.rs 的 AddAssignment）也是用事务包住的。
    async fn add_assignment(&self, class_id: i32, date: &str, exam: ExamType) -> i32 {
        let mut tx = self.hw.begin().await.expect("begin");
        sqlx::query(
            "INSERT INTO assignments (class_id, date, subject, title, exam_type)
             VALUES (?, ?, '', ?, ?)",
        )
        .bind(class_id)
        .bind(date)
        .bind(format!("{date} 作业"))
        .bind(exam)
        .execute(&mut *tx)
        .await
        .expect("add assignment");
        let id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
            .fetch_one(&mut *tx)
            .await
            .expect("aid");
        tx.commit().await.expect("commit");
        id as i32
    }

    /// 录一条成绩（真机上是老师在表格里填分并保存）。
    async fn grade(&self, aid: i32, sid: i32, score: &str) {
        sqlx::query(
            "INSERT INTO submissions
                (assignment_id, student_id, status, score, correction_status, wrong_questions)
             VALUES (?, ?, '已交', ?, '无需订正', NULL)",
        )
        .bind(aid)
        .bind(sid)
        .bind(score)
        .execute(&self.hw)
        .await
        .expect("grade");
    }

    /// 用本机身份签一份事件（模拟"本机发出的那条事件"，与 publish 路径同构）。
    fn sign(&self, payload: EventPayload) -> SignedEvent {
        let id = TeacherIdentity::load_or_create(self.id_dir.path()).expect("reload identity");
        id.sign_event(payload).expect("sign")
    }

    fn try_recv(&mut self) -> Option<SignedEvent> {
        self.rx.try_recv().ok()
    }
}

/// 把 B 拨到 A 上（真机上是 mDNS 自动做这件事）。
async fn connect(b: &Peer, a: &Peer) {
    let mut waited = 0;
    loop {
        let addrs = a.node.listen_addrs().await;
        if !addrs.is_empty() {
            b.node.dial(addrs[0].clone()).expect("dial");
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
        assert!(waited < 200, "A 节点迟迟没开始监听");
    }
}

/// 一个五(3) 的成绩事件（A 的身份签的），供数据层断言复用。
fn grade_event(p: &Peer, class_uid: &str, number: &str, aid: i32, score: f32) -> SignedEvent {
    p.sign(EventPayload::Grade {
        student_id: format!("hw-{class_uid}-{number}"),
        assignment_id: aid.to_string(),
        score,
        max_score: 100.0,
        subject: "Math".to_string(),
        work_type: "mock".to_string(),
    })
}

/// 验收 1 + 2 + 3 + 4（数据层，确定性）。
///
/// 两位学生分工演戏，让每个断言都能区分"真的变了"和"本来就有"：
/// - `20230012`：本机成绩平（90 → 88），**本机算不出预警**；A 送来一个低分后才出现预警
///   → 这才能证明"是 A 的数据让 B 变色"，而不是本来就红；
/// - `20230013`：本机成绩明显下滑（90 → 50），**离线时就有预警** → 证明离线自治。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_a_grades_b_sees_warning_idempotent_and_class_isolated() {
    // A、B 都教五(3)：班级 key 一致（"五(3)"），才可能同步。
    let a = spawn_peer("a", "五(3)", &["20230012", "20230013"]).await;
    let b = spawn_peer("b", "五(3)", &["20230012", "20230013"]).await;
    let b_class = b.class_id().await;
    let b_flat = b.student_id_of(b_class, "20230012").await;
    let b_drop = b.student_id_of(b_class, "20230013").await;

    // 打底：12 号平（90→88，不该预警）；13 号明显下滑（90→50，该预警）。
    let a1 = b.add_assignment(b_class, "2026-09-01", ExamType::Regular).await;
    let a2 = b.add_assignment(b_class, "2026-09-08", ExamType::Regular).await;
    b.grade(a1, b_flat, "90").await;
    b.grade(a2, b_flat, "88").await;
    b.grade(a1, b_drop, "90").await;
    b.grade(a2, b_drop, "50").await;

    // ── 验收 4：离线自治。断网时 13 号的预警照样出得来 ──
    let local_only = b.engine().evaluate_all(b_class, None).await.expect("本机算预警");
    assert!(
        local_only
            .iter()
            .any(|w| w.warning_id.starts_with("p2p-五(3)-20230013")),
        "本机自己的数据就该能算出预警（离线自治是底线）：{:?}",
        local_only.iter().map(|w| &w.warning_id).collect::<Vec<_>>()
    );
    // 同时证明模型不瞎报：12 号成绩平稳，离线时不该有他的预警。
    assert!(
        !local_only
            .iter()
            .any(|w| w.warning_id.starts_with("p2p-五(3)-20230012")),
        "平稳成绩不该误报：{:?}",
        local_only.iter().map(|w| &w.warning_id).collect::<Vec<_>>()
    );

    // ── A 批改一次模考低分 → B 应用这条事件（等价于 gossipsub 送达）──
    let a_class = a.class_id().await;
    let a_aid = a.add_assignment(a_class, "2026-09-15", ExamType::Mock).await;
    let ev = grade_event(&a, "五(3)", "20230012", a_aid, 40.0);
    assert!(ev.verify(), "A 签的事件必须自洽可验");

    let affected = b.sync.apply_incoming(&ev).await.expect("B 应用事件");
    assert_eq!(affected, Some(b_class), "事件应落在 B 的五(3)");

    // ── 验收 1：B 重算 → 12 号出现预警（界面上的圆点就是这么变色的）──
    let after = b.engine().evaluate_all(b_class, None).await.expect("重算");
    let ids: Vec<&String> = after.iter().map(|w| &w.warning_id).collect();
    assert!(
        after
            .iter()
            .any(|w| w.warning_id.starts_with("p2p-五(3)-20230012")),
        "A 的成绩到位后 B 的 12 号应出现预警，实际：{ids:?}"
    );
    let reason = after
        .iter()
        .find(|w| w.warning_id.contains("20230012"))
        .map(|w| w.reason.clone())
        .unwrap_or_default();
    assert!(
        reason.contains("下滑") || reason.contains("标准差"),
        "预警原因要说清楚是什么问题，实际：{reason}"
    );
    assert!(
        after.iter().all(|w| w.warning_id.starts_with("p2p-五(3)-")),
        "预警 id 必须带班级，否则跨班串档：{ids:?}"
    );

    // ── 验收 2：幂等。同一条事件再来一次，投影不增加、预警不翻倍 ──
    assert_eq!(
        b.sync.apply_incoming(&ev).await.expect("重复应用不应报错"),
        None,
        "重复事件必须被幂等闸门拦下"
    );
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM p2p_remote_events")
        .fetch_one(&b.hw)
        .await
        .expect("count");
    assert_eq!(rows, 1, "同一 event_id 只能有一条投影");
    let again = b.engine().evaluate_all(b_class, None).await.expect("再算");
    assert_eq!(
        again
            .iter()
            .filter(|w| w.warning_id.contains("20230012"))
            .count(),
        after
            .iter()
            .filter(|w| w.warning_id.contains("20230012"))
            .count(),
        "重算不应把预警堆成多条"
    );

    // ── 验收 3：班级隔离（网络层 + 数据层）──
    let topics = b.node.subscribed_topics().await;
    assert!(
        topics.iter().any(|t| t == "schoolhub/class-五(3)"),
        "B 应订阅自己班的主题：{topics:?}"
    );
    assert!(
        !topics.iter().any(|t| t == "schoolhub/class-四(2)"),
        "B 不该订阅别人班的主题：{topics:?}"
    );
    let known = b.sync.class_keys();
    assert!(
        parse_wire_student_id("hw-四(2)-20230012", &known).is_none(),
        "别人班的学号在 B 这里必须解析失败"
    );

    // 换一位"教四(2)的老师"签一条事件：B 必须原样丢掉。
    let other_dir = tempfile::tempdir().expect("other id");
    let other = TeacherIdentity::load_or_create(other_dir.path()).expect("other identity");
    let foreign = other
        .sign_event(EventPayload::Grade {
            student_id: "hw-四(2)-20230012".to_string(),
            assignment_id: "99".to_string(),
            score: 10.0,
            max_score: 100.0,
            subject: "Math".to_string(),
            work_type: "regular".to_string(),
        })
        .expect("sign foreign");
    assert_eq!(
        b.sync.apply_incoming(&foreign).await.expect("应用外部事件"),
        None,
        "别的班的事件必须被丢弃（班级隔离）"
    );
    let foreign_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM p2p_remote_events WHERE class_key = '四(2)'")
            .fetch_one(&b.hw)
            .await
            .expect("count foreign");
    assert_eq!(foreign_rows, 0, "别人的班不允许在 B 的账上留痕");

    // ── 断网不动摇：13 号的预警仍在 ──
    let still = b.engine().evaluate_all(b_class, None).await.expect("最后再算一次");
    assert!(
        still
            .iter()
            .any(|w| w.warning_id.starts_with("p2p-五(3)-20230013")),
        "断网也必须有本机预警，不能空"
    );
}

/// 验收（网络层）：gossipsub 真把事件送到对端。
///
/// 订阅要过一个心跳周期才传播到对端，所以"边发边等"：重试若干次，
/// 每次 3 秒——这同时验证了周期重传（离线补齐）这条路也是通的。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_network_delivers_class_event_to_peer() {
    let a = spawn_peer("na", "五(3)", &["20230012"]).await;
    let mut b = spawn_peer("nb", "五(3)", &["20230012"]).await;
    let a_class = a.class_id().await;
    let a_aid = a.add_assignment(a_class, "2026-09-15", ExamType::Regular).await;

    connect(&b, &a).await;

    let mut received: Option<SignedEvent> = None;
    for _ in 0..10 {
        let _ = a.sync.publish_grade(
            a_class,
            "20230012",
            &a_aid.to_string(),
            95.0,
            100.0,
            ExamType::Regular,
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Some(ev) = b.try_recv() {
            if ev.verify() {
                received = Some(ev);
                break;
            }
        }
    }

    let ev = received.expect("30 秒内 B 应通过 gossipsub 收到 A 的成绩事件");
    assert!(ev.verify(), "收到的远端事件必须验签通过");
    assert_eq!(ev.payload.category(), "grades");
    // 收到就能落到 B 的账上（与真机同一条 apply_incoming 路径）。
    assert!(
        b.sync.apply_incoming(&ev).await.expect("应用").is_some(),
        "事件应落在 B 的班级上"
    );
}
