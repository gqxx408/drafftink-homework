//! # 生产级日志系统
//!
//! 满足网络安全等级保护对日志的要求：
//! - **可溯源**：所有日志携带 `trace_id`（源自 [`crate::trace`]），从事件诞生到落库、
//!   触发预警全程可串联；
//! - **三路文件**：业务 `hub.YYYY-MM-DD.log`、审计 `audit.YYYY-MM-DD.log`、P2P 网络
//!   `p2p.YYYY-MM-DD.log`，均按天轮转、JSON 格式；
//! - **保留 90 天+**：业务/P2P 默认 90 天，审计默认 180 天（合规更保险）；
//! - **过期自动压缩**：默认超过 7 天的 `.log` 自动 gzip 成 `.log.gz`，超过保留期的
//!   （含 `.gz`）自动删除 —— 由 [`spawn_log_maintenance`] 后台任务执行；
//! - 控制台输出人类可读日志（Windows 可用 `with_ansi(false)` 避免旧终端乱码）。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::Result;
use chrono::{Days, NaiveDate, Utc};
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::filter::FilterExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer; // `with_filter`（Layer trait 方法）

use crate::trace::current_trace_id;

/// 非阻塞 writer 的 worker guard 必须长期存活，否则后台写线程会退出、日志中断。
/// 用 `OnceLock` 在首次初始化时持有一份，程序存活期间不释放。
struct LogGuards {
    _biz: WorkerGuard,
    _audit: WorkerGuard,
    _p2p: WorkerGuard,
}

static GUARDS: OnceLock<LogGuards> = OnceLock::new();

/// 各类日志的独立 writer，供 `audit_log` / `shutdown_logging` 直接操作。
static BIZ_WRITER: OnceLock<NonBlocking> = OnceLock::new();
static AUDIT_WRITER: OnceLock<NonBlocking> = OnceLock::new();
static P2P_WRITER: OnceLock<NonBlocking> = OnceLock::new();

/// 解析出的日志目录（供维护任务复用）。
static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// 读取环境变量整数，解析失败回退默认值。
fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

/// 解析日志目录（Windows 适配）。
///
/// 优先级：`HUB_LOG_DIR` → `%LOCALAPPDATA%\school-hub\logs`（Windows）→ `./logs`。
fn resolve_log_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("HUB_LOG_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return Path::new(&local).join("school-hub").join("logs");
    }
    PathBuf::from("./logs")
}

/// 读取保留/压缩天数并兜底为至少 1 天，防止配 0 把日志全删。
fn env_days(key: &str, default: u64) -> i64 {
    (env_u64(key, default).max(1)) as i64
}

/// 是否在 Windows 下禁用 ANSI 彩色（旧终端/重定向会乱码或输出转义码）。
fn console_ansi() -> bool {
    use std::io::IsTerminal;
    // 只有终端才开颜色；非终端（如重定向到文件）关掉，避免夹带 ANSI 序列。
    std::io::stdout().is_terminal()
}

/// 初始化全局日志系统（**幂等**；重复调用直接返回 `Ok`，防止二次 `set_global_default` panic）。
///
/// 必须在 `main` 最开头、任何业务日志之前调用。日志目录不存在会自动创建。
/// 三路文件 appender 均按天轮转；级别由 `RUST_LOG`（默认 `info`）控制。
pub fn init_logging() -> Result<()> {
    if GUARDS.get().is_some() {
        return Ok(());
    }

    let log_dir = resolve_log_dir();
    std::fs::create_dir_all(&log_dir)?;

    // 目录含非 ASCII（Windows 文件名/路径编码风险）时告警。此时日志系统可能尚未就绪，
    // 但控制台层会把它打出来；放在 init 末尾再打即可生效。
    let non_ascii_dir = !log_dir.to_string_lossy().is_ascii();

    let retention = env_days("HUB_LOG_RETENTION_DAYS", 90) as usize;
    let audit_retention = env_days("HUB_AUDIT_RETENTION_DAYS", 180) as usize;

    // ---- 三路文件 appender：均按天轮转、JSON、无颜色 ----
    let build_appender = |prefix: &str| -> Result<(NonBlocking, WorkerGuard)> {
        let appender = Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix(prefix)
            .filename_suffix("log")
            .build(&log_dir)
            .map_err(anyhow::Error::from)?;
        Ok(tracing_appender::non_blocking(appender))
    };

    let (biz_writer, biz_guard) = build_appender("hub")?; // hub.YYYY-MM-DD.log
    let (audit_writer, audit_guard) = build_appender("audit")?; // audit.YYYY-MM-DD.log
    let (p2p_writer, p2p_guard) = build_appender("p2p")?; // p2p.YYYY-MM-DD.log

    // 全局级别由 RUST_LOG 控制（默认 info）。作为每个层的基过滤器与目标分流合并。
    let base_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    // 业务层：除 P2P 外的一切（审计走 audit_log 独立写入，不经此层）。
    // ⚠️ 两个文件层要能叠加（.with 依次包裹），各自的 fmt::Layer 必须保持**泛型于
    // Subscriber 类型**。用闭包/共享构建函数会令它们塌缩成同一个具体类型、无法 stack，
    // 因此这里直接把两层的 fmt::layer() 构建内联展开（而非复用一个 json_layer 闭包）。
    let biz_layer = tracing_subscriber::fmt::layer()
        .with_writer(biz_writer.clone())
        .with_ansi(false)
        .with_target(true)
        .with_file(false)
        .with_line_number(false)
        .json()
        .with_filter(
            base_filter.clone().and(tracing_subscriber::filter::filter_fn(
                |meta| !meta.target().starts_with("hub_p2p"),
            )),
        );
    // P2P 层：仅含 hub_p2p::node 等网络日志（节点发现/连接/gossipsub/传输类型）。
    let p2p_layer = tracing_subscriber::fmt::layer()
        .with_writer(p2p_writer.clone())
        .with_ansi(false)
        .with_target(true)
        .with_file(false)
        .with_line_number(false)
        .json()
        .with_filter(
            base_filter.clone().and(tracing_subscriber::filter::filter_fn(
                |meta| meta.target().starts_with("hub_p2p"),
            )),
        );

    // 控制台层：人类可读，Windows 下仅在真实终端才开颜色。
    // 用同一个 EnvFilter 作级别门控（而非当作独立 Layer 叠加），与上两个 Filtered
    // 文件层保持一致 —— 若同时把 EnvFilter 作为独立 Layer 又内嵌进 Filtered 层，
    // 会让两个 Filtered 层各自的 Subscriber 类型参数落入不同具体类型，触发
    // `Filtered<...>: Layer<...>` 不满足的编译错误。这里统一改为「每个层自带过滤器」。
    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stdout)
        .with_ansi(console_ansi())
        .with_target(true)
        .with_filter(base_filter.clone());

    tracing_subscriber::registry()
        .with(biz_layer)
        .with(p2p_layer)
        .with(stdout_layer)
        .try_init()
        .map_err(anyhow::Error::from)?;

    let _ = BIZ_WRITER.set(biz_writer);
    let _ = AUDIT_WRITER.set(audit_writer);
    let _ = P2P_WRITER.set(p2p_writer);
    let _ = LOG_DIR.set(log_dir);
    let _ = GUARDS.set(LogGuards {
        _biz: biz_guard,
        _audit: audit_guard,
        _p2p: p2p_guard,
    });

    if non_ascii_dir {
        tracing::warn!(
            "日志目录含非 ASCII 字符，Windows 下路径/文件名编码可能异常：{}",
            LOG_DIR.get().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
        );
    }
    tracing::info!(
        log_dir = %LOG_DIR.get().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        biz_retention_days = retention,
        audit_retention_days = audit_retention,
        "日志系统已初始化"
    );
    Ok(())
}

/// 记录一条**审计日志**（独立于业务日志，写入 `audit-*.log`，JSON 行）。
///
/// 参数：
/// - `event_type`：审计事件类型（login_success / login_failed / rule_* / warning_ack /
///   profile_access / note_write / event_publish / event_received / event_broadcast /
///   peer_connected / peer_disconnected 等）；
/// - `user_id`：操作人 / 伪作者 PeerId；`resource`：审计对象；
/// - `details`：JSON 化明细；`trace_id`：溯源 id，`None` 时取当前任务作用域内的 trace。
///
/// > **为什么每条都要显式 `flush()`？**
/// > `tracing_appender::non_blocking` 内部有缓冲，向文件写入是异步的；低频审计日志
/// > 可能长期滞留在内存缓冲里不落盘，进程异常退出时就会丢失（之前踩过的 bug）。
/// > 审计日志本就低频，逐条 flush 开销可忽略，但能保证每条必达磁盘。
pub fn audit_log(event_type: &str, user_id: &str, resource: &str, details: &str, trace_id: Option<&str>) {
    let Some(writer) = AUDIT_WRITER.get() else {
        return; // 未初始化时静默丢弃，保证库函数可安全调用。
    };
    let trace = trace_id
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .unwrap_or_else(current_trace_id);
    let record = serde_json::json!({
        "timestamp": Utc::now().to_rfc3339(),
        "event_type": event_type,
        "user_id": user_id,
        "resource": resource,
        "details": details,
        "trace_id": trace,
    });
    let mut line = record.to_string();
    line.push('\n');
    let mut w = writer.clone();
    let _ = w.write_all(line.as_bytes());
    let _ = w.flush();
}

// ===========================================================================
// 过期自动压缩 / 删除（核心新增）
// ===========================================================================

/// 从滚动文件名里解析出日志日期。
///
/// 支持 `hub.YYYY-MM-DD.log`、`audit.YYYY-MM-DD.log.gz` 等：剥掉前缀后前 10 位是日期。
fn parse_rolling_date(name: &str) -> Option<NaiveDate> {
    for prefix in ["hub.", "audit.", "p2p."] {
        if let Some(rest) = name.strip_prefix(prefix) {
            let date = &rest[..10.min(rest.len())];
            if rest.len() < 10 {
                return None;
            }
            return NaiveDate::parse_from_str(date, "%Y-%m-%d").ok();
        }
    }
    None
}

/// 把单个 `.log` 压缩成 `.log.gz` 并删除原文件。
fn gzip_file(path: &Path) -> std::io::Result<()> {
    let gz_path = path.with_extension("log.gz"); // hub.2026-01-01.log -> hub.2026-01-01.log.gz
    let mut input = std::fs::File::open(path)?;
    let output = std::fs::File::create(&gz_path)?;
    let mut encoder = flate2::write::GzEncoder::new(output, flate2::Compression::default());
    std::io::copy(&mut input, &mut encoder)?;
    encoder.finish()?;
    std::fs::remove_file(path)?;
    Ok(())
}

/// 压缩日期**早于** `cutoff` 的 `.log` 文件为 `.gz`；返回成功压缩数。
///
/// > **为什么必须跳过当天（以及 7 天内）的文件？**
/// > Windows 上 `tracing-appender` 的轮转 appender 会持有当天日志文件的句柄，
/// > 此时删除/重命名会因占用而失败。因此只压缩严格早于 `today - compress_after_days`
/// > 的文件 —— 当天的文件日期等于 `today`，天然满足 `>= cutoff` 被跳过。
fn compress_older_than(dir: &Path, compress_after_days: i64) -> usize {
    let cutoff = Utc::now().date_naive() - Days::new(compress_after_days.max(1) as u64);
    let mut compressed = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return compressed;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".log") {
            continue; // 只压缩未压缩的 .log（跳过 .log.gz 与其它文件）
        }
        let Some(date) = parse_rolling_date(&name) else {
            continue;
        };
        if date >= cutoff {
            continue; // 当天及近期文件保留，避免 Windows 文件占用
        }
        match gzip_file(&path) {
            Ok(()) => {
                compressed += 1;
                tracing::info!(file = %name, "日志已压缩为 .log.gz");
            }
            Err(e) => {
                tracing::warn!(file = %name, err = %e, "日志压缩失败，将于下次维护重试");
            }
        }
    }
    compressed
}

/// 删除日期**早于**保留期的 `.log` / `.log.gz`；返回删除数。
///
/// 审计文件用 `HUB_AUDIT_RETENTION_DAYS`（默认 180），其余用
/// `HUB_LOG_RETENTION_DAYS`（默认 90）。单文件失败仅告警，绝不 panic（Windows 句柄占用等）。
fn delete_expired(dir: &Path, biz_retention: i64, audit_retention: i64) -> usize {
    let today = Utc::now().date_naive();
    let mut deleted = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return deleted;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.ends_with(".log") || name.ends_with(".log.gz")) {
            continue;
        }
        let Some(date) = parse_rolling_date(&name) else {
            continue;
        };
        let retention = if name.starts_with("audit.") {
            audit_retention
        } else {
            biz_retention
        };
        let cutoff = today - Days::new(retention.max(1) as u64);
        if date >= cutoff {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                deleted += 1;
                tracing::info!(file = %name, retention_days = retention, "过期日志已删除");
            }
            Err(e) => {
                tracing::warn!(file = %name, err = %e, "过期日志删除失败，将于下次维护重试");
            }
        }
    }
    deleted
}

/// 执行一次压缩 + 删除的同步维护（可被测试直接调用）。
fn run_sync_maintenance(dir: &Path, biz_retention: i64, audit_retention: i64, compress_after: i64) {
    let compressed = compress_older_than(dir, compress_after);
    let deleted = delete_expired(dir, biz_retention, audit_retention);
    if compressed > 0 || deleted > 0 {
        tracing::info!(compressed, deleted, "日志维护完成");
    }
}

/// 启动后台日志维护任务：
/// - 启动时立即执行一次，之后每 `HUB_LOG_COMPRESS_INTERVAL_HOURS`（默认 24 小时）执行一次；
/// - 压缩超过 `HUB_LOG_COMPRESS_AFTER_DAYS`（默认 7）天的 `.log` 为 `.gz`；
/// - 删除超过保留期的 `.log` / `.log.gz`（业务/P2P 90 天，审计 180 天）。
///
/// 需在 Tokio 运行时内调用（`#[tokio::main]` 主函数中调用即可）。
/// 压缩/删除本身通过 `tracing::info!` 记录，便于审计维护行为。
pub fn spawn_log_maintenance() {
    let dir = LOG_DIR
        .get()
        .cloned()
        .unwrap_or_else(resolve_log_dir);
    let biz_retention = env_days("HUB_LOG_RETENTION_DAYS", 90);
    let audit_retention = env_days("HUB_AUDIT_RETENTION_DAYS", 180);
    let compress_after = env_days("HUB_LOG_COMPRESS_AFTER_DAYS", 7);
    let interval_hours = env_u64("HUB_LOG_COMPRESS_INTERVAL_HOURS", 24).max(1);

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_hours * 3600));
        // interval 首次 tick 立即返回 → 启动即执行一次，之后按间隔循环。
        loop {
            ticker.tick().await;
            run_sync_maintenance(&dir, biz_retention, audit_retention, compress_after);
        }
    });
}

/// 优雅关闭：显式 flush 所有 non_blocking writer（业务/审计/P2P）。
///
/// > **为什么需要显式 flush？**
/// > Windows 上进程退出时丢失 non_blocking 缓冲里的日志是常见问题。虽然 `LogGuards`
/// > drop 时会触发 worker 收尾，但主流程仍在异步写缓冲内；必须显式 flush 确保最后
/// > 一批日志在进程退出前落盘。请在 `main` 的退出路径调用。
pub fn shutdown_logging() {
    for writer in [BIZ_WRITER.get(), AUDIT_WRITER.get(), P2P_WRITER.get()]
        .into_iter()
        .flatten()
    {
        let mut w = writer.clone();
        let _ = w.flush();
    }
    // 注意：THREE 个 worker guard 存于 static，程序退出前不手动释放（statics 不能 take）。
    // 显式 flush 已确保缓冲内容落盘即可。
}

#[cfg(test)]
mod tests {
    use std::fs;
    // ⚠️ 不要在这里再 `use std::io::Write`：父模块第 13 行已经 use 过，
    // `use super::*` 会把它带进来，重复 import 会被 clippy 的 unused_imports 拦下
    // （`-D warnings` 下直接编译失败）。

    use super::*;

    /// 构造一个含 `name` 文件的临时日志目录，返回该文件路径。
    fn fixture_log(_tag: &str, name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(name);
        let mut f = fs::File::create(&path).expect("create log");
        f.write_all(b"{\"ts\":\"test\"}\n").expect("write");
        (dir, path)
    }

    /// 以今天的日期构造滚动文件名 `hub.YYYY-MM-DD.log`。
    fn today_log_name() -> String {
        format!("hub.{}.log", Utc::now().format("%Y-%m-%d"))
    }

    /// 构造 9 天前的滚动文件名。
    fn old_log_name() -> String {
        let old = Utc::now().date_naive() - Days::new(9);
        format!("hub.{}.log", old.format("%Y-%m-%d"))
    }

    #[test]
    fn test_trace_id_unique() {
        // 见 trace.rs：此处复用一个最小值断言，确保模块导出可用。
        let a = crate::trace::TraceId::new();
        let b = crate::trace::TraceId::new();
        assert_ne!(a, b);
    }

    #[test]
    fn test_trace_from_event_inherits() {
        let given = crate::trace::TraceId::new();
        assert_eq!(
            crate::trace::trace_from_event(Some(given.as_str())),
            given,
            "应继承来源 trace_id"
        );
        assert_ne!(
            crate::trace::trace_from_event(None),
            given,
            "无来源时应新建 trace_id"
        );
    }

    #[test]
    fn test_parse_rolling_date() {
        assert_eq!(
            parse_rolling_date("hub.2026-01-02.log"),
            Some(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap())
        );
        assert_eq!(
            parse_rolling_date("audit.2026-01-02.log.gz"),
            Some(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap())
        );
        assert_eq!(parse_rolling_date("p2p.2026-06-30.log"), Some(NaiveDate::from_ymd_opt(2026, 6, 30).unwrap()));
        assert_eq!(parse_rolling_date("something-else.txt"), None);
    }

    #[test]
    fn test_compress_creates_gz() {
        let (_dir, path) = fixture_log("compress", &old_log_name());
        assert!(path.exists());

        let compressed = compress_older_than(_dir.path(), 7);
        assert_eq!(compressed, 1, "旧日志应被压缩");

        let gz = path.with_extension("log.gz");
        assert!(gz.exists(), "应生成 .log.gz");
        assert!(!path.exists(), "原 .log 应被删除");
    }

    /// 验证**当天文件不被压缩**（Windows 文件占用保护）。
    #[test]
    fn test_skip_today_file() {
        let (_dir, path) = fixture_log("today", &today_log_name());
        assert!(path.exists());

        let compressed = compress_older_than(_dir.path(), 7);
        assert_eq!(compressed, 0, "当天文件不得被压缩");

        assert!(path.exists(), "当天 .log 应保留");
        assert!(!path.with_extension("log.gz").exists(), "不应生成 .gz");
    }

    #[test]
    fn test_delete_expired() {
        let dir = tempfile::tempdir().expect("tempdir");
        // 10 天前的审计日志（audit 保留 180 天 → 不应删）。用算出来的相对日期而非硬编码，
        // 避免测试随运行日期漂移（曾经硬编码 2026-01-01，后来超过了 180 天窗导致误删断言失败）。
        let recent_audit_date = Utc::now().date_naive() - Days::new(10);
        let recent_audit = dir
            .path()
            .join(format!("audit.{}.log", recent_audit_date.format("%Y-%m-%d")));
        fs::write(&recent_audit, "{}").unwrap();
        // 极早的业务日志（biz 保留 90 天 → 应删）。
        let very_old_biz_date = Utc::now().date_naive() - Days::new(200);
        let very_old_biz = dir
            .path()
            .join(format!("hub.{}.log", very_old_biz_date.format("%Y-%m-%d")));
        fs::write(&very_old_biz, "{}").unwrap();

        let deleted = delete_expired(dir.path(), 90, 180);
        assert!(recent_audit.exists(), "180 天内审计日志应保留");
        assert!(!very_old_biz.exists(), "超过 90 天业务日志应删除");
        assert_eq!(deleted, 1);
    }
}