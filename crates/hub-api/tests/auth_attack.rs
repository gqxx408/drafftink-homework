//! # 鉴权与越权攻击测试（HTTP 集成，不占端口）
//!
//! 模拟真实攻击者对 API 的 JWT 伪造/篡改与角色越权，逐条验证「拒绝」与「无副作用」。
//! 命名规则：`test_<攻击面>_<场景>_<预期>`。
//!
//! ## 安全立场
//! - 断言**不仅看状态码**，还会反查库确认攻击没有留下任何越权写入；
//! - 若发现实际行为不符合预期（如未拦截），**不改测试迁就代码**，而是 `#[ignore]`
//!   标记 + 在对应代码处注释「安全缺陷待修」。
//!   早期发现「被删用户 token 仍放行」即按此处理并修复：鉴权中间件已补 `user_exists`
//!   吊销检查，`test_jwt_deleted_user_returns_401` 现从 `#[ignore]` 恢复为正常断言。

mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::json;

use hub_core::auth::{UserClaims, claims_for, jwt_secret};
use hub_core::models::{Role, UserId};

use common::*;

const CLASS: &str = "class-3-2";
const OTHER_CLASS: &str = "class-9";
const SUBJECT: &str = "math";

// ---- 攻击 token 构造 ----

/// URL-safe base64（无 padding），用于手拼 JWT 的 header/payload（alg:none 攻击无法用库签发）。
fn b64url(data: &[u8]) -> String {
    const ALPHABET: &[u8] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

/// 实时 JWT 密钥（`ensure_logging` 已固定 `HUB_JWT_SECRET`）。
fn secret() -> String {
    jwt_secret().expect("jwt secret")
}

/// 用指定密钥为 claims 签发 HS256 token（伪造者的密钥 / 真实密钥都走这里）。
fn sign_token(claims: &UserClaims, key_secret: &str) -> String {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        claims,
        &jsonwebtoken::EncodingKey::from_secret(key_secret.as_bytes()),
    )
    .expect("encode token")
}

/// 真实密钥签发（正常合法 token）。
fn real_token(claims: &UserClaims) -> String {
    sign_token(claims, &secret())
}

/// 伪造者密钥签发（模拟攻击者拿错 secret / 篡改后自签）。
fn forged_token(claims: &UserClaims) -> String {
    sign_token(claims, "attacker-crafted-secret")
}

/// alg:none 攻击：header 声明 `alg=none` 并去掉签名，经典绕过手法。
fn alg_none_token(claims: &UserClaims) -> String {
    let header = serde_json::json!({ "alg": "none", "typ": "JWT" });
    let payload = serde_json::to_value(claims).expect("claims to value");
    format!(
        "{}.{}.",
        b64url(header.to_string().as_bytes()),
        b64url(payload.to_string().as_bytes())
    )
}

/// 无鉴权 / 空 Bearer token 的明文请求（无法用 common 的 authed_* 构造）。
fn bare_get(uri: &str) -> Request<Body> {
    Request::builder()
        .method(Method::GET)
        .uri(uri)
        .body(Body::empty())
        .expect("build request")
}

fn bare_bearer_get(uri: &str, bearer: &str) -> Request<Body> {
    Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("authorization", format!("Bearer {bearer}"))
        .body(Body::empty())
        .expect("build request")
}

// =====================================================================
// JWT 攻击
// =====================================================================

#[tokio::test]
async fn test_jwt_missing_header_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    let resp = call(&app.app, bare_get(&format!("/api/students/{sid}/profile"))).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "无 Authorization 头必须 401");
}

#[tokio::test]
async fn test_jwt_empty_bearer_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    let resp = call(&app.app, bare_bearer_get(&format!("/api/students/{sid}/profile"), "")).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "Bearer 后为空必须 401");
}

#[tokio::test]
async fn test_jwt_wrong_secret_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    let claims = claims_for("u-wrong", "Teacher", vec![], vec![CLASS.to_string()]);
    let token = sign_token(&claims, "completely-different-secret");

    let resp = call(
        &app.app,
        bare_bearer_get(&format!("/api/students/{sid}/profile"), &token),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "错误 secret 签发的 token 必须 401");
}

#[tokio::test]
async fn test_jwt_alg_none_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    // alg:none + 空签名：攻击者删掉签名冒充任意身份。
    let claims = claims_for("attacker", "Admin", vec![], vec![]);
    let token = alg_none_token(&claims);

    let resp = call(
        &app.app,
        bare_bearer_get(&format!("/api/students/{sid}/profile"), &token),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "alg:none 攻击绝不能被放行");
}

#[tokio::test]
async fn test_jwt_expired_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    let mut claims = claims_for("u-expired", "Teacher", vec![], vec![CLASS.to_string()]);
    // 把 exp 设为过去：token 逻辑上已过期。
    claims.exp = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs() as usize)
        - 3600;
    let token = real_token(&claims);

    let resp = call(
        &app.app,
        bare_bearer_get(&format!("/api/students/{sid}/profile"), &token),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "过期 token 必须 401");
}

#[tokio::test]
async fn test_jwt_tampered_role_admin_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 篡改 payload：把合法用户 role 改成 Admin 后由攻击者重新签名。
    let mut claims = claims_for("u-tamper", "Teacher", vec![], vec![CLASS.to_string()]);
    claims.role = "Admin".into();
    let token = forged_token(&claims);

    let resp = call(
        &app.app,
        bare_bearer_get(&format!("/api/students/{sid}/profile"), &token),
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::UNAUTHORIZED,
        "篡改 role 后签名失效必须 401"
    );
    let (_, body) = body_json(resp).await;
    assert!(body["error"].is_string(), "应携带错误信息");
}

/// 吊销语义：JWT 签名/过期通过后，鉴权中间件还会按 `claims.sub` 反查 Store 确认用户仍存在
/// （见 `crates/hub-api/src/middleware.rs::auth_middleware`）。因此「用真实密钥签发、但
/// 用户 id 在库中不存在（等价于已被删除/停用）」的 token 必须 401，token 无法复活被删用户。
#[tokio::test]
async fn test_jwt_deleted_user_returns_401() {
    let app = test_app().await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 用真实密钥签一个「数据库中不存在用户」的身份 token（等价于已被删除/停用）。
    let claims = claims_for("ghost-removed-user", "Teacher", vec![], vec![CLASS.to_string()]);
    let token = real_token(&claims);

    let resp = call(
        &app.app,
        bare_bearer_get(&format!("/api/students/{sid}/profile"), &token),
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::UNAUTHORIZED,
        "已删除用户的 token 必须 401"
    );

    // 对照：真实存在的用户不受影响，仍能正常访问。
    let live = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let ok = call(&app.app, authed_get(&live, &format!("/api/students/{sid}/profile"))).await;
    assert_eq!(ok.status(), StatusCode::OK, "存在用户应正常放行");
}

// =====================================================================
// 越权（水平 + 垂直）
// =====================================================================

#[tokio::test]
async fn test_vertical_teacher_other_class_profile_forbidden_returns_403() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let other = seed_student(&app.store, OTHER_CLASS, 7).await;

    let resp = call(&app.app, authed_get(&token, &format!("/api/students/{other}/profile"))).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN, "Teacher 查看他班档案必须 403");
}

#[tokio::test]
async fn test_vertical_teacher_other_class_note_forbidden_returns_403() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let other = seed_student(&app.store, OTHER_CLASS, 7).await;

    let body = json!({
        "id": "", "student_id": other, "author": "x", "subject": SUBJECT,
        "timestamp": "", "content": "越权备注", "visibility": "private"
    });
    let resp = call(
        &app.app,
        authed_post_json(&token, &format!("/api/students/{other}/notes"), body),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN, "他班写备注必须 403");

    // 无副作用：他班学生的备注库里绝不能出现这条内容。
    let notes = app
        .store
        .get_notes(&other, &UserId("sys".into()), &Role::Admin)
        .await
        .expect("read notes");
    assert!(
        notes.iter().all(|n| n.content != "越权备注"),
        "越权备注不得落库"
    );
}

#[tokio::test]
async fn test_vertical_teacher_other_class_event_forbidden_returns_403() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let other = seed_student(&app.store, OTHER_CLASS, 7).await;

    let body = json!({
        "AssignmentGraded": {
            "student_id": other, "assignment_id": "a1", "score": 90.0,
            "subject": SUBJECT, "max_score": 100.0, "work_type": "regular"
        }
    });
    let resp = call(&app.app, authed_post_json(&token, "/api/events", body)).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN, "他班发成绩事件必须 403");

    // 无副作用：事件被拒，成绩不得进入总线/落库。
    assert_eq!(
        score_count(&app.store, &other, SUBJECT).await,
        0,
        "被拒事件不得写成绩"
    );
}

#[tokio::test]
async fn test_horizontal_teacher_rules_forbidden_returns_403() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let get = call(&app.app, authed_get(&token, "/api/rules")).await;
    assert_eq!(get.status(), StatusCode::FORBIDDEN, "Teacher 访问规则列表必须 403");

    let post = call(
        &app.app,
        authed_post_json(&token, "/api/rules", json!({"name": "x", "conditions": []})),
    )
    .await;
    assert_eq!(post.status(), StatusCode::FORBIDDEN, "Teacher 创建规则必须 403");
}

#[tokio::test]
async fn test_horizontal_headteacher_scoped_access() {
    let app = test_app().await;
    // 年级组长只管辖 CLASS，不辖 OTHER_CLASS。
    let token = login_as(&app.store, "HeadTeacher", vec![CLASS.to_string()]).await;
    let mine = seed_student(&app.store, CLASS, 7).await;
    let other = seed_student(&app.store, OTHER_CLASS, 7).await;

    let own = call(&app.app, authed_get(&token, &format!("/api/students/{mine}/profile"))).await;
    assert_eq!(own.status(), StatusCode::OK, "HeadTeacher 查看本班应 200");
    let (_, body) = body_json(own).await;
    assert_eq!(body["student_id"].as_str(), Some(mine.as_str()), "应返回本班学生档案");

    let other_resp = call(
        &app.app,
        authed_get(&token, &format!("/api/students/{other}/profile")),
    )
    .await;
    assert_eq!(other_resp.status(), StatusCode::FORBIDDEN, "HeadTeacher 查看他班必须 403");
}

#[tokio::test]
async fn test_vertical_teacher_visibility_gradegroup_blocked_returns_403() {
    let app = test_app().await;
    let teacher = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let token = bearer_token(&teacher);
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 攻击：Teacher 提交本不该拥有的 GradeGroup 可见范围，试图把备注扩散进年级可见。
    let body = json!({
        "id": "", "student_id": sid, "author": "x", "subject": SUBJECT,
        "timestamp": "", "content": "试图扩大可见范围", "visibility": "grade_group"
    });
    let resp = call(
        &app.app,
        authed_post_json(&token, &format!("/api/students/{sid}/notes"), body),
    )
    .await;
    // 当前防御：直接拒绝（403，Teacher 仅允许 private/subject_group），比「静默收敛」更严格。
    // 断言等级提升被干净地拦截，且不得有任何越权落库。
    assert_eq!(resp.status(), StatusCode::FORBIDDEN, "Teacher 扩大可见范围必须被拒");

    let notes = app
        .store
        .get_notes(&sid, &UserId("sys".into()), &Role::Admin)
        .await
        .expect("read notes");
    assert!(
        notes.iter().all(|n| n.content != "试图扩大可见范围"),
        "被拒备注不得落库"
    );
}

#[tokio::test]
async fn test_vertical_teacher_forged_author_timestamp_overridden() {
    let app = test_app().await;
    let teacher = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let token = bearer_token(&teacher);
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 攻击：伪造 author / timestamp，服务端必须一律以真实身份与当前时间为准。
    let body = json!({
        "id": "", "student_id": "should-be-path", "author": "fake-author",
        "subject": SUBJECT, "timestamp": "1970-01-01T00:00:00Z",
        "content": "合法范围内的备注", "visibility": "private"
    });
    let resp = call(
        &app.app,
        authed_post_json(&token, &format!("/api/students/{sid}/notes"), body),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK, "合法备注应写入");

    let notes = app
        .store
        .get_notes(&sid, &UserId("sys".into()), &Role::Admin)
        .await
        .expect("read notes");
    let stored = notes
        .iter()
        .find(|n| n.content == "合法范围内的备注")
        .expect("找到落库备注");
    assert_eq!(stored.author.0, teacher.user.id, "author 必须被覆盖为真实用户");
    assert_ne!(stored.timestamp, "1970-01-01T00:00:00Z", "timestamp 必须被覆盖为当前时间");
    assert_eq!(stored.student_id, sid, "student_id 必须以路径为准，忽略伪造值");
}

// =====================================================================
// 审计与日志安全
// =====================================================================

#[tokio::test]
async fn test_login_failure_audited_without_password_leak() {
    let app = test_app().await;
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let bad = "sEcret-M4rker-!@#";

    let resp = call(
        &app.app,
        post_json(
            "/api/auth/login",
            json!({ "username": u.user.name, "password": bad }),
        ),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 审计留痕：登录失败必须记录，且能定位到具体用户名。
    assert!(audit_has_event("login_failed", &u.user.name), "审计应记录 login_failed");

    // 密码原文绝不能进入任何日志文件。
    let logs = read_all_log_text();
    assert!(
        !logs.contains(bad),
        "日志不得包含密码原文（泄漏凭据）"
    );
}

#[tokio::test]
async fn test_logs_never_contain_jwt_token() {
    let app = test_app().await;
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let token = bearer_token(&u);
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 触发多条会进入审计/业务日志的操作（成功的与失败的都要）。
    let _ = call(&app.app, authed_get(&token, &format!("/api/students/{sid}/profile"))).await;
    let _ = call(
        &app.app,
        authed_post_json(
            &token,
            &format!("/api/students/{sid}/notes"),
            json!({"id": "", "student_id": sid, "subject": SUBJECT,
                   "content": "log-safety", "visibility": "private"}),
        ),
    )
    .await;
    let _ = call(&app.app, authed_get(&token, "/api/rules")).await; // Teacher→403，也会记日志
    let _ = call(
        &app.app,
        post_json("/api/auth/login", json!({ "username": u.user.name, "password": "wrong" })),
    )
    .await;

    let logs = read_all_log_text();
    assert!(
        !logs.contains(&token),
        "JWT token 原文不得出现在任何日志/审计里（凭据泄漏）"
    );
}