//! hub-api：校本数据流通中枢的 HTTP 服务入口（axum + SQLite + JWT + 动态规则）。
//! 负责迁移建表、初始化 admin、启动事件总线消费者，并启动 REST 服务。
//! 路由/处理器在 `lib`（`src/lib.rs`）中定义，二进制仅负责环境搭建与监听启动。
//! 迁移 refactor 的产物，日志系统（`init_logging`/`spawn_log_maintenance`）与本文件核心功能保持不变。

use hub_api::routes;
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::sync::Arc;

use hub_core::auth::hash_password;
use hub_core::event_bus::EventBus;
use hub_core::logging::{init_logging, shutdown_logging, spawn_log_maintenance};
use hub_core::models::{Role, User};
use hub_core::new_id;
use hub_core::store::{SharedStore, SqliteStore};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::net::TcpListener as TokioTcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 日志系统必须先于任何业务日志初始化（业务/审计分文件、按天轮转）。
    init_logging()?;
    // 后台日志维护：启动即压一次过期 .log 为 .gz，并删除超期文件（业务90/审计180天）。
    spawn_log_maintenance();

    // 启动配置落盘：把本次运行实际生效的传输/日志参数打进启动日志，便于运维在
    // 日志里核对「双栈降级」用的是哪种传输、日志保留/压缩窗口有没有按预期生效。
    // 字段值取自与 logging.rs / transport.rs 完全一致的环境变量与默认值。
    let transport_mode = std::env::var("HUB_TRANSPORT")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "both".to_string());
    let log_dir = match std::env::var("HUB_LOG_DIR")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        Some(d) => d,
        None => std::env::var_os("LOCALAPPDATA")
            .map(|p| {
                std::path::Path::new(&p)
                    .join("school-hub")
                    .join("logs")
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| "./logs".to_string()),
    };
    let env_days = |key: &str, default: u64| {
        std::env::var(key)
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(default)
    };
    tracing::info!(
        transport_mode = %transport_mode,
        log_dir = %log_dir,
        retention_days = env_days("HUB_LOG_RETENTION_DAYS", 90),
        audit_retention_days = env_days("HUB_AUDIT_RETENTION_DAYS", 180),
        compress_after_days = env_days("HUB_LOG_COMPRESS_AFTER_DAYS", 7),
        "启动配置"
    );

    // 安全：非 debug 构建必须显式提供 HUB_JWT_SECRET，否则拒绝启动
    // （debug 构建缺省时内部回退 dev-secret 并告警）。
    hub_core::jwt_secret().map_err(|e| anyhow::anyhow!("{}", e))?;

    // SQLite 文件路径（环境变量 HUB_DB_PATH，默认 school-hub.db）。
    // 用 SqliteConnectOptions::filename() 构造，而非 SqlitePool::connect(sqlite:...)
    // —— 后者走 URL 解析，会把 Windows 绝对路径（C:\...）误解析导致 "unable to open database file"。
    let db = std::env::var("HUB_DB_PATH").unwrap_or_else(|_| "school-hub.db".to_string());
    // 容忍可选的 sqlite: 前缀（手动剥离，避免 path 被当 URL 组件处理）。
    let db_file = db.strip_prefix("sqlite:").unwrap_or(&db);
    let opts = SqliteConnectOptions::new()
        .filename(db_file)
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await?;
    hub_core::migrator().run(&pool).await?;

    let store: SharedStore = Arc::new(SqliteStore::new(pool));
    init_admin_user(store.clone()).await?;

    // 业务权威库（C/S 迁移）：班级/学生/作业/提交的唯一权威副本。
    // 与中枢库 school-hub.db 分库：账号/JWT/预警在中枢，业务数据在本库。
    // 优先 HUB_PG_URL（生产 PG），否则 HUB_BUSINESS_DB_PATH（本地 SQLite 验证）。
    // 两者都未配 → None → 成绩端点 503，不静默降级到空数据。
    // 连接串只从环境变量读，口令不进代码/日志。
    let business = if let Ok(url) = std::env::var("HUB_PG_URL").map(|s| s.trim().to_string()) {
        if !url.is_empty() {
            let pool = sqlx::postgres::PgPoolOptions::new()
                .max_connections(10)
                .connect(&url)
                .await
                .map_err(|e| anyhow::anyhow!("PG 业务库连接失败：{}", e))?;
            // 幂等补列（users.role 等）——让存量库/新库都具备 C/S 统一账号所需的列。
            hub_api::pg_schema::ensure_all(&pool)
                .await
                .map_err(|e| anyhow::anyhow!("PG schema 补丁失败：{}", e))?;
            tracing::info!("业务权威库：PostgreSQL（schema 补丁已应用）");
            Some(hub_api::routes::BusinessDb::Pg(pool))
        } else {
            None
        }
    } else {
        match std::env::var("HUB_BUSINESS_DB_PATH") {
            Ok(p) if !p.trim().is_empty() => {
                let url = format!("sqlite://{}", p.trim().trim_start_matches("sqlite://"));
                Some(hub_api::routes::BusinessDb::Sqlite(
                    homework_core::db::init_db_at(&url)
                        .await
                        .map_err(|e| anyhow::anyhow!("业务库初始化失败：{}", e))?,
                ))
            }
            _ => {
                tracing::warn!("HUB_PG_URL / HUB_BUSINESS_DB_PATH 均未设置：成绩单端点返回 503");
                None
            }
        }
    };

    // 事件总线消费者：把事件聚合进 Store 并驱动规则引擎。
    let (bus, rx) = EventBus::new();
    {
        let store = store.clone();
        tokio::spawn(async move {
            EventBus::run(rx, store).await;
        });
    }

    // P0 身份收敛：ID_BASE_URL 配置即接入 id 验签通道（JWKS RS256，audience=homework）。
    // 未配置 → None，保持纯 HS256 旧行为。预热失败仅告警：首请求会自动刷新重试，
    // 且 HS256 回退通道仍可用（迁移期双通道）。
    let id_auth = match std::env::var("ID_BASE_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        Some(base) => {
            let issuer = std::env::var("ID_ISSUER").unwrap_or_else(|_| "drafftink-id".to_string());
            let audience = std::env::var("HUB_AUDIENCE").unwrap_or_else(|_| "homework".to_string());
            let verifier = drafftink_id_client::JwksVerifier::new(
                format!("{}/.well-known/jwks.json", base.trim_end_matches('/')),
                issuer,
                audience,
            );
            match verifier.refresh().await {
                Ok(()) => tracing::info!("id 验签通道就绪（JWKS 预热成功）"),
                Err(e) => tracing::warn!("id 验签通道预热失败，首请求将重试：{e}"),
            }
            Some(Arc::new(verifier))
        }
        None => {
            tracing::warn!("ID_BASE_URL 未设置：纯 HS256 模式（未接入统一身份）");
            None
        }
    };

    let app = routes::router_with_id_auth(store, bus, business, id_auth);

    // 监听地址（环境变量 HUB_ADDR，默认 127.0.0.1:8080）。
    // 用标准库 TcpListener 绑定并开启 SO_REUSEADDR 语义：
    // 即使端口处于 TIME_WAIT，程序也能立刻重新绑定，开发时无需等待。
    let addr: SocketAddr = std::env::var("HUB_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_string())
        .parse()
        .expect("Invalid HUB_ADDR");

    let std_listener = StdTcpListener::bind(addr)?;
    std_listener.set_nonblocking(true)?;
    let listener = TokioTcpListener::from_std(std_listener)?;

    tracing::info!("school-hub API listening on {}", addr);
    let res = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await;

    // 优雅关闭：显式 flush 所有 non_blocking 日志 writer，避免 Windows 进程退出丢缓冲日志。
    shutdown_logging();
    res?;
    Ok(())
}

/// 初始化默认管理员用户。
///
/// 口令不再硬编码，一律从环境变量 `HUB_ADMIN_PASSWORD` 读取（bcrypt 哈希后入库）。
/// - 未设置 → 打印错误并退出（exit 1），拒绝以弱口令兜底；
/// - 已设置 → 用 `upsert_user` 创建 admin；若已存在则用新口令轮换哈希。
///   任何地方都不打印口令明文。
async fn init_admin_user(store: SharedStore) -> anyhow::Result<()> {
    let password = std::env::var("HUB_ADMIN_PASSWORD")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    let Some(password) = password else {
        tracing::error!("环境变量 HUB_ADMIN_PASSWORD 未设置：无法初始化默认管理账户，拒绝启动");
        std::process::exit(1);
    };

    let user = User {
        id: new_id("user"),
        name: "admin".to_string(),
        password_hash: hash_password(&password)?,
        role: Role::Admin,
        subjects: Vec::new(),
        class_ids: Vec::new(),
    };
    store.upsert_user(&user).await?;
    tracing::info!("admin 用户就绪（口令来自 HUB_ADMIN_PASSWORD）");
    Ok(())
}
