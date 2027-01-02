//! 学期边界 / 角色时间窗（权限最小面再收一档）。
//!
//! `role_assignments` 记录每任教师在哪些学期拥有哪个角色、时间窗从哪天到哪天。
//! 换届后旧窗口自然过期：
//! - 上届班级从班级列表中**不显**（`visible_in_list == false`）；
//! - 直接访问上届班级数据**自动只读**（`can_write == false`，写端点返回 403
//!   `SEMESTER_EXPIRED`，敏感读仍可用但强制留审计）；
//! - 若某教师所有窗口全部过期且没有新任期，则有效角色为空 → 全部端点 403。
//!
//! 存量账号（无 `role_assignments`、无 `users.role_valid_until`）保持旧行为，
//! 避免升级后把现有部署全部锁死。

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::Json;
use std::str::FromStr;

use chrono::{NaiveDate, Utc};
use hub_core::auth::UserClaims;
use hub_core::models::{Role, RoleAssignment};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::routes::AppState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemesterError {
    /// 所有角色窗口已过期或尚未生效。
    Expired,
    /// 存储不可用（fail-closed，不降级放行）。
    Storage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemesterContext {
    /// 当前生效角色（用于角色守卫；过期角色自动降级或失效）。
    pub effective_role: Role,
    /// 当前有效任期覆盖的学期。
    pub active_semesters: Vec<String>,
    /// 已过期的历史学期（上届数据）。
    pub expired_semesters: Vec<String>,
}

fn rank(role: &Role) -> u8 {
    match role {
        Role::Teacher => 1,
        Role::HeadTeacher => 2,
        Role::Admin => 3,
    }
}

/// 解析操作者的生效角色与学期边界。过期时返回 `SemesterError::Expired`。
pub async fn resolve(
    state: &AppState,
    subject_key: &str,
    claimed_role: Role,
) -> Result<SemesterContext, SemesterError> {
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let assignments = state
        .store
        .list_role_assignments(subject_key)
        .await
        .map_err(|_| SemesterError::Storage)?;

    if !assignments.is_empty() {
        let active: Vec<_> = assignments
            .iter()
            .filter(|a| {
                a.valid_from.as_str() <= today.as_str()
                    && a.valid_until
                        .as_deref()
                        .is_none_or(|until| today.as_str() <= until)
            })
            .collect();
        if active.is_empty() {
            return Err(SemesterError::Expired);
        }
        let effective_role = active
            .iter()
            .map(|a| a.role)
            .max_by_key(rank)
            .unwrap_or(claimed_role);
        let active_semesters = active.iter().map(|a| a.semester.clone()).collect();
        let expired_semesters = assignments
            .iter()
            .filter(|a| {
                a.valid_until
                    .as_deref()
                    .is_some_and(|until| until < today.as_str())
            })
            .map(|a| a.semester.clone())
            .collect();
        return Ok(SemesterContext {
            effective_role,
            active_semesters,
            expired_semesters,
        });
    }

    // 存量账号：users 表可能带有 semester / role_valid_from / role_valid_until。
    let window = state
        .store
        .role_window(subject_key)
        .await
        .map_err(|_| SemesterError::Storage)?;
    if let Some((semester, valid_from, valid_until)) = window {
        if valid_from
            .as_deref()
            .is_some_and(|from| from > today.as_str())
            || valid_until
                .as_deref()
                .is_some_and(|until| until < today.as_str())
        {
            return Err(SemesterError::Expired);
        }
        let active_semesters = if semester.is_empty() {
            vec![]
        } else {
            vec![semester]
        };
        return Ok(SemesterContext {
            effective_role: claimed_role,
            active_semesters,
            expired_semesters: vec![],
        });
    }

    Ok(SemesterContext {
        effective_role: claimed_role,
        active_semesters: vec![],
        expired_semesters: vec![],
    })
}

impl SemesterContext {
    /// 班级列表是否显示该学期的班级（上届不显）。
    pub fn visible_in_list(&self, semester: Option<&str>) -> bool {
        if self.effective_role == Role::Admin || self.active_semesters.is_empty() {
            return true;
        }
        match semester {
            Some(s) => self.active_semesters.iter().any(|a| a == s),
            None => true,
        }
    }

    /// 是否允许对该学期班级执行写操作（上届自动只读）。
    pub fn can_write(&self, semester: Option<&str>) -> bool {
        if self.effective_role == Role::Admin {
            return true;
        }
        if let Some(s) = semester {
            if self.expired_semesters.iter().any(|e| e == s) {
                return false;
            }
            if !self.active_semesters.is_empty() && !self.active_semesters.iter().any(|a| a == s) {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleAssignmentInput {
    pub subject_key: String,
    pub role: String,
    pub semester: String,
    pub valid_from: String,
    pub valid_until: Option<String>,
}

fn bad_request(code: &str, msg: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "code": code, "error": msg })),
    )
}

/// GET /api/role-assignments —— 校管查看全部角色时间窗。
pub async fn list_assignments_handler(
    State(state): State<AppState>,
    _user: Extension<UserClaims>,
) -> Result<Json<Vec<RoleAssignment>>, (StatusCode, Json<Value>)> {
    let rows = state
        .store
        .all_role_assignments()
        .await
        .map_err(|_| bad_request("ROLE_STORAGE", "角色时间窗读取失败"))?;
    Ok(Json(rows))
}

/// POST /api/role-assignments —— 校管授予/续期某学期的角色时间窗（操作留审计）。
pub async fn create_assignment_handler(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Json(input): Json<RoleAssignmentInput>,
) -> Result<Json<RoleAssignment>, (StatusCode, Json<Value>)> {
    let role = Role::from_str(&input.role).map_err(|_| bad_request("ROLE_INVALID", "角色非法"))?;
    if input.subject_key.is_empty() || input.semester.is_empty() {
        return Err(bad_request("ROLE_INVALID", "主体与学期不能为空"));
    }
    let from = NaiveDate::parse_from_str(&input.valid_from, "%Y-%m-%d")
        .map_err(|_| bad_request("ROLE_INVALID", "validFrom 应为 YYYY-MM-DD"))?;
    if let Some(until) = input.valid_until.as_deref() {
        let to = NaiveDate::parse_from_str(until, "%Y-%m-%d")
            .map_err(|_| bad_request("ROLE_INVALID", "validUntil 应为 YYYY-MM-DD"))?;
        if to < from {
            return Err(bad_request("ROLE_INVALID", "validUntil 不得早于 validFrom"));
        }
    }
    let assignment = RoleAssignment {
        id: hub_core::new_id("role"),
        subject_key: input.subject_key,
        role,
        semester: input.semester,
        valid_from: input.valid_from,
        valid_until: input.valid_until,
        created_at: Utc::now().to_rfc3339(),
    };
    state
        .store
        .upsert_role_assignment(&assignment)
        .await
        .map_err(|_| bad_request("ROLE_STORAGE", "角色时间窗写入失败"))?;
    crate::audit::record_audit(
        &state,
        &user.sub,
        crate::audit::ROLE_CHANGE,
        &format!("subject:{}", assignment.subject_key),
        "ok",
        Some(&format!(
            "role={} semester={} validFrom={} validUntil={:?}",
            assignment.role, assignment.semester, assignment.valid_from, assignment.valid_until
        )),
    )
    .await?;
    Ok(Json(assignment))
}

/// DELETE /api/role-assignments/:id —— 撤销一条角色时间窗（操作留审计）。
pub async fn delete_assignment_handler(
    State(state): State<AppState>,
    user: Extension<UserClaims>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let existed = state
        .store
        .delete_role_assignment(&id)
        .await
        .map_err(|_| bad_request("ROLE_STORAGE", "角色时间窗删除失败"))?;
    if !existed {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "code": "ROLE_NOT_FOUND", "error": "角色时间窗不存在" })),
        ));
    }
    crate::audit::record_audit(
        &state,
        &user.sub,
        crate::audit::ROLE_CHANGE,
        &format!("assignment:{id}"),
        "ok",
        None,
    )
    .await?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> SemesterContext {
        SemesterContext {
            effective_role: Role::Teacher,
            active_semesters: vec!["2026-2027-2".into()],
            expired_semesters: vec!["2026-2027-1".into()],
        }
    }

    #[test]
    fn previous_semester_is_hidden_and_read_only() {
        let c = ctx();
        assert!(!c.visible_in_list(Some("2026-2027-1")));
        assert!(c.visible_in_list(Some("2026-2027-2")));
        assert!(!c.can_write(Some("2026-2027-1")));
        assert!(c.can_write(Some("2026-2027-2")));
    }

    #[test]
    fn admin_bypasses_semester_boundary() {
        let mut c = ctx();
        c.effective_role = Role::Admin;
        assert!(c.visible_in_list(Some("2026-2027-1")));
        assert!(c.can_write(Some("2026-2027-1")));
    }
}
