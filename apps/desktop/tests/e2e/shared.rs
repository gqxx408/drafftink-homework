//! e2e 测试的公共工具：连库播种、拉取 SDK、断言打印、断网/恢复编排。
//!
//! 大白话：这是 4 个测试共用的一套“扳手工具箱”。老师/学生这些“账户和档案”
//! 走 `hub_core` 的 Store 直接写进股票中枢的 SQLite（模拟学校管理员预先配好）；
//! 一切运行期操作（登录、批改、拉预警、确认）都走 `hub_sdk::HubClient` 打真实 REST。

use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use hub_core::models::{Role, StudentId, StudentProfile, User};
use hub_core::store::{SqliteStore, Store};
use hub_sdk::HubClient;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};

/// 所有 e2e 数据都用的命名空间前缀，清理时一键清掉，绝不碰真实数据。
pub const NS: &str = "e2e-";

// ---------- 环境参数 ----------

pub fn hub_addr() -> String {
    std::env::var("HUB_ADDR").unwrap_or_else(|_| "http://localhost:8080".into())
}

pub fn db_path() -> String {
    std::env::var("HUB_E2E_DB_PATH").unwrap_or_else(|_| "./e2e-hub.db".into())
}

pub fn admin_user() -> String {
    std::env::var("HUB_ADMIN_USER").unwrap_or_else(|_| "admin".into())
}

pub fn admin_pass() -> String {
    std::env::var("HUB_ADMIN_PASSWORD").unwrap_or_else(|_| "admin123".into())
}

/// 用作容器编排（断网/恢复）的 hub-api 容器名；未设置或 docker 不可用 → 相关场景跳过。
pub fn e2e_container() -> Option<String> {
    std::env::var("E2E_CONTAINER").ok().filter(|s| !s.is_empty())
}

/// 本轮唯一后缀：时钟毫秒 + 自增序号，保证多轮、并行都不撞名。
pub fn suffix() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{ms}_{seq}")
}

// ---------- 输出：绿 ✅ / 失败 ❌（失败带 diff） ----------

fn paint(code: &str, s: &str) -> String {
    // 仅在显式开启时输出 ANSI 彩色，避免重定向日志被转义符污染。
    if std::env::var("E2E_COLOR").as_deref().ok() == Some("1") {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

pub fn ok(label: impl std::fmt::Display) {
    println!("  {} {}", paint("32", "✅"), label);
}

pub fn snip(label: impl std::fmt::Display) {
    println!("  ⏭️  {}", label);
}

/// 条件断言：通过 → 绿 ✅；失败 → 红色 ❌ 并 panic（带说明）。
pub fn assert_true(cond: bool, label: impl std::fmt::Display) {
    if cond {
        ok(label);
    } else {
        println!("  {} {}", paint("31", "❌"), label);
        panic!("断言失败：{label}");
    }
}

/// 等值断言：失败时打印 “期望 vs 实际” 的 diff，方便一眼定位。
pub fn assert_eq2<T: PartialEq + std::fmt::Debug + Send>(
    got: T,
    want: T,
    label: impl std::fmt::Display,
) {
    if got == want {
        ok(label);
    } else {
        println!("  {} {}", paint("31", "❌"), label);
        println!("    ┌─ diff ─────────────────────────────");
        println!("    │  实际 got : {got:?}");
        println!("    │  期望 want: {want:?}");
        println!("    └────────────────────────────────────");
        panic!("断言失败：{label}");
    }
}

// ---------- 连接 SQLite（播种 + 清理）----------

pub async fn open_pool() -> Result<SqlitePool> {
    let path = db_path();
    let opts = SqliteConnectOptions::new()
        .filename(&path)
        // hub-api 与测试进程同时读写同一份 SQLite：加 busy_timeout，碰上“数据库被锁”
        // 时稍等重试，而不是立刻报错（e2e 里这是正常抖动，不是真要升级到 PG）。
        .busy_timeout(Duration::from_secs(10));
    SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await
        .context(format!("打开中枢 SQLite 失败：{path}（hub-api 起来了吗？）"))
}

/// 播种一个老师账号（角色 + 负责班级）。role 决定他有权看谁的档案。
pub async fn seed_teacher(pool: &SqlitePool, name: &str, pass: &str, role: Role, classes: &[&str]) -> Result<()> {
    let store = SqliteStore::new(pool.clone());
    let user = User {
        id: hub_core::new_id("user"),
        name: name.to_string(),
        password_hash: hub_core::hash_password(pass)?,
        role,
        subjects: vec!["Math".into()],
        class_ids: classes.iter().map(|s| s.to_string()).collect(),
    };
    store.upsert_user(&user).await?;
    Ok(())
}

/// 播种一个学生档案：`id` 是学号，`class_id` 决定归属哪个班（None = 无班）。
pub async fn seed_student(pool: &SqlitePool, id: &str, class_id: Option<&str>) -> Result<()> {
    let store = SqliteStore::new(pool.clone());
    let p = StudentProfile {
        student_id: StudentId(id.to_string()),
        class_id: class_id.map(|s| s.to_string()),
        ..Default::default()
    };
    store.save_profile(&p).await?;
    Ok(())
}

/// 用 admin 账号清理本轮测试数据（指定的命名空间前缀）。
/// 先验证 admin 能登录中枢（证明是“管理员在清理”），再直连库删自己造的测试行。
/// 命名空间前缀唯一，所以多个 e2e 测试即使并行跑也互不影响。
pub async fn cleanup_ns(pool: &SqlitePool, ns: &str) -> Result<()> {
    let admin = HubClient::new(&hub_addr(), "");
    admin
        .login(&admin_user(), &admin_pass())
        .await
        .with_context(|| "管理员登录失败，无法清理测试数据")?;
    for sql in [
        "DELETE FROM warnings WHERE student_id LIKE ?",
        "DELETE FROM notes WHERE student_id LIKE ?",
        "DELETE FROM students WHERE id LIKE ?",
        "DELETE FROM users WHERE name LIKE ?",
    ] {
        sqlx::query(sql)
            .bind(format!("{ns}%"))
            .execute(pool)
            .await
            .context("清理测试数据失败")?;
    }
    Ok(())
}

// ---------- 轮询等待（事件总线是异步落库的，发完可能还没写进档案）----------

/// 用“异步闭包”轮询：每次都要 `await` 联网/查库，返回 `Ok(None)`=还没到位、
/// `Ok(Some(v))`=到位；最多 `secs` 秒。超时直接报标签，便于定位是哪一步卡住。
pub async fn wait_until<F, Fut, T>(label: &str, secs: u64, mut f: F) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Option<T>>>,
    T: std::fmt::Debug + Send,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    while tokio::time::Instant::now() < deadline {
        if let Some(v) = f().await? {
            return Ok(v);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err(anyhow!("等待超时（{secs}s）：{label}"))
}

// ---------- 断网/恢复编排 ----------

fn docker(ok: &'static str, args: &[&str]) -> Result<Output> {
    let out = Command::new("docker")
        .args(args)
        .output()
        .context("找不到 docker 命令（E2E_CONTAINER 相关场景将跳过）")?;
    if !out.status.success() {
        return Err(anyhow!(
            "docker {ok} 失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out)
}

/// 停掉 hub-api 容器（模拟断网）；docker 不可用则返回 Err（上层选择跳过）。
pub async fn stop_hub() -> Result<()> {
    let name = e2e_container().ok_or_else(|| anyhow!("未设置 E2E_CONTAINER"))?;
    docker("stop", &["stop", name.as_str()])?;
    Ok(())
}

/// 重启 hub-api 容器（模拟恢复网络）。
pub async fn start_hub() -> Result<()> {
    let name = e2e_container().ok_or_else(|| anyhow!("未设置 E2E_CONTAINER"))?;
    docker("start", &["start", name.as_str()])?;
    Ok(())
}

/// 探测中枢当前是否可登录（用于判断断网/恢复的边界）。
pub async fn hub_reachable() -> bool {
    HubClient::new(&hub_addr(), "")
        .login(&admin_user(), &admin_pass())
        .await
        .is_ok()
}