//! 场景一：多老师数据隔离（重点）。
//!
//! 播种 3 个老师（A/B/C，各管不同的班）和各自的学生，然后验证：
//!   - 每个老师只能看/批改**自己班**的学生；
//!   - 老师 B 点老师 A 班学生的档案 → 403（看不到别人的班）；
//!   - 老师 A 想给老师 B 班的学生批改 → 403（不能越权操作）；
//!   - Admin 能看到所有人的档案。

use anyhow::Result;
use hub_core::models::{Role, Subject};
use hub_sdk::HubClient;

use crate::shared::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn teacher_isolation() -> Result<()> {
    let ns = format!("{NS}iso_{}_", suffix());
    println!("\n========== 测试一：老师数据隔离 ==========");

    let pool = open_pool().await?;
    cleanup_ns(&pool, &ns).await?; // 清理上一轮同前缀残留

    // 3 位老师各管一个班；学生各 1 名，并给 A 班加一个对照组学生。
    seed_teacher(&pool, &format!("{ns}a"), "pw_a", Role::HeadTeacher, &["classA"]).await?;
    seed_teacher(&pool, &format!("{ns}b"), "pw_b", Role::Teacher, &["classB"]).await?;
    seed_teacher(&pool, &format!("{ns}c"), "pw_c", Role::Teacher, &["classC"]).await?;

    let stu_a = format!("{ns}stu_a"); // 属于 classA
    let stu_a2 = format!("{ns}stu_a2");
    let stu_b = format!("{ns}stu_b"); // 属于 classB
    let stu_c = format!("{ns}stu_c"); // 属于 classC
    seed_student(&pool, &stu_a, Some("classA")).await?;
    seed_student(&pool, &stu_a2, Some("classA")).await?;
    seed_student(&pool, &stu_b, Some("classB")).await?;
    seed_student(&pool, &stu_c, Some("classC")).await?;

    // 分别登录成 A / B / C / admin，各自用自己身份发请求。
    let a = login(&format!("{ns}a"), "pw_a").await?;
    let b = login(&format!("{ns}b"), "pw_b").await?;
    let c = login(&format!("{ns}c"), "pw_c").await?;
    let admin = login(&admin_user(), &admin_pass()).await?;

    // 1) 人人看得到自己班的学生（200）
    let pa = a.get_profile(&stu_a).await.map_err(fail("A 看自己学生"))?;
    assert_true(pa.student_id == student_id(&stu_a), "老师A 能看到自己班的学生");
    let pb = b.get_profile(&stu_b).await.map_err(fail("B 看自己学生"))?;
    assert_true(pb.student_id == student_id(&stu_b), "老师B 能看到自己班的学生");

    // 2) 跨班：B、C 都点不到 A 班学生的档案 → 403
    let b_see_a = b.get_profile(&stu_a).await;
    assert_true(b_see_a.is_err(), "老师B 打不开 老师A 班学生的档案（403）");
    if let Err(e) = &b_see_a {
        let status = format!("{e:?}");
        assert_true(
            status.contains("403") || status.to_lowercase().contains("forbidden"),
            format!("跨班访问的报错是 403/forbidden（实得：{status}）"),
        );
    }
    assert_true(c.get_profile(&stu_a).await.is_err(), "老师C 也没有权限看 A 班学生");
    assert_true(c.get_profile(&stu_b).await.is_err(), "老师C 也看不到 B 班学生");

    // 3) 越权批改：A 给 B 班学生打成绩 → 403（数据隔离挡住越权写）
    let cross = a.submit_grade(&stu_b, &format!("{ns}hw"), 80.0, Subject::Math, "regular").await;
    assert_true(cross.is_err(), "老师A 不能给 老师B 班的学生批改（403）");

    // 4) 正常批改：A 给 A 班学生打成绩 → 成功
    a.submit_grade(&stu_a, &format!("{ns}hw"), 88.0, Subject::Math, "regular")
        .await
        .map_err(fail("A 给本班学生批改"))?;
    ok("老师A 给本班学生批改成功");

    // 5) Admin 权限全通：能看到任何班的学生
    let pa = admin.get_profile(&stu_a).await.map_err(fail("admin 看 A 班学生"))?;
    assert_true(pa.student_id == student_id(&stu_a), "Admin 可以看到 老师A 班的学生");

    // 6) 确证“对面没污染”：B 班学生的档案里没有任何 A 班痕迹
    let pb = b
        .get_profile(&stu_b)
        .await
        .map_err(fail("B 复查自己学生"))?;
    let grades = pb
        .scores
        .get(&Subject::Math)
        .map(|h| h.records.len())
        .unwrap_or(0);
    assert_eq2(grades, 0, "老师B 的学生没被 老师A 的越权批改污染（本班 0 条成绩）");

    cleanup_ns(&pool, &ns).await?; // 收尾清场
    println!("  🎉 数据隔离通过");
    Ok(())
}

// ---------- 小型工具 ----------

fn fail(label: &'static str) -> impl Fn(anyhow::Error) -> anyhow::Error {
    move |e| anyhow::anyhow!("❌ FAIL: {label} —— {e}")
}

async fn login(user: &str, pass: &str) -> Result<HubClient> {
    let c = HubClient::new(&hub_addr(), "");
    c.login(user, pass).await.map_err(|e| anyhow::anyhow!("登录 {user} 失败（{e}）"))?;
    Ok(c)
}

fn student_id(s: &str) -> hub_core::models::StudentId {
    hub_core::models::StudentId(s.to_string())
}