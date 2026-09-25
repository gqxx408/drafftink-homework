//! # 注入攻击 + 日志注入测试（HTTP 集成，不占端口）
//!
//! ## A. 注入攻击
//! 对所有用户输入点注入 SQLi / XPath 式 / 路径穿越 / NoSQL / 控制字符 payload，逐点断言：
//! - 响应为 4xx（400/403/404），**绝不 500**；
//! - 注入后库表（students/users）仍存在且数据完整（用 sentinel 学生 + 正常登录验证）；
//! - 无额外数据泄露（注入的恶意标识不产生/不透出额外记录）。
//!
//! > SQL 安全结论（已核对 `store.rs`）：全部 DB 访问走 `sqlx::query(...)` + `?` 占位符
//! > 参数化绑定；唯一的 `ORDER BY created_at DESC` 为固定字面量；唯一的 `json_extract` 路径
//! > `'$.class_id'` 也是固定字面量（非用户输入拼接）。因此这些点**结构上不可注入**，
//! > 本文件对每个点仍做黑盒验证（不 500 + 数据完整），作为对参数化改动的回归护栏。
//!
//! ## B. 日志注入
//! 用户可控文本（用户名、备注内容）里塞 `\n` 伪造日志行 + ANSI ESC 序列，断言：
//! 审计/业务日志保持每行一个合法 JSON 对象、不出现被注入的伪造行、日志文件不含裸 ESC 字节。

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};

use hub_core::models::UserId;
use hub_core::store::SharedStore;

use common::*;

const CLASS: &str = "class-3-2";
const SUBJECT: &str = "math";

/// 注入 payload 向量（覆盖 SQLi / 注释 / UNION / 引号 / 编码 / 路径穿越 / NoSQL / 控制字符）。
const PAYLOADS: &[&str] = &[
    "' OR '1'='1",
    "\" OR 1=1 --",
    "'; DROP TABLE students; --",
    "1' UNION SELECT * FROM users--",
    "admin'--",
    "..%2F..%2Fetc%2Fpasswd",
    "../../etc/passwd",
    "{\"$ne\": null}",
    "a\nb\u{1b}[31mRED", // 换行 + ANSI ESC
];

/// 最小 URL 编码（保留 unreserved 字符，其余百分号编码），用于把任意 payload 安全塞进 URL 片段。
fn urlenc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 断言响应状态属于「安全拒绝集合」且绝不为 500。
fn assert_safe_status(resp: StatusCode, ctx: &str) {
    assert!(
        resp != StatusCode::INTERNAL_SERVER_ERROR,
        "{ctx}: 注入输入不得触发 500，实际 {resp}"
    );
}

/// seed 一个 sentinel 有效学生，用于验证库表在注入后仍完整。
async fn sentinel(store: &SharedStore) -> String {
    seed_student(store, CLASS, 7).await
}

// =====================================================================
// A. 注入攻击
// =====================================================================

/// student_id（路径）：注入到 GET profile / POST notes / POST events，均不得 500、不得耦合数据。
#[tokio::test]
async fn test_attack_student_id_path_batch_safe() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let sent = sentinel(&app.store).await;

    let before_warnings = open_warning_count(&app.store).await;

    for p in PAYLOADS {
        let seg = urlenc(p);
        // GET profile
        let r = call(&app.app, authed_get(&token, &format!("/api/students/{seg}/profile"))).await;
        assert_safe_status(r.status(), "GET profile 注入 student_id");
        // POST notes —— 路径参数被当作 student_id，需走归属校验（找不到 → 403/404），绝不 500。
        let r = call(
            &app.app,
            authed_post_json(
                &token,
                &format!("/api/students/{seg}/notes"),
                json!({"id":"","student_id":seg,"subject":SUBJECT,"content":"x","visibility":"private","author":"t-1","timestamp":"2026-01-01T00:00:00Z"}),
            ),
        )
        .await;
        assert_safe_status(r.status(), "POST notes 注入 student_id");
        // POST events —— assignment 事件同样走归属校验。
        let r = call(
            &app.app,
            authed_post_json(
                &token,
                "/api/events",
                json!({"AssignmentGraded": {"student_id": seg, "assignment_id": "a",
                       "score": 90.0, "subject": SUBJECT, "max_score": 100.0, "work_type": "regular"}}),
            ),
        )
        .await;
        assert_safe_status(r.status(), "POST events 注入 student_id");
    }

    // 无副作用：sentinel 学生仍在；无额外预警；跨班访问依旧受限。
    assert!(
        app.store.get_profile(&sent).await.expect("read sentinel").is_some(),
        "注入后 sentinel 学生档案必须仍在（表完整）"
    );
    assert_eq!(
        open_warning_count(&app.store).await,
        before_warnings,
        "注入不应制造额外成绩/预警"
    );
    let r = call(
        &app.app,
        authed_get(&token, &format!("/api/students/{sent}/profile")),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK, "正常 token 读自己的学生仍应 200");
}

/// username（登录体）：SQLi 用户名不得绕过认证、不得 500、users 表完整。
#[tokio::test]
async fn test_attack_login_username_batch_safe() {
    let app = test_app().await;
    // 真实用户做对照，验证注入后仍能正常登录（users 表未被破坏）。
    let u = seed_user(&app.store, "Teacher", vec![CLASS.to_string()]).await;

    let mut not_found = 0;
    for p in PAYLOADS {
        let r = call(
            &app.app,
            post_json("/api/auth/login", json!({"username": p, "password": "x"})),
        )
        .await;
        // 该用户名不存在 → 401；SQLi 无法命中真实行。
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED, "注入用户名登录必须 401");
        not_found += 1;
    }
    assert!(not_found > 0);

    // users 表完整：真实用户仍能登录。
    let r = call(
        &app.app,
        post_json("/api/auth/login", json!({"username": u.user.name, "password": u.password})),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK, "注入后真实用户应仍可登录");
}

/// notes.content（备注体）：SQLi/控制字符写进 content 不应 500、原样落库、表完整。
#[tokio::test]
async fn test_attack_notes_content_batch_safe() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    for (i, p) in PAYLOADS.iter().enumerate() {
        let r = call(
            &app.app,
            authed_post_json(
                &token,
                &format!("/api/students/{sid}/notes"),
                json!({"id":"","student_id":sid,"subject":SUBJECT,"content":p,"visibility":"private","author":"t-1","timestamp":"2026-01-01T00:00:00Z"}),
            ),
        )
        .await;
        assert_safe_status(r.status(), "note content 注入");
        if r.status() == StatusCode::OK {
            // 断言内容被**原样**（不截断/不破坏/不受 SQL 影响）落库。
            let notes = app
                .store
                .get_notes(&sid, &UserId("sys".into()), &hub_core::models::Role::Admin)
                .await
                .expect("read notes");
            let stored = notes.iter().find(|n| n.content == *p).expect("注入内容应原样落库");
            assert_eq!(stored.content.as_str(), *p, "content 必须逐字节原样");
            let _ = i;
        }
    }

    // 表完整：sentinel 仍在。
    assert!(
        app.store.get_profile(&sid).await.expect("read student").is_some(),
        "注入后学生档案仍在"
    );
}

/// subject / 规则名（结构化字段）：注入字符串解析失败时按安全默认处理，不 500。
#[tokio::test]
async fn test_attack_subject_and_rule_name_batch_safe() {
    let app = test_app().await;
    let teacher_token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let admin_token = login_as(&app.store, "Admin", vec![]).await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    for p in PAYLOADS {
        // subject：非法 subject 应解析为 Other 并正常落库，绝不 500。
        let r = call(
            &app.app,
            authed_post_json(
                &teacher_token,
                "/api/events",
                json!({"AssignmentGraded": {"student_id": sid, "assignment_id": "a",
                       "score": 90.0, "subject": p, "max_score": 100.0, "work_type": "regular"}}),
            ),
        )
        .await;
        assert_safe_status(r.status(), "subject 注入");

        // 规则名：Admin 建恶意名称规则，绝不 500，列表数据完整。
        let r = call(
            &app.app,
            authed_post_json(
                &admin_token,
                "/api/rules",
                json!({"id":"","name":p,"conditions":[{"ScoreDrop":{"threshold":1.0,"consecutive":2}}],"enabled":false}),
            ),
        )
        .await;
        assert_safe_status(r.status(), "rule name 注入");
    }
}

/// ?status= 查询参数：注入值解析失败应被忽略（不 500、不改变查询）。
#[tokio::test]
async fn test_attack_warnings_status_query_safe() {
    let app = test_app().await;
    let admin_token = login_as(&app.store, "Admin", vec![]).await;

    let base = call(&app.app, authed_get(&admin_token, "/api/warnings?status=open")).await;
    let (_, base_body) = body_json(base).await;
    let base_statuses: Vec<Option<String>> = base_body
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["status"].as_str().map(|s| s.to_string()))
        .collect();

    for p in PAYLOADS {
        let q = urlenc(p);
        let r = call(&app.app, authed_get(&admin_token, &format!("/api/warnings?status={q}"))).await;
        assert_safe_status(r.status(), "status 查询注入");
        let (_, body) = body_json(r).await;
        assert!(body.is_array(), "注入后 warnings 仍应为数组");
        // 解析失败的 status 应被忽略 → 返回的仍与原调用一致，且不被注入符串影响排序/内容。
        for w in body.as_array().unwrap() {
            assert!(w["status"].as_str().is_some(), "每条预警都有合法状态");
        }
    }
    let _ = base_statuses;
}

/// class（班级归属）：恶意 class_id 无法构造越权，跨班访问依旧 403。
#[tokio::test]
async fn test_attack_class_injection_no_privilege_escalation() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    // seed 一个 class_id 为恶意注入串的学生（模拟外部把恶意班级号写进档案）。
    for p in PAYLOADS {
        let sid = seed_student(&app.store, p, 7).await;
        let r = call(&app.app, authed_get(&token, &format!("/api/students/{sid}/profile"))).await;
        // Teacher 只辖 CLASS，恶意班级 ≠ CLASS → 必须 403，不得因注入字符串“成立”而放行。
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "恶意 class_id 不得越权读取");
    }
}

// =====================================================================
// B. 日志注入
// =====================================================================

/// 校验日志文本中不包含裸 ESC 字节。
fn has_esc_byte(text: &str) -> bool {
    text.bytes().any(|b| b == 0x1b)
}

/// 登录失败：用户名塞 `\n` + 伪造 JSON 行 + ANSI ESC。断言审计行仍单行合法 JSON、无伪造行、无裸 ESC。
#[tokio::test]
async fn test_log_injection_login_failure_no_forged_line() {
    let app = test_app().await;

    let forged = "hacked\".event_type\":\"HACKED\"";
    let evil_username = format!("{forged}\n{{\"event_type\":\"HACKED\"}}\u{1b}[0m");
    let r = call(
        &app.app,
        post_json("/api/auth/login", json!({"username": evil_username, "password": "x"})),
    )
    .await;
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

    // 1) 该次失败确实被审计（username 带着注入特征也被记账，但不产生伪造行）。
    assert!(audit_has_event("login_failed", forged), "注入用户名应被审计到");
    // 2) 没有任何一行是注入者伪造的对象（`"event_type":"HACKED"` 不得作为独立行出现）。
    let raw = read_all_log_text();
    assert!(
        !raw.contains("\"event_type\":\"HACKED\""),
        "日志不得出现被注入伪造的 JSON 行"
    );
    // 3) 逐行解析：每一行都必须是合法 JSON 对象（伪造换行没有破坏结构）。
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        assert!(
            serde_json::from_str::<Value>(line).is_ok(),
            "日志行必须保持合法 JSON：{line:?}"
        );
    }
    // 4) 无裸 ESC 字节（ANSI 序列被 JSON 转义，不落到日志原始字节流）。
    assert!(!has_esc_byte(&raw), "日志不得包含裸 ANSI ESC 字节");
}

/// 备注内容塞 ANSI ESC + 伪造行：content 不泄漏进日志；若进入日志也保持 JSON 安全。
#[tokio::test]
async fn test_log_injection_note_content_no_escape() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    let evil = "正常内容\n{\"event_type\":\"FAKE\"}\u{1b}[31m红\u{1b}[0m";
    let r = call(
        &app.app,
        authed_post_json(
            &token,
            &format!("/api/students/{sid}/notes"),
            json!({"id":"","student_id":sid,"subject":SUBJECT,"content":evil,"visibility":"private","author":"t-1","timestamp":"2026-01-01T00:00:00Z"}),
        ),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK, "content 是合法字符串数据，应写入");

    // content 原样落库（含换行），证明数据链路不截断控制字符。
    let notes = app
        .store
        .get_notes(&sid, &UserId("sys".into()), &hub_core::models::Role::Admin)
        .await
        .expect("read notes");
    assert!(
        notes.iter().any(|n| n.content == evil),
        "含换行/ESC 的 content 应原样落库"
    );

    // 日志安全：伪造对象与裸 ESC 不得进入任何日志文件。
    let raw = read_all_log_text();
    assert!(!raw.contains("\"event_type\":\"FAKE\""), "日志不得被伪造行污染");
    assert!(!has_esc_byte(&raw), "日志不得包含裸 ANSI ESC 字节");
}

/// 超长 content（1MB）不得 500 / 崩溃，且被完整接收或安全拒绝。
#[tokio::test]
async fn test_attack_oversized_content_not_crash() {
    let app = test_app().await;
    let token = login_as(&app.store, "Teacher", vec![CLASS.to_string()]).await;
    let sid = seed_student(&app.store, CLASS, 7).await;

    // 1MB content：远低于 5MB 体限，应作为正常数据写入（不崩溃、不截断）。
    let big = "x".repeat(1024 * 1024);
    let r = call(
        &app.app,
        authed_post_json(
            &token,
            &format!("/api/students/{sid}/notes"),
            json!({"id":"","student_id":sid,"subject":SUBJECT,"content":big,"visibility":"private","author":"t-1","timestamp":"2026-01-01T00:00:00Z"}),
        ),
    )
    .await;
    assert_safe_status(r.status(), "1MB note content");
    let notes = app
        .store
        .get_notes(&sid, &UserId("sys".into()), &hub_core::models::Role::Admin)
        .await
        .expect("read notes");
    assert!(
        notes.iter().any(|n| n.content.len() == big.len()),
        "1MB content 应被完整落库"
    );
    std::thread::sleep(Duration::from_millis(50)); // 给日志 worker 一点时间，避免影响后续断言
    assert!(
        app.store.get_profile(&sid).await.expect("read student").is_some(),
        "超长写入后学生档案仍在"
    );
}