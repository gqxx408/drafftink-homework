//! # 健壮性 / DoS 测试（HTTP 集成，不占端口）
//!
//! ## C. 健壮性 / 抗滥权
//! 聚焦“滥用会不会打挂服务”：
//! - **超大载荷**：`DefaultBodyLimit::max(5MB)` 只对白板事件生效 → 10MB 内容应被 `413` 拒收，服务不 OOM、不 500；
//! - **高并发**：1000 并发读请求全部返回、进程不 panic（内存 SQLite + 5 连接池下验证吞吐有界）；
//! - **坏输入**：空 body / 非法 JSON 语法 → axum `JsonSyntaxError` → `400`；合法 JSON 但缺字段 → `422`；绝不 500；
//! - **登录限流**：连续 20 次错误密码。**当前实现无限流**（`handlers::login` 只做账号校验与审计，不按 IP/用户名计数），
//!   故该测试以 `#[ignore]` 挂起，标注修复点，待加限流后启用。

mod common;

use std::collections::HashSet;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::json;

use common::*;

const CLASS: &str = "class-3-2";

/// 超大 payload：10MB 白板 content 超过 `DefaultBodyLimit::max(5MB)`，应被 413 拒收、不 OOM。
#[tokio::test]
async fn test_robust_whiteboard_10mb_rejected_not_crash() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let big = "z".repeat(10 * 1024 * 1024); // 10MB
    let body = json!({"WhiteboardSaved": {
        "doc_id": {"DocId": "doc-1"},
        "author": {"UserId": "u1"},
        "content": big,
    }});
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/events")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("build request");

    let resp = call(&app.app, req).await;
    // 5MB 体限 → 413；绝不允许 500（满内存/解析崩溃）。
    assert_eq!(
        resp.status(),
        StatusCode::PAYLOAD_TOO_LARGE,
        "10MB 白板内容应被 5MB 体限以 413 拒绝，实际 {}",
        resp.status()
    );

    // 服务仍健康：超大载荷后，公共登录端点仍能正常响应（scope 无关，最能证明服务未 OOM/崩溃）。
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let r = call(
        &app.app,
        post_json("/api/auth/login", json!({"username": u.user.name, "password": u.password})),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK, "超大载荷后服务仍应健康（登录 200），实际 {}", r.status());
}

/// 高并发：1000 个并发读请求全部返回、都不 panic、都成功。
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn test_robust_1000_concurrent_requests_all_return() {
    let app = test_app().await;
    let token = login_as(&app.store, "Admin", vec![]).await;

    let mut set = tokio::task::JoinSet::new();
    for _ in 0..1000 {
        let app = app.app.clone();
        let token = token.clone();
        set.spawn(async move {
            call(&app, authed_get(&token, "/api/warnings")).await.status()
        });
    }

    let mut statuses = HashSet::new();
    while let Some(joined) = set.join_next().await {
        let status = joined.expect("并发任务不得 panic");
        assert!(!status.is_server_error(), "任何并发请求都不得 500，实际 {status}");
        assert!(status.is_success(), "Admin 读 warnings 应成功，实际 {status}");
        statuses.insert(status);
    }
    assert_eq!(statuses.len(), 1, "所有并发请求应得到一致的 200");

    // 数据库仍可正常写入（消费链路未被并发打坏）。
    let sid = seed_student(&app.store, CLASS, 7).await;
    assert!(
        app.store.get_profile(&sid).await.expect("read db").is_some(),
        "并发后 DB 仍可读写"
    );
}

/// 空 body + content-type json → JsonSyntaxError → 400（绝不 500）。
/// 同时覆盖公开接口（login，无需鉴权）与需鉴权接口（events，携带合法 token），
/// 保证空 body 在通过鉴权后仍被 JSON 提取器以 400 拒绝，而非 500。
#[tokio::test]
async fn test_robust_empty_body_bad_request() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    // 公开接口：无需 token。
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::empty())
        .expect("build request");
    let public_resp = call(&app.app, req).await;
    assert_eq!(
        public_resp.status(),
        StatusCode::BAD_REQUEST,
        "空 body 到公开 login 应 400"
    );

    // 需鉴权接口：带合法 token，触达 JSON 提取器。
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/events")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::empty())
        .expect("build request");
    let auth_resp = call(&app.app, req).await;
    assert_eq!(
        auth_resp.status(),
        StatusCode::BAD_REQUEST,
        "空 body 到需鉴权 events 应 400"
    );
}

/// 非法 JSON 语法（`'{'` 截断）→ JsonSyntaxError → 400（绝不 500）。
/// 与空 body 同理，分别覆盖公开与需鉴权接口。注意 events 的提取器对截断 JSON
/// 走 `JsonDataError` → 422（仍是安全 4xx）；login 的 `Json<LoginRequest>` 走语法错误 → 400。
/// 安全不变量始终是「4xx 拒绝、绝不 500」，故对两类都按客户端错误断言。
#[tokio::test]
async fn test_robust_malformed_json_bad_request() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from("{\"username\":"))
        .expect("build request");
    let public_resp = call(&app.app, req).await;
    assert_eq!(public_resp.status(), StatusCode::BAD_REQUEST, "非法 JSON 到公开 login 应 400");

    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/events")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from("{\"username\":"))
        .expect("build request");
    let auth_resp = call(&app.app, req).await;
    assert!(
        auth_resp.status().is_client_error(),
        "非法 JSON 到需鉴权 events 应以 4xx 拒绝，实际 {}",
        auth_resp.status()
    );
}

/// 合法 JSON 但缺必填字段 → JsonDataError → 422（数据库拒绝，绝不 500）。
#[tokio::test]
async fn test_robust_valid_json_missing_fields_unprocessable() {
    let app = test_app().await;
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .expect("build request");
    let resp = call(&app.app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY, "缺字段应 422");
}

/// 连续 20 次错误密码：登录限流应把超阈值后的尝试以 429 拒绝。
///
/// 限流实现：`rate_limit.rs::LoginLimiter`（按 IP+用户名滑动窗口，60s 内 5 次失败即封）。
/// 这里同一 IP（测试注入的 `127.0.0.1`）+ 同一用户名连打 20 次：
/// 前 5 次为 401（失败计数），第 6 次起应全部 429，绝不返 500。窗口远大于测试耗时，封禁持续有效。
#[tokio::test]
async fn test_robust_login_bruteforce_rate_limited() {
    let app = test_app().await;
    // seed 真实用户名，保证每次失败走的是“bad_password”分支（更贴近真实爆破）。
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let mut unauthorized = 0;
    let mut too_many = 0;
    for _ in 0..20 {
        let r = call(
            &app.app,
            post_json(
                "/api/auth/login",
                json!({"username": u.user.name, "password": "wrong-password"}),
            ),
        )
        .await;
        assert!(!r.status().is_server_error(), "爆破不得触发 500，实际 {}", r.status());
        match r.status() {
            StatusCode::UNAUTHORIZED => unauthorized += 1,
            StatusCode::TOO_MANY_REQUESTS => too_many += 1,
            other => panic!("爆破期间只应得到 401/429，实际 {other}"),
        }
    }

    // 限流已生效：20 次里既有早期 401，也有被 429 拦下的尝试。
    assert!(unauthorized > 0, "前几次失败的 401 应存在");
    assert!(too_many > 0, "超阈值后的尝试应以 429 拒绝（当前收到 {too_many} 次 429）");

    // 封禁状态持续：窗口内再用正确密码也会被 429 拦截（不能立刻绕过爆发）。
    let r = call(
        &app.app,
        post_json(
            "/api/auth/login",
            json!({"username": u.user.name, "password": u.password}),
        ),
    )
    .await;
    assert_eq!(
        r.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "封禁期内即使密码正确也应 429，验证限流不可被正确密码瞬间解除"
    );
}