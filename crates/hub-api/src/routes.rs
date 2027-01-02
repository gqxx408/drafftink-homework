//! 路由定义：把 HTTP 路径映射到 handler，并按需挂载鉴权中间件与角色守卫。

use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{get, post, put};
use axum::Router;
use std::sync::Arc;

use hub_core::event_bus::EventBus;
use hub_core::store::SharedStore;

use crate::handlers;
use crate::middleware::{
    auth_middleware, require_admin, require_head_or_admin, require_teacher_or_admin,
};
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
    /// P0 身份收敛：drafftink-id 的 JWKS 验签通道。
    /// `Some` 时鉴权中间件优先走 id RS256，失败回退 HS256（迁移期双通道）；
    /// `None` = 未接 id，保持纯 HS256 旧行为。
    pub id_auth: Option<Arc<drafftink_id_client::JwksVerifier>>,
    /// 可选的全校审计汇聚通道（id `/api/id/audit`）；本地只追加审计始终启用。
    pub audit_sink: Option<Arc<crate::audit::AuditSink>>,
}

/// 构建应用的根路由。
///
/// 权限矩阵：
/// - `/api/auth/login`：公开
/// - `/api/students/*`、`/api/events`：需登录
/// - `/api/classes/:id/grade-snapshot`：需登录 + 业务库归属校验（C/S 权威读路径）
/// - `/api/warnings/*`：需 HeadTeacher 或 Admin
/// - `/api/rules/*`、`/api/integration/events`：需 Admin
/// - `/api/itembank/import-by-ref`：需 Teacher / HeadTeacher / Admin
/// - `/api/audit`、`/api/role-assignments`：需 Admin（审计溯源与学期边界）
pub fn router(store: SharedStore, bus: EventBus) -> Router {
    router_with_business(store, bus, None)
}

/// 带业务权威库的 router 构造。既有 `router()` 保留为不配业务库的版本（测试/兼容）。
/// 不接 id 验签通道（纯 HS256），测试与旧部署路径使用。
pub fn router_with_business(
    store: SharedStore,
    bus: EventBus,
    business: Option<BusinessDb>,
) -> Router {
    router_with_id_auth(store, bus, business, None)
}

/// 带 id 验签通道的 router 构造（P0 身份收敛）。
/// `id_auth` 为 `Some` 时鉴权中间件优先用共享 JWKS 客户端验 id token，
/// 验签失败回退 HS256（迁移期双通道，见 `middleware::auth_middleware`）。
pub fn router_with_id_auth(
    store: SharedStore,
    bus: EventBus,
    business: Option<BusinessDb>,
    id_auth: Option<Arc<drafftink_id_client::JwksVerifier>>,
) -> Router {
    let state = AppState {
        store,
        bus,
        login_limiter: Arc::new(LoginLimiter::new()),
        business,
        id_auth,
        audit_sink: crate::audit::AuditSink::from_env().map(Arc::new),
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
        // 阶段 C1：知识点是全局科目树（只登录闸，无班级维度）。
        .route(
            "/api/knowledge-points/:id",
            get(crate::kp_comment_handlers::list_knowledge_points)
                .delete(crate::kp_comment_handlers::delete_knowledge_point),
        )
        .route(
            "/api/knowledge-points",
            post(crate::kp_comment_handlers::create_knowledge_point),
        )
        .layer(auth.clone());

    // 注意 layering 顺序：axum 中最后 add 的 layer 位于最外层、最先执行，
    // 因此角色守卫要先 add（内层），auth 鉴权要后 add（外层），
    // 保证 auth 先校验 token 并注入 UserClaims，守卫随后才能读到 claims。
    // 成绩单读路径（C/S）：JWT 鉴权后由服务端权威业务库出快照。
    // 只挂 auth，不挂角色守卫——归属由 GradeStore 按 teacher_id 逐班校验（§6）。
    let classes = Router::new()
        // 阶段 B：班级/学生/作业/提交 CRUD + 预警确认，桌面端 CP 模式数据源。
        .route(
            "/api/classes",
            get(crate::class_handlers::list_classes).post(crate::class_handlers::create_class),
        )
        .route(
            "/api/classes/:class_id",
            axum::routing::delete(crate::class_handlers::delete_class),
        )
        .route(
            "/api/classes/:class_id/students",
            get(crate::class_handlers::list_students),
        )
        .route(
            "/api/classes/:class_id/assignments",
            get(crate::class_handlers::list_assignments)
                .post(crate::class_handlers::create_assignment),
        )
        .route(
            "/api/classes/:class_id/submissions",
            get(crate::class_handlers::get_submissions)
                .post(crate::write_handlers::save_submissions),
        )
        .route(
            "/api/warning-ack",
            post(crate::class_handlers::acknowledge_class_warning),
        )
        .route(
            "/api/classes/:class_id/grade-snapshot",
            get(handlers::grade_snapshot),
        )
        .route(
            "/api/classes/:class_id/students/import",
            post(crate::write_handlers::import_students),
        )
        // 阶段 C1：教师评语（带班级归属闸）
        .route(
            "/api/classes/:class_id/comments",
            get(crate::kp_comment_handlers::list_class_comments),
        )
        .route(
            "/api/classes/:class_id/comments/:student_id",
            get(crate::kp_comment_handlers::get_teacher_comment)
                .post(crate::kp_comment_handlers::save_teacher_comment),
        )
        // 阶段 C2：错题库/复习/热力图（班级粒度）
        .route(
            "/api/classes/:class_id/review-queue",
            get(crate::mistake_handlers::get_review_queue),
        )
        .route(
            "/api/classes/:class_id/heatmap",
            get(crate::mistake_handlers::get_class_heatmap),
        )
        // 学生粒度：掌握度
        .route(
            "/api/students/:id/mastery",
            get(crate::mistake_handlers::get_student_mastery),
        )
        // 错题录入与复习重做（动作型）
        .route(
            "/api/wrong-questions",
            post(crate::mistake_handlers::add_wrong_question),
        )
        .route(
            "/api/reviews/:id/redo",
            post(crate::mistake_handlers::record_redo),
        )
        .route(
            "/api/classes/:class_id/warnings",
            get(crate::write_handlers::class_warnings),
        )
        // 阶段 D：订正追踪汇总
        .route(
            "/api/classes/:class_id/correction-summary",
            get(crate::class_handlers::correction_summary),
        )
        .layer(auth.clone());

    let warnings = Router::new()
        .route("/api/warnings", get(handlers::list_warnings))
        .route("/api/warnings/:id/ack", post(handlers::acknowledge_warning))
        .layer(middleware::from_fn(require_head_or_admin))
        .layer(auth.clone());

    let rules = Router::new()
        .route(
            "/api/rules",
            get(handlers::list_rules).post(handlers::create_rule),
        )
        .route(
            "/api/rules/:id",
            put(handlers::update_rule).delete(handlers::delete_rule),
        )
        .layer(middleware::from_fn(require_admin))
        .layer(auth.clone());

    let integration = Router::new()
        .route(
            "/api/integration/events",
            post(crate::integration::ingest_external_event),
        )
        .layer(middleware::from_fn(require_admin))
        .layer(auth.clone());

    let itembank = Router::new()
        .route(
            "/api/itembank/import-by-ref",
            post(crate::itembank_import::import_by_ref),
        )
        .route(
            "/api/itembank/items",
            get(crate::itembank_import::list_local_items),
        )
        .route(
            "/api/exchange/packages",
            post(crate::homework_exchange::build_package),
        )
        .route(
            "/api/exchange/results",
            post(crate::homework_exchange::ingest_results),
        )
        .layer(middleware::from_fn(require_teacher_or_admin))
        .layer(auth.clone());

    let audit = Router::new()
        .route("/api/audit", get(crate::audit::list_audit_handler))
        .route(
            "/api/role-assignments",
            get(crate::semester::list_assignments_handler)
                .post(crate::semester::create_assignment_handler),
        )
        .route(
            "/api/role-assignments/:id",
            axum::routing::delete(crate::semester::delete_assignment_handler),
        )
        .layer(middleware::from_fn(require_admin))
        .layer(auth.clone());

    Router::new()
        .merge(public)
        .merge(students)
        .merge(classes)
        .merge(warnings)
        .merge(rules)
        .merge(integration)
        .merge(itembank)
        .merge(audit)
        .layer(DefaultBodyLimit::max(5 * 1024 * 1024))
        .with_state(state)
}
