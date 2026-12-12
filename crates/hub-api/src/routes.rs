//! 路由定义：把 HTTP 路径映射到 handler，并按需挂载鉴权中间件与角色守卫。

use axum::middleware;
use axum::routing::{get, post, put};
use axum::Router;
use axum::extract::DefaultBodyLimit;
use std::sync::Arc;

use hub_core::event_bus::EventBus;
use hub_core::store::SharedStore;

use crate::handlers;
use crate::middleware::{auth_middleware, require_admin, require_head_or_admin};
use crate::rate_limit::LoginLimiter;

/// 业务权威库连接：PostgreSQL（生产）/ SQLite（本地验证与测试）。
///
/// 两种 driver 实现同一个 `GradeStore` 端口，调用方按本枚举分支注入，
/// 业务语义（读快照 + 归属校验）保持一致。
#[derive(Clone)]
pub enum BusinessDb {
    Pg(sqlx::PgPool),
    Sqlite(sqlx::SqlitePool),
}

/// 全局共享状态：存储引用 + 事件总线 + 登录限流器 + 业务权威库。
#[derive(Clone)]
pub struct AppState {
    pub store: SharedStore,
    pub bus: EventBus,
    /// 登录失败限流（进程内，按 IP+用户名）。
    pub login_limiter: Arc<LoginLimiter>,
    /// 业务权威库：班级/学生/作业/提交。C/S 迁移后服务端持有。
    /// `None` = 未配置业务库，grade-snapshot 端点返回 503（不静默降级成本地空数据）。
    pub business: Option<BusinessDb>,
}

/// 构建应用的根路由。
///
/// 权限矩阵：
/// - `/api/auth/login`：公开
/// - `/api/students/*`、`/api/events`：需登录
/// - `/api/classes/:id/grade-snapshot`：需登录 + 业务库归属校验（C/S 权威读路径）
/// - `/api/warnings/*`：需 HeadTeacher 或 Admin
/// - `/api/rules/*`：需 Admin
pub fn router(store: SharedStore, bus: EventBus) -> Router {
    router_with_business(store, bus, None)
}

/// 带业务权威库的 router 构造。既有 `router()` 保留为不配业务库的版本（测试/兼容）。
pub fn router_with_business(
    store: SharedStore,
    bus: EventBus,
    business: Option<BusinessDb>,
) -> Router {
    let state = AppState {
        store,
        bus,
        login_limiter: Arc::new(LoginLimiter::new()),
        business,
    };
    // 鉴权中间件需要 Store 做「被删用户吊销」检查：用 with_state 绑定与最终一致的 AppState。
    let auth = middleware::from_fn_with_state(state.clone(), auth_middleware);

    let public = Router::new()
        .route("/api/auth/login", post(handlers::login))
        .route("/api/auth/register", post(handlers::register));

    let students = Router::new()
        .route("/api/students/:id/notes", post(handlers::add_note))
        .route("/api/students/:id/profile", get(handlers::get_profile))
        .route("/api/events", post(handlers::publish_event))
        .layer(auth.clone());

    // 注意 layering 顺序：axum 中最后 add 的 layer 位于最外层、最先执行，
    // 因此角色守卫要先 add（内层），auth 鉴权要后 add（外层），
    // 保证 auth 先校验 token 并注入 UserClaims，守卫随后才能读到 claims。
    // 成绩单读路径（C/S）：JWT 鉴权后由服务端权威业务库出快照。
    // 只挂 auth，不挂角色守卫——归属由 GradeStore 按 teacher_id 逐班校验（§6）。
    let classes = Router::new()
        .route(
            "/api/classes/:class_id/grade-snapshot",
            get(handlers::grade_snapshot),
        )
        .route(
            "/api/classes/:class_id/submissions",
            post(crate::write_handlers::save_submissions),
        )
        .route(
            "/api/classes/:class_id/students/import",
            post(crate::write_handlers::import_students),
        )
        .route(
            "/api/classes/:class_id/warnings",
            get(crate::write_handlers::class_warnings),
        )
        .layer(auth.clone());

    let warnings = Router::new()
        .route("/api/warnings", get(handlers::list_warnings))
        .route("/api/warnings/:id/ack", post(handlers::acknowledge_warning))
        .layer(middleware::from_fn(require_head_or_admin))
        .layer(auth.clone());

    let rules = Router::new()
        .route("/api/rules", get(handlers::list_rules).post(handlers::create_rule))
        .route(
            "/api/rules/:id",
            put(handlers::update_rule).delete(handlers::delete_rule),
        )
        .layer(middleware::from_fn(require_admin))
        .layer(auth.clone());

    Router::new()
        .merge(public)
        .merge(students)
        .merge(classes)
        .merge(warnings)
        .merge(rules)
        .layer(DefaultBodyLimit::max(5 * 1024 * 1024))
        .with_state(state)
}