//! # 存储层（方案 §二 schema；sqlx，禁 rusqlite）
//!
//! 检索一期用 `LIKE`（方案要求的 FTS5 留到后期——几百题规模毫秒级，够用）。
//! `add_item` 内建两道防线：**SimHash 判重告警**（不静默去重，疑似重复会报告
//! 给录入者裁决）与**知识点自动补建**（未建档的名直接建，录入零阻塞）。

use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};
use sqlx::Row;
use std::str::FromStr;

use crate::models::{ItemDraft, Quality, Paper, SCHEMA};
use crate::simhash::{self, DUP_THRESHOLD};
use crate::IbResult;

/// 打开（必要时创建）题库。
pub async fn open_db(path: &str) -> IbResult<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{path}"))
        .map_err(|e| crate::IbError::Db(e.to_string()))?
        .create_if_missing(true);
    let pool = SqlitePool::connect_with(opts)
        .await
        .map_err(|e| crate::IbError::Db(format!("打不开题库 {path}：{e}")))?;
    init_db(&pool).await?;
    Ok(pool)
}

/// 内存题库（测试）。
pub async fn open_db_memory() -> IbResult<SqlitePool> {
    let pool = SqlitePool::connect("sqlite::memory:")
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
    init_db(&pool).await?;
    Ok(pool)
}

pub async fn init_db(pool: &SqlitePool) -> IbResult<()> {
    sqlx::query(SCHEMA)
        .execute(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
    Ok(())
}

/// 题目行（含挂靠的知识点名，列表/检索共用）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct DbItem {
    pub id: i64,
    pub label: String,
    pub subject: String,
    pub qtype: String,
    pub stem: String,
    pub options: Vec<String>,
    pub answer: String,
    pub solution: String,
    pub diff_manual: Option<i32>,
    pub p_value: Option<f32>,
    pub disc_ctt: Option<f32>,
    pub point_biserial: Option<f32>,
    pub time_sec: i32,
    pub score: f32,
    pub use_count: i32,
    pub last_used_at: Option<i64>,
    pub quality: String,
    pub simhash: i64,
    pub knowledge: Vec<String>,
}

/// 入库一道题，返回 (新 id, 疑似重复的既有题)。
///
/// SimHash 判重**只告警不去重**——由录入者裁决（方案 §五：疑似重复）。
pub async fn add_item(pool: &SqlitePool, draft: &ItemDraft) -> IbResult<(i64, Vec<DupWarning>)> {
    let simhash = simhash::simhash64(&draft.stem);
    let similar = find_similar(pool, simhash, None).await?;
    let dups: Vec<DupWarning> = similar
        .into_iter()
        .filter(|s| s.hamming <= DUP_THRESHOLD)
        .collect();

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let options_json = if draft.options.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&draft.options).map_err(|e| crate::IbError::Db(e.to_string()))?)
    };

    let id: i64 = sqlx::query(
        "INSERT INTO item (label, subject, qtype, stem, options_json, answer, solution,
           diff_manual, time_sec, score, use_count, quality, simhash, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)",
    )
    .bind(&draft.label)
    .bind(&draft.subject)
    .bind(draft.qtype.as_str())
    .bind(&draft.stem)
    .bind(&options_json)
    .bind(&draft.answer)
    .bind(&draft.solution)
    .bind(draft.diff_manual)
    .bind(draft.time_sec)
    .bind(draft.score)
    .bind(Quality::Draft.as_str())
    .bind(simhash)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?
    .last_insert_rowid();

    // 知识点自动补建 + 挂靠
    for name in &draft.knowledge {
        let kid = ensure_knowledge(pool, &draft.subject, name).await?;
        sqlx::query(
            "INSERT OR IGNORE INTO item_knowledge (item_id, knowledge_id, weight) VALUES (?, ?, 1)",
        )
        .bind(id)
        .bind(kid)
        .execute(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
    }
    Ok((id, dups))
}

/// 疑似重复告警。
#[derive(Debug, Clone, serde::Serialize)]
pub struct DupWarning {
    pub id: i64,
    pub label: String,
    pub hamming: u32,
    pub stem_head: String,
}

/// 找与给定 SimHash 近似的既有题（汉明距离升序）。
pub async fn find_similar(
    pool: &SqlitePool,
    simhash: i64,
    exclude_id: Option<i64>,
) -> IbResult<Vec<DupWarning>> {
    let rows = sqlx::query("SELECT id, label, simhash, stem FROM item")
        .fetch_all(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
    let mut out: Vec<DupWarning> = rows
        .into_iter()
        .filter_map(|r| {
            let id: i64 = r.get("id");
            if Some(id) == exclude_id {
                return None;
            }
            let h: i64 = r.get("simhash");
            let stem: String = r.get("stem");
            Some(DupWarning {
                id,
                label: r.get::<String, _>("label"),
                hamming: simhash::hamming(simhash, h),
                stem_head: stem.chars().take(24).collect(),
            })
        })
        .filter(|w| w.hamming <= DUP_THRESHOLD)
        .collect();
    out.sort_by_key(|w| w.hamming);
    Ok(out)
}

/// 知识点不存在则建（录入零阻塞），返回 id。
async fn ensure_knowledge(pool: &SqlitePool, subject: &str, name: &str) -> IbResult<i64> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM knowledge WHERE subject = ? AND name = ?",
    )
    .bind(subject)
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    if let Some(id) = found {
        return Ok(id);
    }
    let id: i64 = sqlx::query("INSERT INTO knowledge (parent_id, subject, name) VALUES (NULL, ?, ?)")
        .bind(subject)
        .bind(name)
        .execute(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?
        .last_insert_rowid();
    Ok(id)
}

/// 列出题目（可按学科过滤）。
pub async fn list_items(pool: &SqlitePool, subject: Option<&str>) -> IbResult<Vec<DbItem>> {
    let rows = match subject {
        Some(s) => {
            sqlx::query("SELECT * FROM item WHERE subject = ? ORDER BY id")
                .bind(s)
                .fetch_all(pool)
                .await
        }
        None => {
            sqlx::query("SELECT * FROM item ORDER BY id").fetch_all(pool).await
        }
    }
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(row_to_item(pool, r).await?);
    }
    Ok(out)
}

/// 关键词检索（一期 LIKE；题干/答案/解析任一命中即返回）。
pub async fn search_items(pool: &SqlitePool, kw: &str) -> IbResult<Vec<DbItem>> {
    let like = format!("%{kw}%");
    let rows = sqlx::query(
        "SELECT * FROM item
         WHERE stem LIKE ?1 OR answer LIKE ?1 OR solution LIKE ?1 OR label LIKE ?1
         ORDER BY id",
    )
    .bind(&like)
    .fetch_all(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(row_to_item(pool, r).await?);
    }
    Ok(out)
}

/// 按 id 取题（组卷落库用）。
pub async fn get_items(pool: &SqlitePool, ids: &[i64]) -> IbResult<Vec<DbItem>> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let r = sqlx::query("SELECT * FROM item WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .map_err(|e| crate::IbError::Db(format!("题目 {id} 不存在：{e}")))?;
        out.push(row_to_item(pool, r).await?);
    }
    Ok(out)
}

async fn row_to_item(pool: &SqlitePool, r: sqlx::sqlite::SqliteRow) -> IbResult<DbItem> {
    let id: i64 = r.get("id");
    let options_json: Option<String> = r.get("options_json");
    let options: Vec<String> = options_json
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let krows = sqlx::query(
        "SELECT k.name FROM item_knowledge ik JOIN knowledge k ON k.id = ik.knowledge_id
         WHERE ik.item_id = ? ORDER BY k.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    Ok(DbItem {
        id,
        label: r.get("label"),
        subject: r.get("subject"),
        qtype: r.get("qtype"),
        stem: r.get("stem"),
        options,
        answer: r.get("answer"),
        solution: r.get("solution"),
        diff_manual: r.get("diff_manual"),
        p_value: r.get("p_value"),
        disc_ctt: r.get("disc_ctt"),
        point_biserial: r.get("point_biserial"),
        time_sec: r.get("time_sec"),
        score: r.get("score"),
        use_count: r.get("use_count"),
        last_used_at: r.get("last_used_at"),
        quality: r.get("quality"),
        simhash: r.get("simhash"),
        knowledge: krows.into_iter().map(|k| k.get::<String, _>("name")).collect(),
    })
}

/// 试卷元信息（`save_paper` 的入参包，避免八连参）。
pub struct NewPaper<'a> {
    pub title: &'a str,
    pub subject: &'a str,
    pub spec_json: &'a str,
    pub seed: i64,
    pub total_score: f32,
    pub pred_difficulty: Option<f32>,
}

/// 试卷落库（paper + paper_item），返回纸卷 id。
pub async fn save_paper(
    pool: &SqlitePool,
    meta: &NewPaper<'_>,
    items: &[(i64, f32, String)], // (item_id, score, section)
) -> IbResult<i64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let paper_id: i64 = sqlx::query(
        "INSERT INTO paper (title, subject, spec_json, seed, total_score, pred_difficulty,
           created_at, source) VALUES (?, ?, ?, ?, ?, ?, ?, 'auto')",
    )
    .bind(meta.title)
    .bind(meta.subject)
    .bind(meta.spec_json)
    .bind(meta.seed)
    .bind(meta.total_score)
    .bind(meta.pred_difficulty)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?
    .last_insert_rowid();

    for (seq, (item_id, score, section)) in items.iter().enumerate() {
        sqlx::query(
            "INSERT INTO paper_item (paper_id, item_id, seq, score, section) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(paper_id)
        .bind(item_id)
        .bind(seq as i64)
        .bind(score)
        .bind(section)
        .execute(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
    }
    Ok(paper_id)
}

/// 组卷成功后记账曝光（use_count + 1、last_used_at = now）。
pub async fn mark_used(pool: &SqlitePool, ids: &[i64]) -> IbResult<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    for id in ids {
        sqlx::query("UPDATE item SET use_count = use_count + 1, last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| crate::IbError::Db(e.to_string()))?;
    }
    Ok(())
}

/// 取纸卷（打印试卷文本用）。
pub async fn get_paper(pool: &SqlitePool, paper_id: i64) -> IbResult<(Paper, Vec<(DbItem, f32, String)>)> {
    let r = sqlx::query("SELECT * FROM paper WHERE id = ?")
        .bind(paper_id)
        .fetch_one(pool)
        .await
        .map_err(|e| crate::IbError::Db(format!("试卷 {paper_id} 不存在：{e}")))?;
    let paper = Paper {
        id: r.get("id"),
        title: r.get("title"),
        subject: r.get("subject"),
        spec_json: r.get("spec_json"),
        seed: r.get("seed"),
        total_score: r.get("total_score"),
        pred_difficulty: r.get("pred_difficulty"),
        source: r.get("source"),
    };
    let rows = sqlx::query(
        "SELECT pi.item_id, pi.score, pi.section FROM paper_item pi
         WHERE pi.paper_id = ? ORDER BY pi.seq",
    )
    .bind(paper_id)
    .fetch_all(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    let mut items = Vec::new();
    for row in rows {
        let item_id: i64 = row.get("item_id");
        let mut it = get_items(pool, &[item_id]).await?;
        items.push((it.remove(0), row.get::<f32, _>("score"), row.get::<String, _>("section")));
    }
    Ok((paper, items))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::QType;

    fn draft(label: &str, stem: &str) -> ItemDraft {
        ItemDraft {
            label: label.into(),
            subject: "数学".into(),
            qtype: QType::Single,
            stem: stem.into(),
            options: vec!["对".into(), "错".into()],
            answer: "A".into(),
            solution: String::new(),
            diff_manual: Some(3),
            knowledge: vec!["集合".into()],
            time_sec: 60,
            score: 2.0,
        }
    }

    #[tokio::test]
    async fn add_search_and_dup_warning() {
        let pool = open_db_memory().await.unwrap();
        let (id1, d1) = add_item(&pool, &draft("T1", "已知集合 A = {1,2,3}，则 |A| = ？"))
            .await
            .unwrap();
        assert!(id1 > 0);
        assert!(d1.is_empty(), "第一题不应告警重复");

        // 换数字的同题 → 疑似重复告警
        let (_id2, d2) = add_item(&pool, &draft("T2", "已知集合 B = {1,2,3,4}，则 |B| = ？"))
            .await
            .unwrap();
        assert_eq!(d2.len(), 1);
        assert_eq!(d2[0].id, id1);

        let found = search_items(&pool, "集合").await.unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].knowledge, vec!["集合".to_string()]);

        let none = search_items(&pool, "三角函数").await.unwrap();
        assert!(none.is_empty());
    }
}
