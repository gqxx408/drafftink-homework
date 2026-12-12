//! 鉴权中间件：解析 Bearer JWT 并注入 UserClaims，配合角色守卫做权限控制。

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::RequestExt;
use axum::Json;
use axum_extra::headers::authorization::{Authorization, Bearer};
use axum_extra::TypedHeader;

use hub_core::auth::{UserClaims, jwt_secret, verify_and_extract_claims};
use hub_core::error::HubError;
use serde_json::json;

use crate::routes::AppState;

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response()
}

fn forbidden() -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" }))).into_response()
}

fn internal_error() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "internal server error" }))).into_response()
}

/// 校验 `Authorization: Bearer <token>` 且**该用户仍存在于数据库**，通过后把 UserClaims
/// 放入请求 extensions，供后续 handler（`Extension<UserClaims>`）与角色守卫读取。
///
/// 吊销语义：JWT 签名/过期通过后，再按 `claims.sub` 反查 Store 确认用户未被删除/停用；
/// 若已不存在则返回 401（基于数据库的真实吊销，token 无法复活被删用户）。
pub async fn auth_middleware(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let secret = match jwt_secret() {
        Ok(s) => s,
        // 密钥缺失属服务端配置错误（main 启动时已拒绝启动到达此处）。
        Err(_) => return internal_error(),
    };
    let auth = req
        .extract_parts::<TypedHeader<Authorization<Bearer>>>()
        .await;
    let claims = match auth {
        Ok(header) => verify_and_extract_claims(header.token(), &secret),
        Err(_) => Err(HubError::Unauthorized),
    };

    // 用户须仍存在才放行：签名有效但账号已被删除/停用 → 401（吊销）。
    let Ok(claims) = claims else {
        return unauthorized();
    };
    // 认证源与登录一致：PG 模式查 PG.users.username，中枢库模式查 user_exists。
    // 两边不同源时会把「PG 登录发的 sub」拿去中枢库查而误拒，故必须与 auth_source 同源。
    match crate::auth_source::principal_exists(&state, &claims.sub).await {
        Ok(true) => {
            req.extensions_mut().insert(claims);
            next.run(req).await
        }
        Ok(false) => unauthorized(),
        // 存储不可用时按失败处理（拒绝服务），避免放行.
        Err(_) => internal_error(),
    }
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