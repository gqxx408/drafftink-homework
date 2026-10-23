//! # CTT 回写闭环（G8：设计方案《分析仪》§八 的隐藏主线）
//!
//! 成绩分析仪 `ga export-itemstat` 产出 `drafftink.grade-analyzer.itemstat/1`
//! JSON，本模块把它吃进题库：
//!
//! ```text
//! 分析仪 itemstat（P / D / 点二列 / 无效干扰项）
//!        │  ib sync-ctt
//!        ▼
//! item 表：p_value / disc_ctt / point_biserial
//!        ├→ 负区分度题自动置 quality = 'deprecated'（复核答案前先冻结）
//!        └→ 无效干扰项 → 改写提示清单
//! ```
//!
//! **对齐键是 `label`**（题目录入时的题号标签，如 `T1`）：同一 label 在题库里
//! 出现多题时全部更新并列入 `ambiguous` 告警；匹配不到的列入 `unmatched`。
//! **可信度门槛沿用分析仪口径**：`reliable = false`（n<30）的指标**不回写**——
//! 小样本指标不可信，宁可少说不可错说。

use serde::Deserialize;
use sqlx::sqlite::SqlitePool;
use sqlx::Row;

use crate::IbResult;

/// itemstat 载荷（分析仪导出的 JSON 结构）。
#[derive(Debug, Clone, Deserialize)]
pub struct ItemstatPayload {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub note: Option<String>,
    pub items: Vec<ItemstatEntry>,
}

/// 单题指标（键名与分析仪 `export_itemstat_json` 的 snake_case 一致）。
#[derive(Debug, Clone, Deserialize)]
pub struct ItemstatEntry {
    pub exam: String,
    pub item: String,
    pub p_value: Option<f32>,
    pub disc_d: Option<f32>,
    pub point_biserial: Option<f32>,
    #[serde(default)]
    pub nonfunctioning: Option<serde_json::Value>,
    pub n_valid: Option<i64>,
    pub reliable: Option<bool>,
}

/// 回写结果。
#[derive(Debug, Default, serde::Serialize)]
pub struct SyncOutcome {
    /// 实际更新的题目数。
    pub updated: usize,
    /// 负区分度 → 已置 deprecated 的 label。
    pub deprecated: Vec<String>,
    /// 一个 label 匹配到多题（全部更新了，提醒人工核对）。
    pub ambiguous: Vec<String>,
    /// 没匹配到任何题的 label。
    pub unmatched: Vec<String>,
    /// n<30 未回写的 label（可信度门槛）。
    pub skipped_small_n: Vec<String>,
    /// 无效干扰项改写提示清单。
    pub rewrite_hints: Vec<String>,
}

/// 从 JSON 文本解析载荷。
pub fn parse_payload(json: &str) -> IbResult<ItemstatPayload> {
    let p: ItemstatPayload =
        serde_json::from_str(json).map_err(|e| crate::IbError::Parse(format!("itemstat JSON 解析失败：{e}")))?;
    if !p.schema.starts_with("drafftink.grade-analyzer.itemstat/") {
        return Err(crate::IbError::Parse(format!(
            "schema 不匹配：{}（期望 drafftink.grade-analyzer.itemstat/1）",
            p.schema
        )));
    }
    Ok(p)
}

/// 执行回写（按 label 匹配；`subject` 为空则不限学科）。
pub async fn apply_itemstat(
    pool: &SqlitePool,
    payload: &ItemstatPayload,
    subject: Option<&str>,
) -> IbResult<SyncOutcome> {
    let mut out = SyncOutcome::default();

    for e in &payload.items {
        // 可信度门槛：n<30 不回写
        if e.reliable == Some(false) || e.n_valid.is_some_and(|n| n < 30) {
            out.skipped_small_n.push(e.item.clone());
            continue;
        }

        // 找 label 匹配的题
        let rows = match subject {
            Some(s) => {
                sqlx::query("SELECT id FROM item WHERE label = ? AND subject = ?")
                    .bind(&e.item)
                    .bind(s)
                    .fetch_all(pool)
                    .await
            }
            None => {
                sqlx::query("SELECT id FROM item WHERE label = ?")
                    .bind(&e.item)
                    .fetch_all(pool)
                    .await
            }
        }
        .map_err(|err| crate::IbError::Db(err.to_string()))?;

        if rows.is_empty() {
            out.unmatched.push(e.item.clone());
            continue;
        }
        if rows.len() > 1 {
            out.ambiguous.push(format!(
                "{}（匹配到 {} 题）",
                e.item,
                rows.len()
            ));
        }

        for r in rows {
            let id: i64 = r.get("id");
            // 负区分度：最强警报——冻结待复核
            let deprecated = e.disc_d.is_some_and(|d| d < 0.0);
            sqlx::query(
                "UPDATE item SET p_value = ?, disc_ctt = ?, point_biserial = ?,
                   quality = CASE WHEN ? THEN 'deprecated' ELSE quality END
                 WHERE id = ?",
            )
            .bind(e.p_value)
            .bind(e.disc_d)
            .bind(e.point_biserial)
            .bind(deprecated)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|err| crate::IbError::Db(err.to_string()))?;
            out.updated += 1;
            if deprecated {
                out.deprecated.push(e.item.clone());
            }
        }

        // 无效干扰项 → 改写提示
        if let Some(nf) = &e.nonfunctioning {
            if let Some(list) = nf.as_array() {
                if !list.is_empty() {
                    let names: Vec<String> = list
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect();
                    out
                        .rewrite_hints
                        .push(format!("{}（{}）：无效干扰项 {} —— 改写或删除", e.item, e.exam, names.join("、")));
                }
            }
        }
    }

    // 负区分度在报告里排前面（最强警报优先看）
    out.deprecated.sort();
    out.deprecated.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ItemDraft;
    use crate::db::{add_item, open_db_memory};

    const SAMPLE: &str = r#"{
      "schema": "drafftink.grade-analyzer.itemstat/1",
      "items": [
        {"exam": "月考一", "item": "T1", "p_value": 0.7, "disc_d": -0.3, "point_biserial": -0.1, "nonfunctioning": ["C"], "n_valid": 40, "reliable": true},
        {"exam": "月考一", "item": "T2", "p_value": 0.5, "disc_d": 0.4, "point_biserial": 0.5, "nonfunctioning": [], "n_valid": 40, "reliable": true},
        {"exam": "月考一", "item": "T3", "p_value": 0.6, "disc_d": 0.3, "point_biserial": 0.3, "n_valid": 20, "reliable": false},
        {"exam": "月考一", "item": "T99", "p_value": 0.5, "disc_d": 0.3, "n_valid": 40, "reliable": true}
      ]
    }"#;

    fn draft(label: &str) -> ItemDraft {
        ItemDraft {
            label: label.into(),
            subject: "数学".into(),
            qtype: crate::models::QType::Single,
            stem: format!("题干{label}内容不同集合函数三角"),
            options: vec!["A".into(), "B".into()],
            answer: "A".into(),
            solution: String::new(),
            diff_manual: None,
            knowledge: vec![],
            time_sec: 60,
            score: 2.0,
        }
    }

    #[tokio::test]
    async fn sync_deprecates_negative_disc_and_respects_reliability() {
        let pool = open_db_memory().await.unwrap();
        add_item(&pool, &draft("T1")).await.unwrap();
        add_item(&pool, &draft("T2")).await.unwrap();
        add_item(&pool, &draft("T3")).await.unwrap();

        let payload = parse_payload(SAMPLE).unwrap();
        let out = apply_itemstat(&pool, &payload, Some("数学")).await.unwrap();

        assert_eq!(out.updated, 2, "T1/T2 回写；T3 小样本跳过；T99 未匹配");
        assert_eq!(out.deprecated, vec!["T1".to_string()], "负区分度 → deprecated");
        assert_eq!(out.skipped_small_n, vec!["T3".to_string()]);
        assert_eq!(out.unmatched, vec!["T99".to_string()]);
        assert_eq!(out.rewrite_hints.len(), 1);
        assert!(out.rewrite_hints[0].contains("C"));

        // 库里核实
        let items = crate::db::search_items(&pool, "题干T1").await.unwrap();
        assert_eq!(items[0].quality, "deprecated");
        assert_eq!(items[0].p_value, Some(0.7));
        assert_eq!(items[0].disc_ctt, Some(-0.3));
        // T3 不动
        let t3 = crate::db::search_items(&pool, "题干T3").await.unwrap();
        assert!(t3[0].p_value.is_none());
    }

    #[test]
    fn bad_schema_rejected() {
        assert!(parse_payload(r#"{"schema":"x/1","items":[]}"#).is_err());
    }
}
