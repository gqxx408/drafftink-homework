//! 鉴权与用户：JWT 生成/验证、HTTP 密码哈希校验。

use std::time::{Duration as StdDuration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{HubError, Result};

/// JWT 载荷：包含用户身份与角色、授权范围信息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserClaims {
    pub sub: String, // 用户 id
    pub role: String, // Teacher / HeadTeacher / Admin
    pub subjects: Vec<String>,
    pub class_ids: Vec<String>,
    pub exp: usize,
}

/// 从环境变量读取 JWT secret。
///
/// 安全策略：
/// - 生产（非 debug）构建：`HUB_JWT_SECRET` 未设置时返回错误，由调用方拒绝启动；
/// - debug 构建：允许回退到固定 `dev-secret`，但打印警告（绝不可用于生产）。
pub fn jwt_secret() -> Result<String> {
    match std::env::var("HUB_JWT_SECRET") {
        Ok(v) if !v.trim().is_empty() => Ok(v),
        _ => cfg_if_secret_missing(),
    }
}

#[cfg(debug_assertions)]
fn cfg_if_secret_missing() -> Result<String> {
    tracing::warn!("HUB_JWT_SECRET 未设置：debug 构建回退为 dev-secret（切勿用于生产）");
    Ok("dev-secret".to_string())
}

#[cfg(not(debug_assertions))]
fn cfg_if_secret_missing() -> Result<String> {
    Err(HubError::Auth(
        "HUB_JWT_SECRET 未设置：生产构建必须显式提供 JWT 密钥".to_string(),
    ))
}

/// 计算当前时间的 Unix 时间戳。
fn now_ts() -> usize {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(StdDuration::ZERO)
        .as_secs() as usize
}

/// 生成一个默认 24 小时有效的 UserClaims（可在生成后再修改）。
pub fn claims_for(sub: &str, role: &str, subjects: Vec<String>, class_ids: Vec<String>) -> UserClaims {
    UserClaims {
        sub: sub.to_string(),
        role: role.to_string(),
        subjects,
        class_ids,
        exp: now_ts() + 24 * 3600,
    }
}

/// 对密码做 bcrypt 哈希。
pub fn hash_password(password: &str) -> Result<String> {
    bcrypt::hash(password, bcrypt::DEFAULT_COST).map_err(|e| HubError::Auth(e.to_string()))
}

/// 校验明文密码与哈希是否匹配。
pub fn verify_password(password: &str, hash: &str) -> Result<bool> {
    bcrypt::verify(password, hash).map_err(|e| HubError::Auth(e.to_string()))
}

/// 签发 JWT（HS256）。
#[cfg(feature = "jwt")]
pub fn create_token(claims: &UserClaims, secret: &str) -> Result<String> {
    let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes());
    jsonwebtoken::encode(&jsonwebtoken::Header::default(), claims, &key)
        .map_err(|e| HubError::Auth(e.to_string()))
}

/// 验证 JWT 并返回载荷。
#[cfg(feature = "jwt")]
pub fn verify_token(token: &str, secret: &str) -> Result<UserClaims> {
    let key = jsonwebtoken::DecodingKey::from_secret(secret.as_bytes());
    let data = jsonwebtoken::decode::<UserClaims>(
        token,
        &key,
        &jsonwebtoken::Validation::default(),
    )
    .map_err(|e| HubError::Auth(e.to_string()))?;
    Ok(data.claims)
}

/// 校验 JWT 签名并返回载荷（等价于 `verify_token`，语义化命名供 handler 使用）。
#[cfg(feature = "jwt")]
pub fn verify_and_extract_claims(token: &str, secret: &str) -> Result<UserClaims> {
    verify_token(token, secret)
}

/// 仅解析 JWT 载荷（**不校验签名**），供没有密钥的客户端（如 hub-sdk）
/// 从 token 中读取 `sub`/`role` 等声明，勿用于信任边界。
#[cfg(feature = "jwt")]
pub fn claims_from_token_unverified(token: &str) -> Result<UserClaims> {
    let key = jsonwebtoken::DecodingKey::from_secret(&[]);
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    validation.insecure_disable_signature_validation();
    let data = jsonwebtoken::decode::<UserClaims>(token, &key, &validation)
        .map_err(|e| HubError::Auth(format!("invalid token: {e}")))?;
    Ok(data.claims)
}