//! # P2P 同机双进程端到端测试（7 个场景，全绿才算完成）
//!
//! 用 `std::process::Command` 启动两个 headless peer 子进程
//! （二进制路径由环境变量 `P2P_PEER_BIN` 提供；仓库当前没有 src/bin/p2p_peer.rs，
//! 不能再用编译期的 `CARGO_BIN_EXE_p2p_peer`），通过控制 HTTP API 驱动它们，验证 P2P 双通道：
//! - **通道 A**：TCP 范围扫描发现（无 mDNS/UDP）+ libp2p TCP/Noise + gossipsub；
//! - **通道 B**：离线事件包（共享目录 outbox → inbox 文件交换，`/sync_now` 手动触发）。
//!
//! 运行方式（默认 `cargo test` 不跑——已标 `#[ignore]`）：
//! ```bash
//! P2P_PEER_BIN=/path/to/p2p_peer \
//!   cargo test -p hub-p2p --test p2p_e2e -- --ignored --nocapture
//! ```
//! 建议加 `--test-threads=2`（场景相互独立，可少量并行；端口是范围自选的，不冲突）。
//!
//! 资源与安全边界：
//! - 每个 peer 用独立 `tempfile::TempDir` 作 `DATA_DIR`，**绝不碰真实 ./data**；
//! - 通道 B 的 `SYNC_FOLDER` 指向测试自建的共享 temp 目录；
//! - 控制端口从 `DATA_DIR/ctrl_port` 文件读取（peer 在 CTRL_PORT_RANGE 内自选）；
//! - 测试结束 `child.kill()` + `wait()`（Peer 的 Drop 兜底），TempDir Drop 自动清理。
//!
//! 场景一览（与任务书一一对应）：
//! 1. 发现：双方 `/peers` 互相出现（TCP 范围扫描，无 UDP/mDNS）；
//! 2. 同步：A 注入成绩 → B `/events` 收到 + `/warnings` 触发一致性预警；
//! 3. 班级隔离：A 发 class-9 事件 → B `/events` 不含；
//! 4. 离线追赶：kill B → A 发事件 → 同 DATA_DIR 重启 B → 补齐（持久化 + 重连追赶）；
//! 5. 幂等：相同 event_id 连发两次 → 只保留一条；
//! 6. 签名/拜占庭：篡改签名 / 陌生作者 → 拒绝且日志有 reject 记录；
//! 7. 通道 B 兜底：B 禁 TCP（`P2P_DISABLE_TCP=1`）→ 共享目录导入 → 重复导入幂等。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// headless peer 二进制路径（运行时可配置）。
///
/// 原设计用 `env!("CARGO_BIN_EXE_p2p_peer")` 编译期注入，但本仓库目前
/// **没有** `crates/hub-p2p/src/bin/p2p_peer.rs`（Cargo.toml 里还留着给它的
/// 依赖注释），Cargo 因此不会设置该变量，连 `#[ignore]` 的测试都在编译期
/// 失败（CI 实测：`cargo test --workspace --release` 报
/// `environment variable CARGO_BIN_EXE_p2p_peer not defined`）。
/// 改成运行时读取：默认测试不执行，需要跑时显式提供二进制路径。
fn peer_bin() -> Result<String> {
    std::env::var("P2P_PEER_BIN").context(
        "未设置 P2P_PEER_BIN：仓库当前没有 src/bin/p2p_peer.rs，请先提供编译好的 headless peer 二进制路径",
    )
}

/// 轮询节奏：500ms 一次。
const POLL: Duration = Duration::from_millis(500);
/// 各类等待上限（发现要等扫描轮 + gossipsub mesh 收敛；追赶要等 15s 周期重传）。
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const SYNC_TIMEOUT: Duration = Duration::from_secs(60);

// ===================== peer 进程句柄 =====================

/// 一个运行中的 headless peer 子进程。Drop 时 kill + wait，绝不留孤儿进程。
struct Peer {
    child: Child,
    base: String,
    log_path: PathBuf,
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Peer {
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// 启动一个 peer 并等它就绪（ctrl_port 文件出现 + /health 可达）。
///
/// `data_dir`：该 peer 的数据目录（测试用 TempDir，绝不碰真实 ./data）；
/// `sync`：通道 B 共享目录（None = 关闭通道 B）；
/// `extra`：额外环境变量（如 P2P_DISABLE_TCP=1）。
///
/// 就绪失败时打印子进程日志尾部，便于一眼定位。
async fn spawn_peer(
    name: &str,
    classes: &str,
    data_dir: &Path,
    sync: Option<&Path>,
    extra: &[(&str, &str)],
) -> Result<Peer> {
    std::fs::create_dir_all(data_dir).with_context(|| format!("建数据目录失败：{}", data_dir.display()))?;
    let log_path = data_dir.join("peer.log");
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let err = out.try_clone()?;

    let bin = peer_bin()?;
    let mut cmd = Command::new(&bin);
    cmd.env("PEER_NAME", name)
        .env("CLASS_TOPICS", classes)
        .env("DATA_DIR", data_dir)
        .env("RUST_LOG", "info")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    if let Some(s) = sync {
        cmd.env("SYNC_FOLDER", s);
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let child = cmd
        .spawn()
        .with_context(|| format!("spawn {name}（{bin}）失败"))?;

    // 1) 等控制端口文件（peer 在 CTRL_PORT_RANGE 内自选端口后落盘）。
    let port = wait_ctrl_port(data_dir).await?;
    // 2) 等 /health（hub.db 迁移 + swarm 启动）。
    let base = format!("http://127.0.0.1:{port}");
    wait_health(name, &base, &log_path).await?;

    Ok(Peer {
        child,
        base,
        log_path,
    })
}

/// 轮询 `DATA_DIR/ctrl_port`（最多 15s）。
async fn wait_ctrl_port(data_dir: &Path) -> Result<u16> {
    let path = data_dir.join("ctrl_port");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(s) = std::fs::read_to_string(&path) {
            if let Ok(port) = s.trim().parse::<u16>() {
                return Ok(port);
            }
        }
        if Instant::now() >= deadline {
            bail!("15s 内 {} 未出现（peer 启动失败？）", path.display());
        }
        tokio::time::sleep(POLL).await;
    }
}

/// 轮询 /health（最多 30s）；超时打印子进程日志尾部。
async fn wait_health(name: &str, base: &str, log_path: &Path) -> Result<Value> {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if let Ok(v) = get_json(&format!("{base}/health")).await {
            return Ok(v);
        }
        if Instant::now() >= deadline {
            let log = std::fs::read_to_string(log_path).unwrap_or_default();
            let tail: String = log.lines().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            bail!("{name} 30s 未就绪。子进程日志尾部：\n{tail}");
        }
        tokio::time::sleep(POLL).await;
    }
}

// ===================== HTTP 客户端（reqwest） =====================

/// GET，非 2xx 报错。
async fn get_json(url: &str) -> Result<Value> {
    let resp = reqwest::get(url)
        .await
        .with_context(|| format!("GET {url} 失败"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("GET {url} -> {status}: {text}");
    }
    serde_json::from_str(&text).with_context(|| format!("GET {url} 返回非 JSON: {text}"))
}

/// POST JSON，非 2xx 报错。
async fn post_json(url: &str, body: Value) -> Result<Value> {
    let client = reqwest::Client::new();
    let resp = client
        .post(url)
        .json(&body)
        .send()
        .await
        .with_context(|| format!("POST {url} 失败"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("POST {url} -> {status}: {text}");
    }
    serde_json::from_str(&text).with_context(|| format!("POST {url} 返回非 JSON: {text}"))
}

impl Peer {
    async fn get(&self, path: &str) -> Result<Value> {
        get_json(&self.url(path)).await
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value> {
        post_json(&self.url(path), body).await
    }

    /// /events 列表。
    async fn events(&self) -> Result<Vec<Value>> {
        Ok(self.get("/events").await?["events"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    /// /peers 列表。
    async fn peers(&self) -> Result<Vec<Value>> {
        Ok(self.get("/peers").await?["peers"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }
}

// ===================== 轮询 helper（避免时序假失败） =====================

/// 统一轮询（返回值版）：条件返回 Some(T) 即成功；每 500ms 一次，最多 `timeout`；
/// 超时返回 Err（先跑 `diag` 拿现场快照——哪个 peer 缺哪条 event_id 一目了然）。
async fn wait_for<T, F, Fut, D, DFut>(timeout: Duration, mut cond: F, mut diag: D) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
    D: FnMut() -> DFut,
    DFut: Future<Output = String>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = cond().await {
            return Ok(v);
        }
        if Instant::now() >= deadline {
            return Err(diag().await);
        }
        tokio::time::sleep(POLL).await;
    }
}

/// 统一轮询（布尔条件版）：每 500ms 一次，最多 `timeout`；超时 Err 带现场快照。
async fn wait_until<F, Fut, D, DFut>(timeout: Duration, mut cond: F, mut diag: D) -> Result<(), String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
    D: FnMut() -> DFut,
    DFut: Future<Output = String>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if cond().await {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(diag().await);
        }
        tokio::time::sleep(POLL).await;
    }
}

/// 现场快照：两个 peer 的 /peers 与 /events（超时诊断用——哪个 peer 缺哪条 event_id 一目了然）。
async fn snapshot_diag(a: &Peer, b: &Peer) -> String {
    let mut s = String::from("┌─ 现场快照 ─────────────────────────\n");
    for (name, p) in [("A", a), ("B", b)] {
        s.push_str(&format!("│ [{name}] peers: {}\n", pretty(&p.peers().await)));
        s.push_str(&format!("│ [{name}] events: {:?}\n", event_ids(&p.events().await)));
    }
    s.push_str("└────────────────────────────────────");
    s
}

fn pretty(v: &Result<Vec<Value>>) -> String {
    match v {
        Ok(list) => list
            .iter()
            .map(|p| {
                format!(
                    "{}({}/{})",
                    p["display_name"].as_str().unwrap_or("?"),
                    if p["trusted"] == json!(true) { "可信" } else { "陌生" },
                    if p["connected"] == json!(true) { "已连" } else { "未连" },
                )
            })
            .collect::<Vec<_>>()
            .join(", "),
        Err(e) => format!("读取失败: {e:#}"),
    }
}

fn event_ids(v: &Result<Vec<Value>>) -> Vec<String> {
    v.as_ref()
        .map(|list| {
            list.iter()
                .filter_map(|e| e["event_id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_else(|_| vec![format!("读取失败: {:?}", v.as_ref().err().map(|e| e.to_string()))])
}

// ===================== 断言：失败打印清晰 diff =====================

fn assert_event_present(peer: &str, event_id: &str, events: &[Value]) {
    if events.iter().any(|e| e["event_id"].as_str() == Some(event_id)) {
        println!("  ✅ {peer} 已有事件 {event_id}");
        return;
    }
    let ids: Vec<&str> = events.iter().filter_map(|e| e["event_id"].as_str()).collect();
    println!("  ❌ {peer} 缺少事件 {event_id}");
    println!("    ┌─ diff ─────────────────────────────");
    println!("    │  期望存在 : {event_id}");
    println!("    │  实际事件 : {ids:?}");
    println!("    └────────────────────────────────────");
    panic!("事件同步失败：{peer} 缺少 event_id={event_id}");
}

fn assert_event_absent(peer: &str, event_id: &str, events: &[Value]) {
    if !events.iter().any(|e| e["event_id"].as_str() == Some(event_id)) {
        println!("  ✅ {peer} 未出现事件 {event_id}（符合预期）");
        return;
    }
    panic!("隔离失败：{peer} 不应收到 event_id={event_id}");
}

// ===================== 场景搭建小工具 =====================

/// 双向 /trust：跳过 TOFU 弹窗（幂等，可重复调用）；返回双方 node_id。
async fn ensure_trust(a: &Peer, b: &Peer) -> Result<(String, String)> {
    let ha = a.get("/health").await?;
    let hb = b.get("/health").await?;
    a.post(
        "/trust",
        json!({
            "node_id": hb["node_id"],
            "pubkey": hb["pubkey"],
            "display_name": hb["display_name"],
        }),
    )
    .await?;
    b.post(
        "/trust",
        json!({
            "node_id": ha["node_id"],
            "pubkey": ha["pubkey"],
            "display_name": ha["display_name"],
        }),
    )
    .await?;
    Ok((
        ha["node_id"].as_str().unwrap_or_default().to_string(),
        hb["node_id"].as_str().unwrap_or_default().to_string(),
    ))
}

/// 标准成绩注入体：复合键 hw-{class_key}-{number} + exam_type（wire 名 work_type）。
fn grade_req(class_key: &str, number: &str, assignment: &str, score: f32, work_type: &str) -> Value {
    json!({
        "kind": "grade",
        "class_key": class_key,
        "student_number": number,
        "assignment_id": assignment,
        "score": score,
        "max_score": 100.0,
        "subject": "Math",
        "work_type": work_type,
    })
}

/// 等本 peer 的 /peers 里出现指定 node_id（trusted + connected）。
async fn wait_peer_connected(p: &Peer, node_id: &str) -> Result<(), String> {
    let want = node_id.to_string();
    wait_until(
        SYNC_TIMEOUT,
        move || {
            let want = want.clone();
            async move {
                matches!(
                    p.peers().await.ok().and_then(|list| list
                        .into_iter()
                        .find(|x| x["node_id"].as_str() == Some(want.as_str()))),
                    Some(x) if x["trusted"] == json!(true) && x["connected"] == json!(true)
                )
            }
        },
        move || async move { format!("等待 {node_id} 出现在 peers：{}", pretty(&p.peers().await)) },
    )
    .await
}

// ===================== 场景 1：发现 =====================

/// A、B 的 /peers 互相出现（trusted + connected）——证明 TCP 范围扫描发现生效，
/// 不依赖 UDP/mDNS（两个 peer 都 use_mdns=false，mDNS 一个包都不发）。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程，跑法：cargo test -p hub-p2p --test p2p_e2e -- --ignored"]
async fn e2e_1_discovery_over_tcp_scan() -> Result<()> {
    println!("\n========== 场景 1：TCP 范围扫描发现（无 mDNS） ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let a = spawn_peer("张老师", "class-3", dir_a.path(), None, &[]).await?;
    let b = spawn_peer("李老师", "class-2", dir_b.path(), None, &[]).await?;
    let (id_a, id_b) = ensure_trust(&a, &b).await?;
    println!("  ✅ 双向信任完成：A={id_a}");
    println!("                                  B={id_b}");

    wait_peer_connected(&a, &id_b).await.map_err(anyhow::Error::msg)?;
    println!("  ✅ A 的 /peers 出现 B（trusted+connected）");
    wait_peer_connected(&b, &id_a).await.map_err(anyhow::Error::msg)?;
    println!("  ✅ B 的 /peers 出现 A（trusted+connected）");

    // 发现记录必须带真实 IP（回环或局域网），而非 0.0.0.0——否则拨不出去。
    let found = a
        .peers()
        .await?
        .into_iter()
        .find(|p| p["node_id"].as_str() == Some(id_b.as_str()))
        .expect("上面刚等到过");
    let ip = found["ip"].as_str().unwrap_or_default();
    assert!(!ip.is_empty() && ip != "0.0.0.0", "发现的 IP 应真实可拨，实际：{ip}");
    println!("  ✅ 记录的对端 IP = {ip}（真实可拨）");
    Ok(())
}

// ===================== 场景 2：同步 + 预警 =====================

/// A 注入 4 条成绩（复合键 hw-class-3-20240101，exam_type 齐全）：
/// B /events 收到全部 event_id；B /warnings 由 hub-core 的 warning_model 触发
/// 一致性预警（作业均分 93.5 vs 考试均分 57.5，gap=36 > 阈值 30，强制 Medium）。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程"]
async fn e2e_2_sync_and_warning() -> Result<()> {
    println!("\n========== 场景 2：事件同步 + 远端预警 ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let sync = tempfile::tempdir()?;
    let a = spawn_peer("张老师", "class-3", dir_a.path(), Some(sync.path()), &[]).await?;
    let b = spawn_peer("李老师", "class-2", dir_b.path(), Some(sync.path()), &[]).await?;
    ensure_trust(&a, &b).await?;
    // B 补订 class-3：李老师同教这个班（现实场景 = 两位老师关注同一个班）。
    b.post("/subscribe", json!({ "class_key": "class-3" })).await?;
    println!("  ✅ B 已补订 class-3");

    let number = "20240101";
    let student_id = format!("hw-class-3-{number}");
    let tag = chrono::Utc::now().timestamp_millis();
    let scores = [
        ("regular", 55.0),
        ("regular", 60.0),
        ("homework", 95.0),
        ("homework", 92.0),
    ];
    let mut event_ids = Vec::new();
    for (i, (wt, score)) in scores.iter().enumerate() {
        let resp = a
            .post("/inject", grade_req("class-3", number, &format!("e2e-{tag}-{i}"), *score, wt))
            .await?;
        event_ids.push(resp["event_id"].as_str().unwrap_or_default().to_string());
    }
    println!("  ✅ A 已注入 4 条成绩事件（复合键 {student_id}，exam_type 齐全）");

    wait_until(
        SYNC_TIMEOUT,
        {
            let b = &b;
            let ids = event_ids.clone();
            move || {
                let ids = ids.clone();
                async move {
                    match b.events().await {
                        Ok(events) => ids.iter().all(|id| events.iter().any(|e| e["event_id"].as_str() == Some(id.as_str()))),
                        Err(_) => false,
                    }
                }
            }
        },
        || snapshot_diag(&a, &b),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    let events = b.events().await?;
    for id in &event_ids {
        assert_event_present("B", id, &events);
    }

    // 预警走 hub-core warning_model（唯一判定来源）。
    let warn = wait_for(
        SYNC_TIMEOUT,
        {
            let b = &b;
            let student = student_id.clone();
            move || {
                let student = student.clone();
                async move {
                    b.get("/warnings").await.ok().and_then(|body| {
                        body["warnings"].as_array()?.iter().find(|w| {
                            w["student_id"].as_str() == Some(student.as_str())
                                && w["signals"].as_array().is_some_and(|sigs| {
                                    sigs.iter().any(|s| s.as_str().is_some_and(|x| x.contains("[一致性]")))
                                })
                        }).cloned()
                    })
                }
            }
        },
        {
            let b = &b;
            move || async move { format!("等待 B 的 /warnings 出现一致性预警：{:?}", b.get("/warnings").await) }
        },
    )
    .await
    .map_err(anyhow::Error::msg)?;
    println!(
        "  ✅ B 预警触发：severity={} signal={}",
        warn["severity"].as_str().unwrap_or("?"),
        warn["signals"][0].as_str().unwrap_or("?")
    );
    assert_eq!(warn["severity"].as_str(), Some("Medium"), "一致性预警必须强制 Medium");
    let signal = warn["signals"][0].as_str().unwrap_or_default();
    assert!(signal.contains("建议关注作业独立性"), "措辞必须中性");
    assert!(!signal.contains("抄袭") && !signal.contains("作弊") && !signal.contains("代写"), "严禁定性词汇");
    Ok(())
}

// ===================== 场景 3：班级隔离 =====================

/// A 补订 class-9 并发事件；B 只订 class-2 —— B 的 /events 必须不含该 event_id
/// （topic 隔离：gossipsub 不投 + 通道 B 导入也按班级键过滤）。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程"]
async fn e2e_3_class_isolation() -> Result<()> {
    println!("\n========== 场景 3：班级隔离 ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let sync = tempfile::tempdir()?;
    let a = spawn_peer("张老师", "class-3", dir_a.path(), Some(sync.path()), &[]).await?;
    let b = spawn_peer("李老师", "class-2", dir_b.path(), Some(sync.path()), &[]).await?;
    ensure_trust(&a, &b).await?;
    a.post("/subscribe", json!({ "class_key": "class-9" })).await?; // 只有 A 订阅
    println!("  ✅ A 已补订 class-9（B 未订阅）");

    let tag = chrono::Utc::now().timestamp_millis();
    let resp = a
        .post("/inject", grade_req("class-9", "20240202", &format!("e2e-{tag}"), 40.0, "regular"))
        .await?;
    let event_id = resp["event_id"].as_str().expect("inject 返回 event_id").to_string();
    println!("  ✅ A 已注入 class-9 事件 {event_id}");

    // A 自己必须有（注入即落库）。
    wait_until(
        SYNC_TIMEOUT,
        {
            let a = &a;
            let id = event_id.clone();
            move || {
                let id = id.clone();
                async move { a.events().await.map(|es| es.iter().any(|e| e["event_id"].as_str() == Some(id.as_str()))).unwrap_or(false) }
            }
        },
        || snapshot_diag(&a, &b),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    println!("  ✅ A 自身已有该事件");

    // 给所有"错误送达路径"（15s 周期重传、1s 导入循环）留足时间，再断言 B 没有。
    tokio::time::sleep(Duration::from_secs(20)).await;
    let b_events = b.events().await?;
    assert_event_absent("B", &event_id, &b_events);
    println!("  ✅ 班级隔离生效：B 未收到 class-9 事件");
    Ok(())
}

// ===================== 场景 4：离线追赶 =====================

/// kill B → A 发事件（B 离线）→ 用**同一 DATA_DIR** 重启 B →
/// B 补齐离线期间的事件（重启后旧事件还在 = 持久化；离线事件到达 = 重连追赶，
/// 走 A 的 15s 周期重传）。此场景不配 SYNC_FOLDER，证明纯通道 A 也能补齐。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程"]
async fn e2e_4_offline_catchup_after_restart() -> Result<()> {
    println!("\n========== 场景 4：离线追赶（重启同一 DATA_DIR） ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?; // B 的数据目录：重启前后共用
    let b_path = dir_b.path().to_path_buf();

    let a = spawn_peer("张老师", "class-3", dir_a.path(), None, &[]).await?;
    let mut b1 = spawn_peer("李老师", "class-3", &b_path, None, &[]).await?;
    let (id_a, id_b) = ensure_trust(&a, &b1).await?;
    wait_peer_connected(&a, &id_b).await.map_err(anyhow::Error::msg)?;
    wait_peer_connected(&b1, &id_a).await.map_err(anyhow::Error::msg)?;
    println!("  ✅ 双方已连接");

    // 重启前的基线事件（B1 在线时注入，验证持久化）。
    let tag = chrono::Utc::now().timestamp_millis();
    let baseline = a
        .post("/inject", grade_req("class-3", "20240301", &format!("e2e-{tag}-base"), 70.0, "regular"))
        .await?;
    let baseline_id = baseline["event_id"].as_str().unwrap_or_default().to_string();
    wait_until(
        SYNC_TIMEOUT,
        {
            let b1 = &b1;
            let id = baseline_id.clone();
            move || {
                let id = id.clone();
                async move { b1.events().await.map(|es| es.iter().any(|e| e["event_id"].as_str() == Some(id.as_str()))).unwrap_or(false) }
            }
        },
        || snapshot_diag(&a, &b1),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    println!("  ✅ 基线事件 {baseline_id} 已同步到 B");

    // ── B 下线 ──
    b1.child.kill().context("kill B 失败")?;
    b1.child.wait()?;
    println!("  ✅ B 已下线（进程被 kill）");
    // 显式 drop：确认子进程回收，再重启。
    drop(b1);
    tokio::time::sleep(Duration::from_secs(1)).await;

    // B 离线期间 A 发事件。
    let offline = a
        .post("/inject", grade_req("class-3", "20240302", &format!("e2e-{tag}-offline"), 45.0, "quiz"))
        .await?;
    let offline_id = offline["event_id"].as_str().unwrap_or_default().to_string();
    println!("  ✅ B 离线期间 A 已注入事件 {offline_id}");

    // ── 同一 DATA_DIR 重启 B（身份/信任列表/hub.db 全部沿用）──
    let b2 = spawn_peer("李老师", "class-3", &b_path, None, &[]).await?;
    println!("  ✅ B 已用同一 DATA_DIR 重启（PeerId 不变，信任列表沿用）");

    // 补齐：基线事件还在（持久化）+ 离线事件到达（重连追赶，靠 A 的 15s 周期重传）。
    wait_until(
        Duration::from_secs(90),
        {
            let b2 = &b2;
            let ids = vec![baseline_id.clone(), offline_id.clone()];
            move || {
                let ids = ids.clone();
                async move {
                    b2.events().await.map(|es| {
                        ids.iter().all(|id| es.iter().any(|e| e["event_id"].as_str() == Some(id.as_str())))
                    }).unwrap_or(false)
                }
            }
        },
        || snapshot_diag(&a, &b2),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    let events = b2.events().await?;
    assert_event_present("B(重启后)", &baseline_id, &events);
    assert_event_present("B(重启后)", &offline_id, &events);
    println!("  ✅ 持久化 + 重连追赶全部生效");
    Ok(())
}

// ===================== 场景 5：幂等 =====================

/// 相同 event_id 连发两次（时间戳不同 → 签名不同，但 event_id 相同）：
/// A 与 B 的 /events 各只保留一条，不重复应用。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程"]
async fn e2e_5_idempotent_duplicate_event() -> Result<()> {
    println!("\n========== 场景 5：幂等去重 ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let sync = tempfile::tempdir()?;
    let a = spawn_peer("张老师", "class-3", dir_a.path(), Some(sync.path()), &[]).await?;
    let b = spawn_peer("李老师", "class-3", dir_b.path(), Some(sync.path()), &[]).await?;
    ensure_trust(&a, &b).await?;

    let event_id = uuid::Uuid::new_v4().to_string();
    let req = json!({
        "kind": "grade",
        "class_key": "class-3",
        "student_number": "20240404",
        "assignment_id": "e2e-idempotent",
        "score": 70.0,
        "max_score": 100.0,
        "subject": "Math",
        "work_type": "regular",
        "event_id": event_id,
    });
    let r1 = a.post("/inject", req.clone()).await?;
    let r2 = a.post("/inject", req).await?;
    println!(
        "  ✅ 同一 event_id 连发两次：{} / {}",
        r1["event_id"].as_str().unwrap_or("?"),
        r2["event_id"].as_str().unwrap_or("?")
    );

    wait_until(
        SYNC_TIMEOUT,
        {
            let (a, b) = (&a, &b);
            let id = event_id.clone();
            move || {
                let id = id.clone();
                async move {
                    let has = |es: &Vec<Value>| es.iter().any(|e| e["event_id"].as_str() == Some(id.as_str()));
                    a.events().await.map(|es| has(&es)).unwrap_or(false)
                        && b.events().await.map(|es| has(&es)).unwrap_or(false)
                }
            }
        },
        || snapshot_diag(&a, &b),
    )
    .await
    .map_err(anyhow::Error::msg)?;

    for (name, p) in [("A", &a), ("B", &b)] {
        let events = p.events().await?;
        let count = events
            .iter()
            .filter(|e| e["event_id"].as_str() == Some(event_id.as_str()))
            .count();
        if count != 1 {
            println!("  ❌ {name} 事件 {event_id} 出现 {count} 次（应为 1）");
            panic!("幂等失败：{name} 上 event_id={event_id} 出现 {count} 次");
        }
        println!("  ✅ {name} 仅保留 1 条（幂等去重生效）");
    }
    Ok(())
}

// ===================== 场景 6：签名 / 拜占庭 =====================

/// 两类伪造事件（只走通道 B 投放）：
/// - tampered：正常事件签名被篡改一个字节 → 验签失败；
/// - stranger：一次性密钥签名（自洽但不在信任名单）→ TOFU 拒绝。
/// 两个 peer 都必须拒绝（/events 不含），且日志有 reject 记录。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程"]
async fn e2e_6_byzantine_rejected() -> Result<()> {
    println!("\n========== 场景 6：签名 / 拜占庭拒绝 ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let sync = tempfile::tempdir()?;
    let a = spawn_peer("张老师", "class-3", dir_a.path(), Some(sync.path()), &[]).await?;
    let b = spawn_peer("李老师", "class-3", dir_b.path(), Some(sync.path()), &[]).await?;
    ensure_trust(&a, &b).await?;

    let tag = chrono::Utc::now().timestamp_millis();
    let tampered = a
        .post(
            "/inject_forged",
            json!({ "kind": "tampered", "class_key": "class-3", "student_number": "20240505",
                    "assignment_id": format!("e2e-{tag}-t"), "score": 99.0 }),
        )
        .await?;
    let stranger = a
        .post(
            "/inject_forged",
            json!({ "kind": "stranger", "class_key": "class-3", "student_number": "20240506",
                    "assignment_id": format!("e2e-{tag}-s"), "score": 99.0 }),
        )
        .await?;
    let tampered_id = tampered["event_id"].as_str().unwrap_or_default().to_string();
    let stranger_id = stranger["event_id"].as_str().unwrap_or_default().to_string();
    println!("  ✅ 已投放伪造包：篡改签名={tampered_id} 陌生作者={stranger_id}");

    // 给两个 peer 的导入循环（1s）留足时间；若隔离失效它们会出现在 /events。
    tokio::time::sleep(Duration::from_secs(10)).await;
    for (name, p) in [("A", &a), ("B", &b)] {
        let events = p.events().await?;
        assert_event_absent(name, &tampered_id, &events);
        assert_event_absent(name, &stranger_id, &events);
    }
    println!("  ✅ 两个 peer 都拒绝了伪造事件");

    // 日志必须有 reject 记录（两个 peer 扫同一 inbox，任一先扫到都算证据）。
    let logs = std::fs::read_to_string(&a.log_path).unwrap_or_default()
        + &std::fs::read_to_string(&b.log_path).unwrap_or_default();
    assert!(logs.contains("验签失败"), "日志应有'验签失败'的 reject 记录（篡改签名）");
    assert!(logs.contains("不在信任名单"), "日志应有'不在信任名单'的 reject 记录（陌生作者）");
    println!("  ✅ 拒绝记录已写入日志（验签失败 / 不在信任名单）");
    Ok(())
}

// ===================== 场景 7：通道 B 兜底 =====================

/// B 以 `P2P_DISABLE_TCP=1` 启动（TCP 发现/连接全禁，gossipsub 到不了 B）
/// → A 注入事件（离线包照写共享目录）→ B `/sync_now` 导入成功
/// → 把包放回 inbox 再 `/sync_now` → 幂等不重复。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "要 spawn 子进程"]
async fn e2e_7_channel_b_fallback() -> Result<()> {
    println!("\n========== 场景 7：通道 B（离线事件包）兜底 ==========");
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let sync = tempfile::tempdir()?;
    let a = spawn_peer("张老师", "class-3", dir_a.path(), Some(sync.path()), &[]).await?;
    let b = spawn_peer(
        "李老师",
        "class-3",
        dir_b.path(),
        Some(sync.path()),
        &[("P2P_DISABLE_TCP", "1")],
    )
    .await?;
    ensure_trust(&a, &b).await?;
    let health_b = b.get("/health").await?;
    assert_eq!(health_b["disable_tcp"], json!(true), "B 应处于禁 TCP 模式");
    println!("  ✅ B 已以 P2P_DISABLE_TCP=1 启动（gossipsub 无法到达 B）");

    let tag = chrono::Utc::now().timestamp_millis();
    let resp = a
        .post("/inject", grade_req("class-3", "20240606", &format!("e2e-{tag}"), 88.0, "homework"))
        .await?;
    let event_id = resp["event_id"].as_str().unwrap_or_default().to_string();
    println!("  ✅ A 已注入事件 {event_id}（离线包已写共享目录）");

    // B 导入：后台循环 1s 一扫，也会先到；这里显式 /sync_now 验证手动触发同样有效。
    tokio::time::sleep(Duration::from_secs(3)).await;
    let sync_resp = b.post("/sync_now", json!({})).await?;
    println!("  ✅ B /sync_now 返回：{sync_resp}");
    wait_until(
        SYNC_TIMEOUT,
        {
            let b = &b;
            let id = event_id.clone();
            move || {
                let id = id.clone();
                async move { b.events().await.map(|es| es.iter().any(|e| e["event_id"].as_str() == Some(id.as_str()))).unwrap_or(false) }
            }
        },
        || snapshot_diag(&a, &b),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    let events = b.events().await?;
    assert_event_present("B", &event_id, &events);
    println!("  ✅ 通道 B 兜底生效：TCP 全禁时事件仍经共享目录到达 B");

    // 重复导入仍幂等：把已归档的包放回 inbox，再 /sync_now，也只保留一条。
    let imported = sync.path().join("imported").join(format!("{event_id}.json"));
    assert!(imported.exists(), "导入成功的包应已归档到 imported/：{}", imported.display());
    std::fs::copy(&imported, sync.path().join("inbox").join(format!("{event_id}.json")))?;
    let sync2 = b.post("/sync_now", json!({})).await?;
    println!("  ✅ 重复 /sync_now 返回：{sync2}");
    assert!(
        sync2["import"]["duplicates"].as_u64().unwrap_or(0) >= 1,
        "第二次导入应上报 duplicates≥1：{sync2}"
    );
    let events = b.events().await?;
    let count = events
        .iter()
        .filter(|e| e["event_id"].as_str() == Some(event_id.as_str()))
        .count();
    if count != 1 {
        panic!("通道 B 幂等失败：重复导入后 B 上 event_id={event_id} 出现 {count} 次");
    }
    println!("  ✅ 重复导入幂等：仍只有 1 条");
    Ok(())
}
