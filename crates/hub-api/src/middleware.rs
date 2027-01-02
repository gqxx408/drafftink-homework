//! 鉴权中间件：解析 Bearer JWT 并注入 UserClaims，配合角色守卫做权限控制。

use std::str::FromStr;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum::RequestExt;
use axum_extra::headers::authorization::{Authorization, Bearer};
use axum_extra::TypedHeader;

use drafftink_contracts::{AccessClaims, ActorRole};
use hub_core::auth::{jwt_secret, verify_and_extract_claims, UserClaims};
use hub_core::models::Role;
use serde_json::json;

use crate::routes::AppState;

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "unauthorized" })),
    )
        .into_response()
}

fn forbidden() -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" }))).into_response()
}

fn internal_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "error": "internal server error" })),
    )
        .into_response()
}

fn fallback_error(status: StatusCode) -> Response {
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        internal_error()
    } else {
        unauthorized()
    }
}

/// id token（contracts::AccessClaims）→ 中枢 UserClaims 的角色映射。
/// 中枢只有三种角色；学生/家长/教务等 id 角色无权访问中枢，映射为 None（401）。
fn id_to_user_claims(claims: AccessClaims) -> Option<UserClaims> {
    let role = match claims.role {
        ActorRole::Teacher => "Teacher",
        ActorRole::ClassTeacher => "HeadTeacher",
        ActorRole::SchoolAdmin => "Admin",
        _ => return None,
    };
    Some(UserClaims {
        sub: claims.sub,
        role: role.to_string(),
        subjects: claims.scope.subject_ids,
        class_ids: claims.scope.class_ids,
        // 业务代码不读此字段（有效期在共享客户端 validate_at 已强制），仅作占位。
        exp: claims.exp.max(0) as usize,
    })
}

/// HS256 回退通道（迁移期）。密钥缺失时按通道组合决定语义：
/// 配了 id 通道则密钥缺失不算配置错误（返回 401）；纯 HS256 模式是配置错误（500）。
fn hs_fallback(state: &AppState, token: &str) -> Result<UserClaims, StatusCode> {
    let secret = match jwt_secret() {
        Ok(s) => s,
        Err(_) => {
            return Err(if state.id_auth.is_some() {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            });
        }
    };
    verify_and_extract_claims(token, &secret).map_err(|_| StatusCode::UNAUTHORIZED)
}

/// 校验 `Authorization: Bearer <token>` 且**该用户仍存在于数据库**，通过后把 UserClaims
/// 放入请求 extensions，供后续 handler（`Extension<UserClaims>`）与角色守卫读取。
///
/// 双通道（P0 身份收敛，迁移期）：
/// 1. 配了 `id_auth` 时优先用共享 JWKS 客户端验 drafftink-id 的 RS256 token，
///    角色/数据域从 id 声明映射（受众绑定 + 有效期由共享客户端统一口径校验）；
/// 2. id 验签失败回退本地 HS256（存量 token 不是一夜之间能换完的）。
///
/// 吊销语义：任一跳通道签名/过期通过后，再按 `claims.sub` 反查确认用户未被删除/停用；
/// 若已不存在则返回 401（基于数据库的真实吊销，token 无法复活被删用户）。
pub async fn auth_middleware(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let Ok(header) = req
        .extract_parts::<TypedHeader<Authorization<Bearer>>>()
        .await
    else {
        return unauthorized();
    };
    let token = header.token().to_string();

    let mut claims = match state.id_auth.as_ref() {
        Some(id_auth) => match id_auth.verify_access_claims(&token).await {
            Ok(access) => match id_to_user_claims(access) {
                Some(c) => c,
                // id 角色不在中枢权限矩阵内 → 拒绝（不回退 HS256，避免降级绕过）。
                None => return unauthorized(),
            },
            Err(_) => match hs_fallback(&state, &token) {
                Ok(c) => c,
                Err(status) => return fallback_error(status),
            },
        },
        None => match hs_fallback(&state, &token) {
            Ok(c) => c,
            Err(status) => return fallback_error(status),
        },
    };

    // 用户须仍存在才放行：签名有效但账号已被删除/停用 → 401（吊销）。
    // 认证源与登录一致：PG 模式查 PG.users.username，中枢库模式查 user_exists。
    // 两边不同源时会把「PG 登录发的 sub」拿去中枢库查而误拒，故必须与 auth_source 同源。
    match crate::auth_source::principal_exists(&state, &claims.sub).await {
        Ok(true) => {}
        Ok(false) => return unauthorized(),
        // 存储不可用时按失败处理（拒绝服务），避免放行.
        Err(_) => return internal_error(),
    }

    // 学期边界 / 角色时间窗：在鉴权后统一解析生效角色，角色守卫与业务端点
    // 只能看到未过期任期；全部窗口过期则拒绝访问（403）。
    let claimed_role = Role::from_str(&claims.role).unwrap_or_default();
    match crate::semester::resolve(&state, &claims.sub, claimed_role).await {
        Ok(ctx) => {
            claims.role = ctx.effective_role.as_str().to_string();
            req.extensions_mut().insert(ctx);
        }
        Err(crate::semester::SemesterError::Expired) => return forbidden(),
        Err(crate::semester::SemesterError::Storage) => return internal_error(),
    }

    req.extensions_mut().insert(claims);
    next.run(req).await
}

async fn guard(req: Request, next: Next, allowed: &'static [&'static str]) -> Response {
    let claims = match req.extensions().get::<UserClaims>() {
        Some(c) => c,
        None => return forbidden(),
    };
    if allowed.contains(&claims.role.as_str()) {
        next.run(req).await
    } else {
        forbidden()
    }
}

/// 守卫：仅 Admin 可访问。
pub async fn require_admin(req: Request, next: Next) -> Response {
    guard(req, next, &["Admin"]).await
}

/// 守卫：HeadTeacher 或 Admin 可访问。
pub async fn require_head_or_admin(req: Request, next: Next) -> Response {
    guard(req, next, &["HeadTeacher", "Admin"]).await
}

/// 守卫：Teacher / HeadTeacher / Admin 可访问（如教师组卷导入题库）。
pub async fn require_teacher_or_admin(req: Request, next: Next) -> Response {
    guard(req, next, &["Teacher", "HeadTeacher", "Admin"]).await
}
