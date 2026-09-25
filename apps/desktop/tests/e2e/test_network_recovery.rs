//! 场景四：网络中断后重连能恢复，数据不丢。
//!
//! 模拟“一台电脑的网线被拔了又插上”：
//!   1. 连上中枢，提交一条成绩（作为“已同步”的基线）；
//!   2. 用 `docker stop` 停掉 hub-api 容器（断网）→ 提交新成绩必然失败；
//!   3. 用 `docker start` 重启中枢（恢复）→ 重新登录、再提交一条；
//!   4. 最终档案里应有“断网前”和“恢复后”两条成绩，一条不少。
//!
//! 需要 `docker` 命令 + `E2E_CONTAINER` 环境变量（compose 会注入）；
//! 若两者不可用，本场景礼貌跳过，其余场景照常判定。

use anyhow::Result;
use hub_core::models::{Role, Subject};
use hub_sdk::HubClient;

use crate::shared::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn network_recovery() -> Result<()> {
    let ns = format!("{NS}net_{}_", suffix());
    println!("\n========== 测试四：断网后重连恢复 ==========");

    let pool = open_pool().await?;
    cleanup_ns(&pool, &ns).await?;

    let teacher = format!("{ns}net");
    let stu = format!("{ns}stu");
    seed_teacher(&pool, &teacher, "pw", Role::HeadTeacher, &["classN"]).await?;
    seed_student(&pool, &stu, Some("classN")).await?;

    let client = HubClient::new(&hub_addr(), "");
    client
        .login(&teacher, "pw")
        .await
        .map_err(|e| anyhow::anyhow!("首登失败：{e}"))?;

    // 0) 前置检查：中枢此刻在线，且容器编排可用，否则跳过（不判失败）
    if !hub_reachable().await {
        snip("中枢当前不可达，跳过断网恢复场景（检查 HUB_ADDR 与 hub-api）");
        cleanup_ns(&pool, &ns).await?;
        return Ok(());
    }
    if e2e_container().is_none() {
        snip("未配置 E2E_CONTAINER（docker 编排），跳过断网恢复场景");
        cleanup_ns(&pool, &ns).await?;
        return Ok(());
    }

    // 1) 断网前：提交一条基线成绩并确认落库
    let hw_before = format!("{ns}hw_before");
    client.submit_grade(&stu, &hw_before, 70.0, Subject::Math, "regular")
        .await
        .map_err(|e| anyhow::anyhow!("断网前提交失败：{e}"))?;
    wait_until(
        "断网前成绩落库",
        10,
        || async {
            let mut out = false;
            if let Ok(p) = client.get_profile(&stu).await {
                out = p
                    .scores
                    .get(&Subject::Math)
                    .map(|h| h.records.iter().any(|r| r.assignment_id == hw_before))
                    .unwrap_or(false);
            }
            Ok::<_, anyhow::Error>(Some(out))
        },
    )
    .await?;
    ok("断网前成绩已同步（基线 1 条）");

    // 2) 停掉中枢（网络中断）
    if let Err(e) = stop_hub().await {
        snip(format!("跳过：无法停中枢容器（{e}）"));
        cleanup_ns(&pool, &ns).await?;
        return Ok(());
    }
    wait_until(
        "中枢已不可达",
        20,
        || async { Ok::<_, anyhow::Error>(Some(!hub_reachable().await)) }, // 等到从在线→不在线
    )
    .await
    .map_err(|_| anyhow::anyhow!("停服后中枢仍可达：docker stop 没生效？"))?;
    ok("已断网（hub-api 容器停止，中枢不可达）");

    // 3) 断网期间提交 → 必然失败（网络不通），证明确实断了
    let hw_down = format!("{ns}hw_down");
    let r = client.submit_grade(&stu, &hw_down, 55.0, Subject::Math, "regular").await;
    assert_true(r.is_err(), "断网期间提交成绩失败（符合预期：连接被拒）");
    if let Err(e) = &r {
        println!("    └─ 断网报错样例：{e}");
    }

    // 4) 重启中枢（恢复网络）并重新登录
    start_hub().await.map_err(|e| anyhow::anyhow!("重启中枢失败：{e}"))?;
    wait_until(
        "中枢恢复在线",
        30,
        || async { Ok::<_, anyhow::Error>(Some(hub_reachable().await)) },
    )
    .await
    .map_err(|_| anyhow::anyhow!("重启后中枢仍未在线？"))?;
    ok("网络恢复（hub-api 容器重启，中枢可达）");

    client
        .login(&teacher, "pw")
        .await
        .map_err(|e| anyhow::anyhow!("恢复后重登失败：{e}"))?;
    let hw_after = format!("{ns}hw_after");
    client.submit_grade(&stu, &hw_after, 90.0, Subject::Math, "regular")
        .await
        .map_err(|e| anyhow::anyhow!("恢复后提交失败：{e}"))?;

    // 5) 最终验证：断网前 + 恢复后两条都在，数据一条没丢
    wait_until(
        "断网前后成绩都到齐",
        15,
        || async {
            let mut out = None;
            if let Ok(p) = client.get_profile(&stu).await {
                let ids: Vec<String> = p
                    .scores
                    .get(&Subject::Math)
                    .map(|h| h.records.iter().map(|r| r.assignment_id.clone()).collect())
                    .unwrap_or_default();
                if ids.contains(&hw_before) && ids.contains(&hw_after) {
                    out = Some(ids);
                }
            }
            Ok::<_, anyhow::Error>(out)
        },
    )
    .await?;
    ok("断网前后的成绩均已恢复并留存");

    cleanup_ns(&pool, &ns).await?;
    println!("  🎉 断网重连恢复通过");
    Ok(())
}