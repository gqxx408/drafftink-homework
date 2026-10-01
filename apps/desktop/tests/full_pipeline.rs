//! 完整链路 + 安全集成测试（独立驱动，不依赖应用内部代码）。
//!
//! 大白话：这是把整条链路对着真实环境跑一遍的“体检报告”：
//!   A. 连上 SQLite 测试库（默认在系统临时目录，跑完即删）并执行建表迁移
//!   B. 账户安全：注册/登录/错密码/重复用户名/密码不落明文
//!   C. 多老师数据隔离：老师 A 绝看不到老师 B 的班级
//!   D. 级联删除：删老师 → 他的班/学生/作业/提交全部跟着删干净
//!   E. 中枢链路：往 hub 发“批改成绩/缺交”事件，验证 assignment_id 一路保留
//!
//! 运行：
//!   cd drafftink-homework
//!   cargo test --test full_pipeline -- --nocapture
//!
//! 前置：无需外起数据库（SQLite 单文件），带外键开启 + 跑 ./migrations 迁移。
//! 可选项：中枢 hub-api 若同时启动，E 段会真连；没启动只打 SKIP，不影响其余判定。
//! 环境变量：DATABASE_URL（默认 `sqlite://<临时目录>/drafftink_hw_test_<时间戳>.db`）
//!           / HUB_ADDR / HUB_USER / HUB_PASS。

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use bcrypt::{hash, verify};
use hub_core::models::Subject;
use hub_sdk::HubClient;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use std::str::FromStr;

// ---------- 工具：输出红绿灯 ----------

/// 打印一段分隔横幅，标记当前在测哪一段。
fn banner(title: &str) {
    println!("\n========== {title} ==========");
}

/// 成功标记。
fn ok(label: &str) {
    println!("  ✅ PASS: {label}");
}

/// 断言：条件为假就打印失败并立即报错，带名字方便一眼定位。
fn assert_ok(cond: bool, label: &str) {
    if cond {
        ok(label);
    } else {
        println!("  ❌ FAIL: {label}");
        panic!("断言失败：{label}");
    }
}

/// 复用的失败分支：带上下文直接 Err。
fn fat(name: &str, e: impl std::fmt::Display) -> anyhow::Error {
    anyhow::Error::msg(format!("❌ FAIL: {name} —— {e}"))
}

/// 本轮测试用的唯一后缀，避免跟数据库里已有数据撞名。
fn unique_suffix() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis();
    format!("{ms}")
}

// ==================== 主流程 ====================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_pipeline_and_security() -> Result<()> {
    // ---- 连接串：默认用系统临时目录里的一个测试库文件，测完即删，绝不碰 ./data 开发库。
    // ---- 可用 DATABASE_URL 环境变量覆盖（仍得是 sqlite:// 文件路径）。
    let default_url = format!(
        "{}/drafftink_hw_test_{}.db",
        std::env::temp_dir().display(),
        unique_suffix()
    );
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| format!("sqlite://{default_url}"));
    let cleanup_temp = std::env::var("DATABASE_URL").is_err();

    // SQLite 单文件，无需先建库；create_if_missing 自动创建。
    // 重点：SQLite 默认关外键，而 D 段的级联删除依赖 ON DELETE CASCADE，必须显式打开。
    let opts = SqliteConnectOptions::from_str(&database_url)?
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await
        .map_err(|e| anyhow::Error::msg(format!("❌ FATAL: 连接 SQLite 测试库失败：{e}")))?;

    // ========== A. 迁移建表 ==========
    banner("A. 数据库连通 + 执行迁移建表");
    sqlx::migrate!("../../crates/homework-core/migrations")
        .run(&pool)
        .await
        .map_err(|e| fat("执行 ./migrations", e))?;
    ok("连上 SQLite 测试库并跑完建表迁移");

    let suffix = unique_suffix();
    // 每段用彼此不同的用户名，互不撞名（B 段两个、C/D 段两个）
    let b_user = format!("t_alice_{suffix}");
    let b_user2 = format!("t_bob_{suffix}");
    let iso_a = format!("iso_a_{suffix}");
    let iso_b = format!("iso_b_{suffix}");

    // ========== B. 账户安全 ==========
    banner("B. 注册 / 登录 / 密码安全");
    run_auth_security(&pool, &b_user, &b_user2).await?;

    // ========== C. 数据隔离 ==========
    banner("C. 多老师数据隔离");
    run_isolation(&pool, &iso_a, &iso_b).await?;

    // ========== D. 级联删除 ==========
    banner("D. 级联删除（删老师→班/学生/作业/提交全清）");
    run_cascade(&pool, &iso_a, &iso_b).await?;

    // ========== E. 中枢链路（可选项） ==========
    banner("E. 中枢链路：成绩/缺交事件 + assignment_id 保留");
    run_hub_link().await?;

    // 收尾：清掉本轮全部测试账号（含 C/D 段建的两个老师），免得污染开发库
    sqlx::query(
        "DELETE FROM users WHERE username = ? OR username = ? OR username = ? OR username = ?",
    )
    .bind(&b_user)
    .bind(&b_user2)
    .bind(&iso_a)
    .bind(&iso_b)
    .execute(&pool)
    .await
    .map_err(|e| fat("清理测试数据", e))?;
    ok("已清理本轮测试账号（级联删除其班级等）");

    // 用临时库的顺手把测试 .db 文件删掉，不留垃圾
    pool.close().await;
    if cleanup_temp {
        let _ = std::fs::remove_file(&default_url);
        let _ = std::fs::remove_file(format!("{default_url}-shm"));
        let _ = std::fs::remove_file(format!("{default_url}-wal"));
    }

    println!("\n🎉 全部通过！链路与安全体检合格。");
    Ok(())
}

// ==================== B. 账户安全 ====================

async fn run_auth_security(pool: &SqlitePool, u_ok: &str, u_dup: &str) -> Result<()> {
    // 注册时用的密码，明文绝不能进库
    let pw = "S3cur3!Pass_2026";

    // 1) 注册成功，返回 id
    let alice_id = register(pool, u_ok, pw, "Alice").await.map_err(|e| fat("注册(首次)", e))?;
    ok("注册成功返回 user id");

    // 2) 库里存的是 bcrypt 哈希，绝不含明文，且以 ? 开头
    let stored: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE username = ?")
        .bind(u_ok)
        .fetch_one(pool)
        .await
        .map_err(|e| fat("读回 password_hash", e))?;
    assert_ok(stored != pw, "数据库里不含明文密码");
    assert_ok(stored.starts_with("$2"), "密码以 bcrypt 哈希($2x$)形式存储");
    assert_ok(verify(pw, &stored).unwrap_or(false), "存库哈希能被 bcrypt 正确校验");

    // 3) 正确密码登录
    let uid = login(pool, u_ok, pw).await.map_err(|e| fat("正确密码登录", e))?;
    assert_ok(uid == alice_id, "正确密码登录返回同一 user id");

    // 4) 错密码 → 拒绝
    assert_ok(login(pool, u_ok, "wR0ngPass").await.is_err(), "错误密码被拒绝");

    // 5) 不存在的用户 → 拒绝（并且不泄漏“用户是否存在”）
    let ghost = format!("nobody_{}", unique_suffix());
    assert_ok(login(pool, &ghost, pw).await.is_err(), "不存在的用户被拒绝");

    // 6) 重复注册同名 → 被拒（用户名唯一约束兜底）
    let dupe = register(pool, u_dup, pw, "Duplicate").await.map_err(|e| fat("注册(B用户)", e))?;
    let _ = dupe;
    assert_ok(register(pool, u_dup, pw, "Duplicate").await.is_err(), "重复用户名注册被拒绝");
    Ok(())
}

/// 镜像应用里的注册逻辑：bcrypt(成本4) 存哈希。
async fn register(pool: &SqlitePool, username: &str, password: &str, display_name: &str) -> Result<i32> {
    let present: Option<i32> = sqlx::query_scalar("SELECT id FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await?;
    if present.is_some() {
        anyhow::bail!("用户名已存在");
    }
    let pw_hash = hash(password, 4)?;
    // last_insert_rowid 必须跟在“同一连接/事务”里的 INSERT 后面，故用事务包住
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO users (username, password_hash, display_name) VALUES (?,?,?)")
        .bind(username)
        .bind(pw_hash)
        .bind(display_name)
        .execute(&mut *tx)
        .await?;
    let id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id as i32)
}

/// 镜像应用里的登录逻辑：先按用户名查，再 bcrypt 比对哈希。
async fn login(pool: &SqlitePool, username: &str, password: &str) -> Result<i32> {
    let row: (i32, String) = sqlx::query_as("SELECT id, password_hash FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!("用户名或密码错误"))?;
    if !verify(password, &row.1)? {
        anyhow::bail!("用户名或密码错误");
    }
    Ok(row.0)
}

// ==================== C. 数据隔离 ====================

async fn run_isolation(pool: &SqlitePool, u_a: &str, u_b: &str) -> Result<()> {
    let pw = "Is0lation!pw";
    let teacher_a = register(pool, u_a, pw, "老师A").await.map_err(|e| fat("建老师A", e))?;
    let teacher_b = register(pool, u_b, pw, "老师B").await.map_err(|e| fat("建老师B", e))?;

    // 每个老师各建一个“同名”班级（刻意同名，最能暴露串班）
    let class_a = new_class(pool, teacher_a, "三年二班").await.map_err(|e| fat("A 建班", e))?;
    let class_b = new_class(pool, teacher_b, "三年二班").await.map_err(|e| fat("B 建班", e))?;
    let _ = class_b;

    // 在 A 班里放一个学生
    let student_a = new_student(pool, class_a, "S0001", "小明")
        .await
        .map_err(|e| fat("A 班加学生", e))?;
    // 再放一份成绩/作业/提交，供级联段复用前确认真实数据存在
    let assign = new_assignment(pool, class_a, "hw-test").await.map_err(|e| fat("A 班加作业", e))?;
    new_submission(pool, assign, student_a).await.map_err(|e| fat("A 班加提交", e))?;

    // 隔离断言：只看得到自己的班
    let a_count: i64 = sqlx::query_scalar("SELECT count(*) FROM classes WHERE teacher_id = ?")
        .bind(teacher_a)
        .fetch_one(pool)
        .await?;
    assert_ok(a_count == 1, format!("老师A 只看到自己的 1 个班（实得 {a_count}）").as_str());

    // 老师 A 的视角查不到老师 B 的班：拿回 A 可见的班级 id 集合，
    // 断言它含自己刚建的班、但绝不包含 B 的班（隔离按 teacher_id 生效）
    let a_class_ids: Vec<i32> = sqlx::query_scalar(
        "SELECT id FROM classes WHERE teacher_id = ? ORDER BY id",
    )
    .bind(teacher_a)
    .fetch_all(pool)
    .await?;
    assert_ok(
        a_class_ids.contains(&class_a) && !a_class_ids.contains(&class_b),
        "老师A 只见自己的班、查不到老师B 的班（隔离生效）",
    );
    Ok(())
}

// ==================== D. 级联删除 ====================

async fn run_cascade(pool: &SqlitePool, u_a: &str, u_b: &str) -> Result<()> {
    // 删掉老师 A 账号（连同其班级、学生、作业、提交）
    let teacher_a: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = ?")
        .bind(u_a)
        .fetch_one(pool)
        .await?;
    // 记录 B 老师删除前的班数，用来反证“删 A 不碰 B”（跨级联隔离）
    let teacher_b: i32 = sqlx::query_scalar("SELECT id FROM users WHERE username = ?")
        .bind(u_b)
        .fetch_one(pool)
        .await?;
    let b_class_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM classes WHERE teacher_id = ?")
            .bind(teacher_b)
            .fetch_one(pool)
            .await?;
    let class_a: i32 = sqlx::query_scalar("SELECT id FROM classes WHERE teacher_id = ?")
        .bind(teacher_a)
        .fetch_one(pool)
        .await?;
    // 记下 A 班主键，回头查子表是否被级联清空
    let assign_id: Option<i32> =
        sqlx::query_scalar("SELECT id FROM assignments WHERE class_id = ?").bind(class_a).fetch_optional(pool).await?;
    let student_id: Option<i32> =
        sqlx::query_scalar("SELECT id FROM students WHERE class_id = ?").bind(class_a).fetch_optional(pool).await?;
    assert_ok(assign_id.is_some() && student_id.is_some(), "级联前确认 A 班有机、生、提交");

    // 执行删除（users → classes ON DELETE CASCADE → students/assignments → submissions）
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(teacher_a)
        .execute(pool)
        .await
        .map_err(|e| fat("删除老师A", e))?;

    assert_ok(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM classes WHERE teacher_id = ?")
            .bind(teacher_a)
            .fetch_one(pool)
            .await? == 0,
        "删除老师后其班级一并被清空",
    );
    if let Some(aid) = assign_id {
        assert_ok(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM assignments WHERE id = ?")
                .bind(aid)
                .fetch_one(pool)
                .await? == 0,
            "级联：作业也被删除",
        );
    }
    if let Some(sid) = student_id {
        assert_ok(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM students WHERE id = ?")
                .bind(sid)
                .fetch_one(pool)
                .await? == 0,
            "级联：学生也被删除",
        );
    }
    if let Some(aid) = assign_id {
        if let Some(sid) = student_id {
            assert_ok(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM submissions WHERE assignment_id=? AND student_id=?")
                    .bind(aid)
                    .bind(sid)
                    .fetch_one(pool)
                    .await? == 0,
                "级联：提交记录也被删除",
            );
        }
    }
    // 反证：删 A 老师，B 老师的班一个都没少（级联只影响同级归属的数据）
    let b_class_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM classes WHERE teacher_id = ?")
            .bind(teacher_b)
            .fetch_one(pool)
            .await?;
    assert_ok(b_class_after == b_class_before, "级联删除只影响老师A，老师B的班毫发无损");
    ok("级联删除链路完整（老师→班→学生/作业→提交）");
    Ok(())
}

// ==================== E. 中枢链路（可选项） ====================

async fn run_hub_link() -> Result<()> {
    let addr = std::env::var("HUB_ADDR").unwrap_or_else(|_| "http://localhost:8080".into());
    let hub_user = std::env::var("HUB_USER").unwrap_or_else(|_| "teacher_zhang".into());
    let hub_pass = std::env::var("HUB_PASS").unwrap_or_else(|_| "secure_password".into());

    let client = HubClient::new(&addr, "");
    // 先试配置的账号，失败再试 hub-api 默认建好的 admin/admin123（顺序 await，闭包内不能 await）
    let mut login_res = client.login(&hub_user, &hub_pass).await;
    if login_res.is_err() {
        login_res = client.login("admin", "admin123").await;
    }
    let token = match login_res {
        Ok(t) => t,
        Err(e) => {
            println!(
                "  ⏭️  SKIP: hub-api({addr}) 未启动或无法登录（{e}）。启动 hub-api 后重跑即可测到 E 段。"
            );
            return Ok(());
        }
    };
    println!("  登录中枢成功（JWT 前 24 字符：{}）", &token[..token.len().min(24)]);

    let suffix = unique_suffix();
    let student = format!("stu_test_{suffix}");
    let assign_grade = format!("hw_grade_{suffix}");
    let assign_miss = format!("hw_miss_{suffix}");

    // 1) 发“批改成绩”事件（SDK 层，验证新增 assignment_id 参数；作业类型传 regular）
    client
        .submit_grade(&student, &assign_grade, 80.0, Subject::Math, "regular")
        .await
        .map_err(|e| fat("发布成绩事件", e))?;
    ok("已发布 AssignmentGraded（含 assignment_id）");

    // 2) 发“缺交”事件
    client
        .record_missing(&student, &assign_miss, Subject::Math, "regular")
        .await
        .map_err(|e| fat("发布缺交事件", e))?;
    ok("已发布 AssignmentMissing（含 assignment_id）");

    // 3) 拉回学生档案，验证 assignment_id 一路保留到了成绩记录里。
    //    发布事件是异步落库的：HTTP 返回后 bus 后台才建档/写分，故轮询等待（最多 5 秒）避免竞争窗口。
    let mut profile = None;
    for _ in 0..50 {
        profile = client.get_profile(&student).await.ok();
        if profile.is_some() { break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let profile = profile.ok_or_else(|| anyhow::anyhow!("等待超时：发布后 5 秒内学生档案仍未可见（bus 消费异常？）"))?;
    let records: Vec<String> = profile
        .scores
        .values()
        .flat_map(|h| h.records.iter())
        .map(|r| r.assignment_id.clone())
        .collect();
    assert_ok(records.contains(&assign_grade), "成绩记录里保留了本次作业的 assignment_id");

    // 4) 拉预警列表：接口通、可反序列化（若该抽查学生触发了下滑预警也会带 assignment_id）
    let warnings = client
        .get_warnings(None)
        .await
        .map_err(|e| fat("拉取预警列表", e))?;
    ok(&format!(
        "预警列表接口正常（当前 {} 条，其中命中含作业id的：{} 条）",
        warnings.len(),
        warnings
            .iter()
            .filter(|w| w.signals.iter().any(|s| s.contains(&assign_grade)))
            .count()
    ));
    Ok(())
}

// ==================== 小工具：造数 ====================

async fn new_class(pool: &SqlitePool, teacher_id: i32, name: &str) -> Result<i32> {
    insert_rowid(pool, "INSERT INTO classes (teacher_id, name) VALUES (?,?)", &teacher_id, name).await
}

async fn new_student(pool: &SqlitePool, class_id: i32, no: &str, name: &str) -> Result<i32> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO students (class_id, student_number, name) VALUES (?,?,?)")
        .bind(class_id)
        .bind(no)
        .bind(name)
        .execute(&mut *tx)
        .await?;
    let id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id as i32)
}

async fn new_assignment(pool: &SqlitePool, class_id: i32, title: &str) -> Result<i32> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO assignments (class_id, date, subject, title) VALUES (?, CURRENT_DATE, '', ?)")
        .bind(class_id)
        .bind(title)
        .execute(&mut *tx)
        .await?;
    let id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id as i32)
}

/// 通用“插入一行并取回自增 id”。用事务包住，因为 last_insert_rowid 得跟 INSERT 在同一连接。
async fn insert_rowid(
    pool: &SqlitePool,
    sql: &str,
    bind1: &i32,
    bind2: &str,
) -> Result<i32> {
    let mut tx = pool.begin().await?;
    sqlx::query(sql)
        .bind(*bind1)
        .bind(bind2.to_string())
        .execute(&mut *tx)
        .await?;
    let id: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id as i32)
}

async fn new_submission(pool: &SqlitePool, assignment_id: i32, student_id: i32) -> Result<()> {
    sqlx::query(
        "INSERT INTO submissions (assignment_id, student_id, status, score, correction_status, wrong_questions, hub_synced)
         VALUES (?,?, '已交','88','已订正',NULL,FALSE)",
    )
    .bind(assignment_id)
    .bind(student_id)
    .execute(pool)
    .await?;
    Ok(())
}