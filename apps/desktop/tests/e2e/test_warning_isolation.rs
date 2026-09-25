//! 场景三：预警引擎正确触发，且预警对无权老师隔离。
//!
//! - 老师 A（班主任，HeadTeacher）给本班学生连续发几次下滑的成绩 → 引擎应触发预警；
//! - 确认预警真的落库（Open，点名到该学生）；
//! - 老师 B（普通任课老师，Teacher）去拉预警列表 → 403，看不到 A 班学生的预警。

use anyhow::Result;
use hub_core::models::{Role, Subject};
use hub_sdk::HubClient;

use crate::shared::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn warning_isolation() -> Result<()> {
    let ns = format!("{NS}warn_{}_", suffix());
    println!("\n========== 测试三：预警触发与隔离 ==========");

    let pool = open_pool().await?;
    cleanup_ns(&pool, &ns).await?;

    let head_a = format!("{ns}headA");
    let teacher_b = format!("{ns}teachB");
    let stu_w = format!("{ns}stu_w"); // 老师A班的学生
    seed_teacher(&pool, &head_a, "pw", Role::HeadTeacher, &["classW"]).await?;
    seed_teacher(&pool, &teacher_b, "pw", Role::Teacher, &["classB"]).await?;
    seed_student(&pool, &stu_w, Some("classW")).await?;
    // 给 A 班再放一两名同学，让班级均分/标准差成立（z-score 才会参与）。
    seed_student(&pool, &format!("{ns}stu_w2"), Some("classW")).await?;
    seed_student(&pool, &format!("{ns}stu_w3"), Some("classW")).await?;

    let a = login(&head_a, "pw").await?;
    let b = login(&teacher_b, "pw").await?;

    // 1) 连发一串明显下滑的成绩：88→85→78→70→45（第 5 次即有预警）
    let decline = [88.0f32, 85.0, 78.0, 70.0, 45.0];
    for (i, s) in decline.iter().enumerate() {
        a.submit_grade(&stu_w, &format!("{ns}hw_{i}"), *s, Subject::Math, "regular")
            .await
            .map_err(|e| anyhow::anyhow!("第 {i} 次批改失败：{e}"))?;
    }
    ok(format!("老师A 连发了 {} 次下滑成绩", decline.len()));

    // 2) 轮询：A 班的预警引擎应已为该学生落出一条 Open 预警
    let warn = wait_until(
        "该学生触发预警",
        15,
        || async {
            let warnings = a.get_warnings(Some("Open")).await.ok(); // 班主任能读预警
            let hit = warnings.and_then(|ws| {
                ws.iter()
                    .find(|w| w.student_id == stu_w)
                    .cloned()
            });
            Ok::<_, anyhow::Error>(hit)
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!("引擎未按期触发预警：{e}"))?;
    assert_true(!warn.severity.to_string().is_empty(), "预警已落库且有严重级别");
    assert_eq2(warn.student_id, stu_w.clone(), "预警点名正是 老师A 班的学生");
    ok(format!(
        "预警触发成功：severity={}，signals={:?}",
        warn.severity, warn.signals
    ));

    // 3) 隔离：老师B（普通任课老师）没有读预警的权限 → 403，看不到任何预警
    let b_sees = b.get_warnings(None).await;
    assert_true(b_sees.is_err(), "老师B 无权拉取预警列表（403，看不到老师A的预警）");
    if let Err(e) = &b_sees {
        let status = format!("{e:?}");
        assert_true(
            status.contains("403") || status.to_lowercase().contains("forbidden"),
            format!("拒绝码为 403/forbidden（实得：{status}）"),
        );
    }

    // 4) 即便老师B 想直接看 A 班学生的档案也被拒（预警背后的数据同样隔离）
    assert_true(b.get_profile(&stu_w).await.is_err(), "老师B 也无法查看 A 班学生的档案");

    cleanup_ns(&pool, &ns).await?;
    println!("  🎉 预警触发正确，且对无权老师隔离");
    Ok(())
}

async fn login(user: &str, pass: &str) -> Result<HubClient> {
    let c = HubClient::new(&hub_addr(), "");
    c.login(user, pass)
        .await
        .map_err(|e| anyhow::anyhow!("登录 {user} 失败（{e}）"))?;
    Ok(c)
}