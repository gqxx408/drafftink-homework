//! 认证源：C/S 统一后，PG 业务库是账号的唯一权威（配了 HUB_PG_URL 时）。
//!
//! 两套模式：
//! - **PG 模式**（配了业务 PG）：登录查 `PG.users.username` + bcrypt，
//!   JWT `sub = username`（与服务端 grade/write 端点的 `WHERE username=$1` 对齐），
//!   role 取 `users.role`（Teacher/HeadTeacher/Admin，由 pg_schema 幂等补齐）。
//!   非法 role 值回落 Teacher 并记 warn（fail-safe，不让脏数据阻断登录）。
//! - **中枢库模式**（未配 PG，旧单机/测试）：查 `school-hub.db` users，
//!   `sub = user.id`，保留原有 role/subjects/class_ids claims。
//!
//! 关键：`sub` 在不同模式下语义不同（PG=username，中枢库=user.id），
//! 但**同一次部署内只有一个认证源**，不会混用——`principal_exists` 与登录用同一判断。
//! 这样服务端业务端点可直接用 `sub` 查 PG username，不需要绑定表。

use std::str::FromStr;

use hub_core::models::{Role, User};

use crate::routes::{AppState, BusinessDb};

/// 认证后的身份信息，用来生成 JWT claims。
pub struct AuthIdentity {
    pub sub: String,
    pub role: String,
    pub subjects: Vec<String>,
    pub class_ids: Vec<String>,
    /// 业务库里的用户主键（PG 模式 = users.id；中枢库模式 = None）。
    /// 桌面端 CP 登录用它当 UserDto.id，替代历史上的「本地影子账号 id」。
    pub user_id: Option<i32>,
}

/// 当前是否处于 PG 认证模式（配了 PG 业务库）。
pub fn is_pg_mode(state: &AppState) -> bool {
    matches!(state.business, Some(BusinessDb::Pg(_)))
}

/// 按用户名校验口令。返回 `Ok(Some(identity))` 成功、`Ok(None)` 用户名不存在或口令错、
/// `Err(...)` 存储/哈希异常（调用方映射为 500）。
pub async fn authenticate(
    state: &AppState,
    username: &str,
    password: &str,
) -> anyhow::Result<Option<AuthIdentity>> {
    match state.business.as_ref() {
        Some(BusinessDb::Pg(pool)) => {
            // role 一并取出：require_admin 守卫按 JWT claim 比对（middleware::guard）。
            // 列由 pg_schema::ensure_user_role 保证存在；仍做解析容错，避免脏数据让登录 500。
            let row: Option<(i32, String, String)> = sqlx::query_as(
                "SELECT id, password_hash, role FROM users WHERE username = $1",
            )
            .bind(username)
            .fetch_optional(pool)
            .await?;
            let Some((uid, hash, role_raw)) = row else {
                return Ok(None);
            };
            // bcrypt 校验失败（口令错）与哈希损坏都按认证失败处理，不回显原因（§6）。
            let ok = bcrypt::verify(password, &hash).unwrap_or(false);
            if !ok {
                return Ok(None);
            }
            let role = parse_pg_role(&role_raw);
            Ok(Some(AuthIdentity {
                sub: username.to_string(),
                role: role.as_str().to_string(),
                subjects: vec![],
                class_ids: vec![],
                user_id: Some(uid),
            }))
        }
        _ => {
            let Some(user): Option<User> = state.store.get_user_by_username(username).await? else {
                return Ok(None);
            };
            if !hub_core::auth::verify_password(password, &user.password_hash).unwrap_or(false) {
                return Ok(None);
            }
            Ok(Some(AuthIdentity {
                sub: user.id,
                role: user.role.as_str().to_string(),
                subjects: user.subjects,
                class_ids: user.class_ids,
                user_id: None,
            }))
        }
    }
}

/// 注册错误：用户名已存在 / 存储异常（调用方映射为 409 / 500）。
#[derive(Debug)]
pub enum RegisterError {
    Exists,
    Storage,
}

/// 按当前认证源建账号，返回可供 JWT 使用的 sub（PG=username，中枢库=user.id）。
/// role 固定 Teacher（开放注册不授予特权角色）。
pub async fn register(
    state: &AppState,
    username: &str,
    password: &str,
    display_name: &str,
) -> Result<(String, Option<i32>), RegisterError> {
    match state.business.as_ref() {
        Some(BusinessDb::Pg(pool)) => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)")
                    .bind(username)
                    .fetch_one(pool)
                    .await
                    .map_err(|_| RegisterError::Storage)?;
            if exists {
                return Err(RegisterError::Exists);
            }
            let hash = bcrypt::hash(password, bcrypt::DEFAULT_COST)
                .map_err(|_| RegisterError::Storage)?;
            let row: (i32,) = sqlx::query_as(
                "INSERT INTO users (username, password_hash, display_name, role)
                 VALUES ($1,$2,$3,'Teacher') RETURNING id",
            )
            .bind(username)
            .bind(&hash)
            .bind(display_name)
            .fetch_one(pool)
            .await
            .map_err(|e| {
                // 并发下唯一键冲突归为“已存在”，其余归存储异常。
                if let sqlx::Error::Database(db) = &e {
                    if db.is_unique_violation() {
                        return RegisterError::Exists;
                    }
                }
                RegisterError::Storage
            })?;
            Ok((username.to_string(), Some(row.0)))
        }
        _ => {
            if state
                .store
                .get_user_by_username(username)
                .await
                .map_err(|_| RegisterError::Storage)?
                .is_some()
            {
                return Err(RegisterError::Exists);
            }
            let user = User {
                id: hub_core::new_id("user"),
                name: display_name.to_string(),
                password_hash: hub_core::auth::hash_password(password)
                    .map_err(|_| RegisterError::Storage)?,
                role: Role::Teacher,
                subjects: vec![],
                class_ids: vec![],
            };
            state
                .store
                .create_user(&user)
                .await
                .map_err(|_| RegisterError::Storage)?;
            Ok((user.id, None))
        }
    }
}

/// 吊销检查：JWT 验签通过后确认 principal 仍在认证源中。
/// PG 模式查 PG.users.username（sub 即 username）；中枢库模式查 user_exists(sub)。
pub async fn principal_exists(state: &AppState, sub: &str) -> anyhow::Result<bool> {
    match state.business.as_ref() {
        Some(BusinessDb::Pg(pool)) => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)")
                    .bind(sub)
                    .fetch_one(pool)
                    .await?;
            Ok(exists)
        }
        _ => state
            .store
            .user_exists(sub)
            .await
            .map_err(|e| anyhow::anyhow!("中枢库查用户失败：{}", e)),
    }
}

/// PG role 字符串 → Role。非法值回落 Teacher 并记 warn（fail-safe：
/// 不让一行脏数据把用户登录变成 500，也不静默提权）。
fn parse_pg_role(raw: &str) -> Role {
    Role::from_str(raw).unwrap_or_else(|_| {
        tracing::warn!("PG 用户 role 非法（{raw}），回落 Teacher");
        Role::Teacher
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pg_role_parsing_is_exact_and_fails_safe() {
        assert_eq!(parse_pg_role("Teacher"), Role::Teacher);
        assert_eq!(parse_pg_role("HeadTeacher"), Role::HeadTeacher);
        assert_eq!(parse_pg_role("Admin"), Role::Admin);
        // 拼错/大小写不符/空值一律 Teacher——绝不把未知串当 Admin 提权。
        assert_eq!(parse_pg_role("admin"), Role::Teacher);
        assert_eq!(parse_pg_role("ADMIN"), Role::Teacher);
        assert_eq!(parse_pg_role(""), Role::Teacher);
    }
}
