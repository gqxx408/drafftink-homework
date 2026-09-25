//! # 功能测试（HTTP 集成，不占端口，走 `tower::oneshot`）
//!
//! 覆盖：登录 / 档案 / 备注 / 事件落库+预警模型 / 预警过滤 / 动态规则 CRUD / 白板
//! / 预警模型边界（冷启动、模考打折、作业≤考试一致性）。
//! 命名规则：`test_<模块>_<场景>_<预期>`。

mod common;

use std::str::FromStr;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};

use hub_core::models::Subject;

use common::*;

const CLASS: &str = "class-3-2";
const SUBJECT: &str = "math";

// ---- 通用小工具 ----

/// 轮询直到异步条件成立，或超时返回 false（用于等待事件总线消费者落库/预警）。
async fn poll_until<F, Fut>(mut f: F, timeout: Duration) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = std::time::Instant::now();
    loop {
        if f().await {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// 通过 HTTP `POST /api/events` 发布一条 AssignmentGraded（要求发布者对目标学生有班级权限）。
async fn post_graded(app: &TestApp, token: &str, sid: &str, aid: usize, score: f32, wt: &str) {
    let body = json!({
        "AssignmentGraded": {
            "student_id": sid,
            "assignment_id": format!("a{aid}"),
            "score": score,
            "subject": SUBJECT,
            "max_score": 100.0,
            "work_type": wt,
        }
    });
    let resp = call(&app.app, authed_post_json(token, "/api/events", body)).await;
    assert_eq!(resp.status(), StatusCode::OK, "成绩事件应写入成功");
}

/// 黑盒：以 Admin 身份拉取 open 预警列表，返回 JSON 数组。
async fn open_warnings(app: &TestApp, admin_token: &str) -> Vec<Value> {
    let resp = call(&app.app, authed_get(admin_token, "/api/warnings?status=open")).await;
    assert_eq!(resp.status(), StatusCode::OK, "open 预警列表应可访问");
    let (_, body) = body_json(resp).await;
    body.as_array().cloned().unwrap_or_default()
}

// ---- 登录 ----

#[tokio::test]
async fn test_login_success_returns_200_with_token() {
    let app = test_app().await;
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let resp = call(
        &app.app,
        post_json(
            "/api/auth/login",
            json!({ "username": u.user.name, "password": u.password }),
        ),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let (_, body) = body_json(resp).await;
    let token = body["token"].as_str().expect("token 字段应为非空字符串");
    assert!(!token.is_empty(), "token 不能为空");

    // 审计：登录成功必须留痕。
    assert!(
        audit_has_event("login_success", &u.user.name),
        "审计日志应记录 login_success"
    );
}

#[tokio::test]
async fn test_login_failure_returns_401() {
    let app = test_app().await;
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let resp = call(
        &app.app,
        post_json(
            "/api/auth/login",
            json!({ "username": u.user.name, "password": "wrong-password" }),
        ),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let (_, body) = body_json(resp).await;
    assert!(body["error"].is_string(), "应返回错误信息");

    // 审计：登录失败必须留痕。
    assert!(
        audit_has_event("login_failed", &u.user.name),
        "审计日志应记录 login_failed"
    );
}

// ---- 档案 ----

#[tokio::test]
async fn test_profile_allowed_returns_200_with_fields() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    let resp = call(&app.app, authed_get(&token, &format!("/api/students/{sid}/profile"))).await;
    assert_eq!(resp.status(), StatusCode::OK, "同班教师应能查看档案");
    let (_, body) = body_json(resp).await;
    assert_eq!(body["student_id"].as_str(), Some(sid.as_str()), "student_id 应回显");
    assert_eq!(body["class_id"].as_str(), Some(CLASS), "class_id 应回显");
    assert_eq!(body["grade"].as_u64(), Some(7), "grade 应回显为 7");
}

#[tokio::test]
async fn test_profile_forbidden_returns_403() {
    let app = test_app().await;
    // 教师只拥有 class-3-2，目标学生在另一个班 → 应 403。
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let other = seed_student(&app.store, "class-9", 7).await;

    let resp = call(&app.app, authed_get(&token, &format!("/api/students/{other}/profile"))).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN, "跨班教师查看档案应被拒绝");
}

// ---- 备注 ----

#[tokio::test]
async fn test_notes_write_overrides_timestamp_and_author() {
    let app = test_app().await;
    let teacher = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let token = bearer_token(&teacher);
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 客户端伪造 author / timestamp，服务端必须覆盖。
    let forged = json!({
        "id": "",
        "student_id": "should-be-overridden",
        "author": "hacker",
        "subject": SUBJECT,
        "timestamp": "1999-01-01T00:00:00Z",
        "content": "naughty content",
        "visibility": "subject_group"
    });
    let resp = call(
        &app.app,
        authed_post_json(&token, &format!("/api/students/{sid}/notes"), forged),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK, "备注应写入成功");

    let notes = app
        .store
        .get_notes(&sid, &hub_core::models::UserId("sys".into()), &hub_core::models::Role::Admin)
        .await
        .expect("read notes");
    let stored = notes.iter().find(|n| n.content == "naughty content").expect("找到落库备注");
    assert_eq!(stored.author.0, teacher.user.id, "author 应为服务端用户 id，而非客户端伪造值");
    assert_ne!(stored.timestamp, "1999-01-01T00:00:00Z", "timestamp 应被服务端覆盖");
    assert_eq!(stored.student_id, sid, "student_id 应以路径为准");
}

// ---- 事件→落库→预警 ----

#[tokio::test]
async fn test_events_assignment_graded_persisted_and_triggers_warning() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let sid = seed_student(&app.store, CLASS, 7).await; // grade 7：非学段起始，正常评估

    // 持续下滑的常规考试成绩 → 斜率分量应触发 Performance 预警。
    for (i, s) in [80.0, 76.0, 72.0, 68.0].iter().enumerate() {
        post_graded(&app, &token, &sid, i + 1, *s, "regular").await;
    }

    // 落库：等待消费者把 4 条成绩写入档案。
    assert!(
        poll_until(
            || {
                let store = app.store.clone();
                let sid = sid.clone();
                async move { score_count(&store, &sid, SUBJECT).await == 4 }
            },
            Duration::from_secs(5),
        )
        .await,
        "4 条成绩应全部落库"
    );

    // 触发预警：等 open 预警出现。
    assert!(
        poll_until(
            || {
                let store = app.store.clone();
                async move { open_warning_count(&store).await > 0 }
            },
            Duration::from_secs(5),
        )
        .await,
        "下滑趋势应触发预警"
    );

    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let warnings = open_warnings(&app, &admin_token).await;

    let mine = warnings
        .iter()
        .find(|w| w["student_id"].as_str() == Some(sid.as_str()))
        .expect("应有属于该学生的预警");
    assert_eq!(mine["severity"].as_str(), Some("Medium"), "中等下滑应判为 Medium");
    let signals = mine["signals"].as_array().expect("signals 为数组");
    assert!(
        signals.iter().any(|s| s.as_str().is_some_and(|x| x.contains("[成绩]"))),
        "应存在成绩表现类信号"
    );
}

#[tokio::test]
async fn test_warnings_filter_status_open() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    for (i, s) in [80.0, 76.0, 72.0, 68.0].iter().enumerate() {
        post_graded(&app, &token, &sid, i + 1, *s, "regular").await;
    }
    assert!(
        poll_until(
            || {
                let store = app.store.clone();
                async move { open_warning_count(&store).await > 0 }
            },
            Duration::from_secs(5),
        )
        .await,
        "应产生 open 预警"
    );

    // 找到该预警，确认一下。
    let resp = call(&app.app, authed_get(&admin_token, "/api/warnings?status=open")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let (_, body) = body_json(resp).await;
    let arr = body.as_array().expect("warnings 是数组");
    assert!(!arr.is_empty(), "open 过滤后应有结果");
    assert!(
        arr.iter().all(|w| w["status"].as_str() == Some("Open")),
        "?status=open 应只返回 Open"
    );

    // ack 后从 open 中消失，进入 acknowledged。
    let wid = arr[0]["id"].as_str().expect("warning id").to_string();
    let ack = call(
        &app.app,
        authed_post_json(&admin_token, &format!("/api/warnings/{wid}/ack"), json!({})),
    )
    .await;
    assert_eq!(ack.status(), StatusCode::OK, "ack 应成功");

    let (_, open_after) = body_json(
        call(&app.app, authed_get(&admin_token, "/api/warnings?status=open")).await,
    )
    .await;
    assert!(
        open_after.as_array().unwrap().iter().all(|w| w["id"].as_str() != Some(wid.as_str())),
        "ack 后不应再出现在 open"
    );
    let (_, ack_flag) = body_json(
        call(&app.app, authed_get(&admin_token, "/api/warnings?status=acknowledged")).await,
    )
    .await;
    assert!(
        ack_flag.as_array().unwrap().iter().any(|w| w["id"].as_str() == Some(wid.as_str())),
        "ack 后应出现在 acknowledged"
    );
}

// ---- 动态规则 CRUD ----

#[tokio::test]
async fn test_rules_admin_crud_and_teacher_forbidden() {
    let app = test_app().await;
    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let teacher_token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    // Teacher 一律 403。
    let teacher_get = call(&app.app, authed_get(&teacher_token, "/api/rules")).await;
    assert_eq!(teacher_get.status(), StatusCode::FORBIDDEN, "Teacher 不能列规则");
    let teacher_create = call(
        &app.app,
        authed_post_json(
            &teacher_token,
            "/api/rules",
            json!({"name": "x", "conditions": []}),
        ),
    )
    .await;
    assert_eq!(teacher_create.status(), StatusCode::FORBIDDEN, "Teacher 不能建规则");

    // Admin 创建。
    let new_rule = json!({
        "id": "",
        "name": "数学缺交超标",
        "conditions": [{"MissingCount": {"subject": SUBJECT, "count": 3}}],
        "severity": "Medium",
        "enabled": true
    });
    let (create_status, create_body) = body_json(
        call(&app.app, authed_post_json(&admin_token, "/api/rules", new_rule)).await,
    )
    .await;
    assert_eq!(create_status, StatusCode::OK);
    let rid = create_body["id"].as_str().expect("返回规则 id").to_string();
    assert!(!rid.is_empty(), "规则 id 不应为空");

    // 读取确认存在。
    let (_, list) = body_json(call(&app.app, authed_get(&admin_token, "/api/rules")).await).await;
    assert!(
        list.as_array().unwrap().iter().any(|r| r["id"].as_str() == Some(rid.as_str())),
        "列表应包含新建规则"
    );

    // 更新。
    let update = json!({
        "id": rid,
        "name": "数学缺交超标-改",
        "conditions": [{"MissingCount": {"subject": SUBJECT, "count": 5}}],
        "severity": "High",
        "enabled": false
    });
    let (up_status, _) = body_typed::<Value>(
        call(&app.app, authed_put_json(&admin_token, &format!("/api/rules/{rid}"), update)).await,
    )
    .await;
    assert_eq!(up_status, StatusCode::OK, "更新应成功");
    let (_, list_after_update) = body_json(call(&app.app, authed_get(&admin_token, "/api/rules")).await).await;
    let updated = list_after_update
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_str() == Some(rid.as_str()))
        .expect("更新后仍存在");
    assert_eq!(updated["name"].as_str(), Some("数学缺交超标-改"), "名称应已更新");

    // 删除。
    let (del_status, _) = body_typed::<Value>(
        call(&app.app, authed_delete(&admin_token, &format!("/api/rules/{rid}"))).await,
    )
    .await;
    assert_eq!(del_status, StatusCode::OK, "删除应成功");
    let (_, list_final) = body_json(call(&app.app, authed_get(&admin_token, "/api/rules")).await).await;
    assert!(
        list_final.as_array().unwrap().iter().all(|r| r["id"].as_str() != Some(rid.as_str())),
        "删除后不应再存在"
    );
}

// ---- 白板 ----

#[tokio::test]
async fn test_whiteboard_saved_persists_content() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let body = json!({
        "WhiteboardSaved": {
            "doc_id": "doc-1",
            "author": "t-1",
            "content": "{\"cells\":[{\"x\":1,\"y\":2}]}"
        }
    });
    let resp = call(&app.app, authed_post_json(&token, "/api/events", body)).await;
    assert_eq!(resp.status(), StatusCode::OK, "白板事件应写入成功");

    // 等待消费者落库。
    let saved = poll_until(
        || {
            let store = app.store.clone();
            async move {
                matches!(store.get_whiteboards(10).await, Ok(w) if !w.is_empty())
            }
        },
        Duration::from_secs(5),
    )
    .await;
    assert!(saved, "白板快照应落库");

    let wb = app.store.get_whiteboards(1).await.expect("读白板").remove(0);
    assert_eq!(wb.doc_id, "doc-1", "doc_id 应原样保存");
    assert!(!wb.content_json.is_empty(), "content 不应为空");
    assert_eq!(wb.content_json, "{\"cells\":[{\"x\":1,\"y\":2}]}", "content 应原样保存");
}

// ---- 预警模型边界 ----

#[tokio::test]
async fn test_warning_model_cold_start_grade_not_trigger() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    // grade 6 = 初中（预初）起始：第 1 次成绩属冷启动，必须被排除，不应预警。
    let sid = seed_student(&app.store, CLASS, 6).await;

    post_graded(&app, &token, &sid, 1, 30.0, "regular").await;
    post_graded(&app, &token, &sid, 2, 25.0, "regular").await;

    // 确认消费者已处理完两条（有效样本仍不足 warmup）。
    assert!(
        poll_until(
            || {
                let store = app.store.clone();
                let sid = sid.clone();
                async move { score_count(&store, &sid, SUBJECT).await == 2 }
            },
            Duration::from_secs(5),
        )
        .await,
        "两条成绩应落库"
    );

    // 结果：无预警。
    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let warnings = open_warnings(&app, &admin_token).await;
    assert!(
        warnings.iter().all(|w| w["student_id"].as_str() != Some(sid.as_str())),
        "冷启动年级不应触发预警"
    );
}

#[tokio::test]
async fn test_warning_model_mock_stable_score_no_warning() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    // 模考难度 0.85：打折会抬高有效百分比，稳定模考成绩不应触发预警。
    let sid = seed_student(&app.store, CLASS, 7).await;

    for i in 1..=4 {
        post_graded(&app, &token, &sid, i, 60.0, "mock").await;
    }
    assert!(
        poll_until(
            || {
                let store = app.store.clone();
                let sid = sid.clone();
                async move { score_count(&store, &sid, SUBJECT).await == 4 }
            },
            Duration::from_secs(5),
        )
        .await,
        "四条模考成绩应落库"
    );

    // work_type 确实按 mock 持久化（打折的数据链路打通）。
    let profile = app.store.get_profile(&sid).await.expect("读档案").expect("档案存在");
    let recs = &profile.scores[&Subject::from_str(SUBJECT).unwrap()].records;
    assert_eq!(recs[0].work_type, "mock", "模考类型应落库");

    // 确定性地无预警。
    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let warnings = open_warnings(&app, &admin_token).await;
    assert!(
        warnings.iter().all(|w| w["student_id"].as_str() != Some(sid.as_str())),
        "稳定模考成绩不应触发预警"
    );
}

#[tokio::test]
async fn test_warning_model_consistency_gap_triggers_medium() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    // grade 5 小学，数学一致性阈值 = 25（小学基准）+ 5（数学微调）= 30。
    // 考试低、作业高，gap = 93.5 - 57.5 = 36 > 30 → 触发一致性预警，且强制 Medium。
    let sid = seed_student(&app.store, CLASS, 5).await;

    post_graded(&app, &token, &sid, 1, 55.0, "regular").await;
    post_graded(&app, &token, &sid, 2, 60.0, "regular").await;
    post_graded(&app, &token, &sid, 3, 92.0, "homework").await;
    post_graded(&app, &token, &sid, 4, 95.0, "homework").await;

    assert!(
        poll_until(
            || {
                let store = app.store.clone();
                async move { open_warning_count(&store).await > 0 }
            },
            Duration::from_secs(5),
        )
        .await,
        "作业与考试 gap 应触发一致性预警"
    );

    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let warnings = open_warnings(&app, &admin_token).await;
    let mine = warnings
        .iter()
        .find(|w| w["student_id"].as_str() == Some(sid.as_str()))
        .expect("应有该学生的预警");

    let signals = mine["signals"].as_array().expect("signals 为数组");
    let consistency = signals
        .iter()
        .find_map(|s| s.as_str().filter(|x| x.contains("[一致性]")))
        .expect("应存在一致性类信号");

    // 伦理红线：severity 必须 Medium；措辞中性，不出现定性词汇。
    assert_eq!(mine["severity"].as_str(), Some("Medium"), "一致性预警强制 Medium");
    assert!(consistency.contains("建议关注作业独立性"), "措辞应中性且指向独立性");
    assert!(!consistency.contains("抄袭"), "严禁定性抄袭");
    assert!(!consistency.contains("作弊"), "严禁定性作弊");
    assert!(!consistency.contains("代写"), "严禁定性代写");
}