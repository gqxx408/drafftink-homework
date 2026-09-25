//! 场景二：并发成绩提交，不丢数据、不重复。
//!
//! 老师 A 用 10 个并发 `submit_grade` 同时给同一名学生打不同作业的成绩，
//! 然后确认：
//!   - 10 个请求全部成功（HTTP 200）；
//!   - 学生档案里这条学科的历史恰好有 10 条记录；
//!   - 每次作业的 assignment_id 各出现且只出现一次（无重复、无丢失）。

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use hub_core::models::{Role, Subject};
use hub_sdk::HubClient;

use crate::shared::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_grades() -> Result<()> {
    let ns = format!("{NS}cgr_{}_", suffix());
    println!("\n========== 测试二：并发成绩不丢不重 ==========");

    let pool = open_pool().await?;
    cleanup_ns(&pool, &ns).await?;

    let teacher = format!("{ns}gr");
    let stu = format!("{ns}stu");
    seed_teacher(&pool, &teacher, "pw", Role::HeadTeacher, &["classG"]).await?;
    seed_student(&pool, &stu, Some("classG")).await?;

    let client = Arc::new(HubClient::new(&hub_addr(), ""));
    client
        .login(&teacher, "pw")
        .await
        .map_err(|e| anyhow::anyhow!("登录失败：{e}"))?;

    // 10 个并发发布任务，作业 id 各不相同（hw-0..hw-9），成绩 80~95。
    const N: usize = 10;
    let tasks: Vec<_> = (0..N)
        .map(|i| {
            let c = Arc::clone(&client); // 多线程共享同一登录态：`submit_grade` 只取 &self
            let stu = stu.clone(); // `async move` 会把捕获值搬进任务，这里克隆一份给它
            let ns = ns.clone();
            tokio::spawn(async move {
                let aid = format!("{ns}hw_{i}");
                c.submit_grade(&stu, &aid, 80.0 + i as f32, Subject::Math, "regular")
                    .await
            })
        })
        .collect();

    // 0) 全部请求返回成功
    for (i, t) in tasks.into_iter().enumerate() {
        t.await
            .map_err(|e| anyhow::anyhow!("并发任务 {i} 崩溃：{e}"))?
            .map_err(|e| anyhow::anyhow!("提交 hw_{i} 失败：{e}"))?;
    }
    ok(format!("{N} 个并发 submit_grade 请求全部返回成功"));

    // 1) 轮询直到档案里集齐 10 条记录（事件总线是异步落库的）
    let records: Vec<hub_core::models::ScoreRecord> = wait_until(
        &format!("{N} 条成绩全部落库"),
        15,
        || async {
            // 瞬时错误或尚未集齐 → 一律丢 None，继续等；
            let mut out = None;
            if let Ok(p) = client.get_profile(&stu).await {
                if let Some(h) = p.scores.get(&Subject::Math) {
                    if h.records.len() == N {
                        out = Some(h.records.clone());
                    }
                }
            }
            Ok::<_, anyhow::Error>(out)
        },
    )
    .await?;

    // 2) 每份作业恰好出现一次：无重复、无丢失
    let mut seen: HashMap<String, usize> = HashMap::new();
    for r in &records {
        *seen.entry(r.assignment_id.clone()).or_default() += 1;
    }
    assert_eq2(records.len(), N, "档案里成绩记录总条数 = 并发数（无丢失）");
    assert_eq2(
        seen.len(),
        N,
        format!("不同的作业 id 数量 = 并发数（无重复：实际 {seen:?}）"),
    );
    for i in 0..N {
        let aid = format!("{ns}hw_{i}");
        assert_eq2(
            seen.get(&aid).copied().unwrap_or(0),
            1,
            format!("作业 {aid} 只出现 1 次"),
        );
    }

    cleanup_ns(&pool, &ns).await?;
    println!("  🎉 并发成绩提交通过（不丢、不重）");
    Ok(())
}