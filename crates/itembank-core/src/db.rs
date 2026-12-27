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
    // 存量库升级：`CREATE TABLE IF NOT EXISTS` 不会补新列，按幂等 ALTER 补齐。
    for ddl in [
        "ALTER TABLE item ADD COLUMN examgen_item_id TEXT",
        "ALTER TABLE item ADD COLUMN examgen_commit TEXT",
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_item_examgen_ref \
         ON item(examgen_item_id, examgen_commit) WHERE examgen_item_id IS NOT NULL",
    ] {
        if let Err(e) = sqlx::query(ddl).execute(pool).await {
            // 新库已由 SCHEMA 建出列/索引；仅忽略重复列，其它错误照常上抛。
            if !e.to_string().contains("duplicate column name") {
                return Err(crate::IbError::Db(e.to_string()));
            }
        }
    }
    Ok(())
}

/// 题库里出现过的第一个学科（CLI 缺省推断用；空库返回 None）。
pub async fn first_subject(pool: &SqlitePool) -> IbResult<Option<String>> {
    let row: Option<String> = sqlx::query_scalar("SELECT subject FROM item LIMIT 1")
        .fetch_optional(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
    Ok(row)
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
    /// examgen 题目稳定 ID（P2 引用，本地题为 None）。
    pub examgen_item_id: Option<String>,
    /// 该引用对应的 examgen 试卷 commit（P2 引用）。
    pub examgen_commit: Option<String>,
    pub knowledge: Vec<String>,
    /// 挂靠知识点的全路径（`代数/函数/二次函数`；含每一级）。
    pub knowledge_paths: Vec<String>,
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

    // 知识点：`A/B/C` 路径逐级补建（幂等：同父同名只建一次）
    for kp in &draft.knowledge {
        for leaf in ensure_knowledge_path(pool, &draft.subject, kp).await? {
            sqlx::query(
                "INSERT OR IGNORE INTO item_knowledge (item_id, knowledge_id, weight) VALUES (?, ?, 1)",
            )
            .bind(id)
            .bind(leaf)
            .execute(pool)
            .await
            .map_err(|e| crate::IbError::Db(e.to_string()))?;
        }
    }
    Ok((id, dups))
}

/// 按 examgen 引用幂等导入一道题（P2 主链第一段）。
///
/// 同一 `(examgen_item_id, examgen_commit)` 重复导入只更新引用的题目内容，
/// 绝不覆盖 homework 本地的教学数据（use_count / p_value / disc_ctt / last_used_at）。
/// 返回本地 item.id。
pub async fn upsert_imported_item(
    pool: &SqlitePool,
    draft: &ItemDraft,
    examgen_item_id: &str,
    examgen_commit: &str,
) -> IbResult<i64> {
    let simhash = simhash::simhash64(&draft.stem);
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
           diff_manual, time_sec, score, use_count, quality, simhash, created_at,
           examgen_item_id, examgen_commit)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?)
         ON CONFLICT(examgen_item_id, examgen_commit) WHERE examgen_item_id IS NOT NULL
         DO UPDATE SET
           label = excluded.label,
           subject = excluded.subject,
           qtype = excluded.qtype,
           stem = excluded.stem,
           options_json = excluded.options_json,
           answer = excluded.answer,
           solution = excluded.solution,
           diff_manual = excluded.diff_manual,
           time_sec = excluded.time_sec,
           score = excluded.score,
           quality = excluded.quality,
           simhash = excluded.simhash
         RETURNING id",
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
    .bind(Quality::Ok.as_str())
    .bind(simhash)
    .bind(now)
    .bind(examgen_item_id)
    .bind(examgen_commit)
    .fetch_one(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?
    .get("id");

    for kp in &draft.knowledge {
        for leaf in ensure_knowledge_path(pool, &draft.subject, kp).await? {
            sqlx::query(
                "INSERT OR IGNORE INTO item_knowledge (item_id, knowledge_id, weight) VALUES (?, ?, 1)",
            )
            .bind(id)
            .bind(leaf)
            .execute(pool)
            .await
            .map_err(|e| crate::IbError::Db(e.to_string()))?;
        }
    }
    Ok(id)
}

/// 知识点筛选（路径或裸名；recursive = 含子树）。
#[derive(Debug, Clone)]
pub struct KpFilter {
    pub path: String,
    pub recursive: bool,
    /// 学科作用域（树按学科建；空 = 全库）。
    pub subject: String,
}

/// `A/B/C` 路径逐级补建，返回**每一级**的 id（题目挂靠到全部层级——
/// 这样按任意祖先筛选都能命中，树统计也直接）。
pub async fn ensure_knowledge_path(
    pool: &SqlitePool,
    subject: &str,
    path: &str,
) -> IbResult<Vec<i64>> {
    let mut ids = Vec::new();
    let mut parent: Option<i64> = None;
    for seg in path.split('/').filter(|s| !s.trim().is_empty()) {
        let seg = seg.trim();
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM knowledge
             WHERE subject = ? AND name = ? AND IFNULL(parent_id, 0) = IFNULL(?, 0)",
        )
        .bind(subject)
        .bind(seg)
        .bind(parent.unwrap_or(0))
        .fetch_optional(pool)
        .await
        .map_err(|e| crate::IbError::Db(e.to_string()))?;
        let id = match found {
            Some(id) => id,
            None => sqlx::query(
                "INSERT INTO knowledge (parent_id, subject, name) VALUES (?, ?, ?)",
            )
            .bind(parent)
            .bind(subject)
            .bind(seg)
            .execute(pool)
            .await
            .map_err(|e| crate::IbError::Db(e.to_string()))?
            .last_insert_rowid(),
        };
        ids.push(id);
        parent = Some(id);
    }
    Ok(ids)
}

/// 知识树节点（含统计：子树题数 + 均区分度）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct KpNode {
    pub id: i64,
    pub name: String,
    /// 全路径（`代数/函数/二次函数`）。
    pub path: String,
    /// 直接挂靠本题的题数。
    pub own_count: i64,
    /// 子树（含自身）总题数。
    pub total_count: i64,
    /// 子树内有区分度数据的题的均区分度（题库健康度一眼看）。
    pub mean_disc: Option<f32>,
    pub children: Vec<KpNode>,
}

/// 取某学科的知识树（深度优先；题数/均 D 走子树聚合）。
pub async fn knowledge_tree(
    pool: &SqlitePool,
    subject: Option<&str>,
) -> IbResult<Vec<KpNode>> {
    // 1) 全部节点（subject = None 时跨学科；跨学科重名由 path 展示消歧）
    let rows = match subject {
        Some(s) => {
            sqlx::query("SELECT id, parent_id, name FROM knowledge WHERE subject = ?")
                .bind(s)
                .fetch_all(pool)
                .await
        }
        None => {
            sqlx::query("SELECT id, parent_id, name FROM knowledge")
                .fetch_all(pool)
                .await
        }
    }
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    struct Raw {
        id: i64,
        parent: Option<i64>,
        name: String,
    }
    let nodes: Vec<Raw> = rows
        .into_iter()
        .map(|r| Raw {
            id: r.get("id"),
            parent: r.get("parent_id"),
            name: r.get("name"),
        })
        .collect();
    if nodes.is_empty() {
        return Ok(Vec::new());
    }

    // 2) 每题 → 挂靠的知识点 id 集合（挂靠到每一级；子树统计按去重题集算）
    let ik = match subject {
        Some(s) => {
            sqlx::query(
                "SELECT ik.knowledge_id AS kid, ik.item_id AS iid, i.disc_ctt AS disc
                 FROM item_knowledge ik JOIN item i ON i.id = ik.item_id WHERE i.subject = ?",
            )
            .bind(s)
            .fetch_all(pool)
            .await
        }
        None => {
            sqlx::query(
                "SELECT ik.knowledge_id AS kid, ik.item_id AS iid, i.disc_ctt AS disc
                 FROM item_knowledge ik JOIN item i ON i.id = ik.item_id",
            )
            .fetch_all(pool)
            .await
        }
    }
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    use std::collections::{HashMap, HashSet};
    let mut items_by_kid: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut disc_of: HashMap<i64, Option<f32>> = HashMap::new();
    for r in ik {
        let kid: i64 = r.get("kid");
        let iid: i64 = r.get("iid");
        let disc: Option<f32> = r.get("disc");
        items_by_kid.entry(kid).or_default().insert(iid);
        disc_of.entry(iid).or_insert(disc);
    }

    // 3) 自底向上聚合（id 小的先算——父先于子插入；逆序即子先于父）。
    //    子树题集 = 本级 ∪ 全部子节点题集（去重——一题挂多级只算一次）
    let mut path_of: HashMap<i64, String> = HashMap::new();
    let mut subtree_items: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut children_of: HashMap<Option<i64>, Vec<i64>> = HashMap::new();
    let mut order: Vec<i64> = nodes.iter().map(|n| n.id).collect();
    order.sort_unstable();
    for n in &nodes {
        let p = n.parent;
        let parent_path = p.and_then(|pid| path_of.get(&pid)).cloned().unwrap_or_default();
        path_of.insert(
            n.id,
            if parent_path.is_empty() {
                n.name.clone()
            } else {
                format!("{parent_path}/{}", n.name)
            },
        );
        children_of.entry(p).or_default().push(n.id);
    }
    for &id in order.iter().rev() {
        let mut set: HashSet<i64> = items_by_kid.get(&id).cloned().unwrap_or_default();
        for cid in children_of.get(&Some(id)).cloned().unwrap_or_default() {
            if let Some(cset) = subtree_items.get(&cid) {
                set.extend(cset.iter().copied());
            }
        }
        subtree_items.insert(id, set);
    }

    // 4) 递归建树（根 = parent 为 NULL 或父不在本学科）
    fn build(
        id: i64,
        nodes: &[Raw],
        children_of: &HashMap<Option<i64>, Vec<i64>>,
        path_of: &HashMap<i64, String>,
        items_by_kid: &HashMap<i64, HashSet<i64>>,
        subtree_items: &HashMap<i64, HashSet<i64>>,
        disc_of: &HashMap<i64, Option<f32>>,
    ) -> KpNode {
        let raw = nodes.iter().find(|n| n.id == id).expect("node exists");
        let sub = subtree_items.get(&id);
        let total_count = sub.map(|s| s.len() as i64).unwrap_or(0);
        let own_count = items_by_kid.get(&id).map(|s| s.len() as i64).unwrap_or(0);
        // 均区分度：子树去重题集内，有数据的题各计一次
        let (sum, n) = sub
            .map(|s| {
                s.iter().fold((0.0f64, 0i64), |(acc, cnt), iid| {
                    match disc_of.get(iid).and_then(|d| *d) {
                        Some(d) => (acc + d as f64, cnt + 1),
                        None => (acc, cnt),
                    }
                })
            })
            .unwrap_or((0.0, 0));
        KpNode {
            id,
            name: raw.name.clone(),
            path: path_of.get(&id).cloned().unwrap_or_default(),
            own_count,
            total_count,
            mean_disc: if n > 0 {
                Some((sum / n as f64) as f32)
            } else {
                None
            },
            children: children_of
                .get(&Some(id))
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|c| {
                    build(
                        c,
                        nodes,
                        children_of,
                        path_of,
                        items_by_kid,
                        subtree_items,
                        disc_of,
                    )
                })
                .collect(),
        }
    }
    let roots: Vec<i64> = nodes
        .iter()
        .filter(|n| n.parent.is_none() || !nodes.iter().any(|m| Some(m.id) == n.parent))
        .map(|n| n.id)
        .collect();
    Ok(roots
        .into_iter()
        .map(|r| {
            build(
                r,
                &nodes,
                &children_of,
                &path_of,
                &items_by_kid,
                &subtree_items,
                &disc_of,
            )
        })
        .collect())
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

/// 列出题目（可按学科/知识点过滤；知识点默认含子树——见 `KpFilter.recursive`）。
pub async fn list_items(
    pool: &SqlitePool,
    subject: Option<&str>,
    kp: Option<&KpFilter>,
) -> IbResult<Vec<DbItem>> {
    // 知识点筛选：先取该节点的子树 id 集合
    let kp_ids: Option<Vec<i64>> = match kp {
        None => None,
        Some(f) => {
            let scope = if f.subject.is_empty() {
                subject
            } else {
                Some(f.subject.as_str())
            };
            let tree = knowledge_tree(pool, scope).await?;
            // 找到 path 精确匹配（或叶子名匹配）的节点，取其子树全部 id
            fn collect(node: &KpNode, out: &mut Vec<i64>) {
                out.push(node.id);
                for c in &node.children {
                    collect(c, out);
                }
            }
            fn find<'a>(nodes: &'a [KpNode], path: &str) -> Option<&'a KpNode> {
                for n in nodes {
                    if n.path == path || n.name == path {
                        return Some(n);
                    }
                    if let Some(found) = find(&n.children, path) {
                        return Some(found);
                    }
                }
                None
            }
            let target = find(&tree, &f.path);
            let mut ids = Vec::new();
            if let Some(node) = target {
                if f.recursive {
                    collect(node, &mut ids);
                } else {
                    ids.push(node.id);
                }
            }
            Some(ids)
        }
    };

    let rows = match (subject, kp_ids.as_ref()) {
        (Some(s), Some(ids)) if !ids.is_empty() => {
            let ph: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
            let sql = format!(
                "SELECT * FROM item WHERE subject = ? AND id IN
                 (SELECT item_id FROM item_knowledge WHERE knowledge_id IN ({})) ORDER BY id",
                ph.join(",")
            );
            let mut q = sqlx::query(&sql);
            q = q.bind(s);
            for id in ids {
                q = q.bind(id);
            }
            q.fetch_all(pool).await
        }
        (Some(s), _) => {
            sqlx::query("SELECT * FROM item WHERE subject = ? ORDER BY id")
                .bind(s)
                .fetch_all(pool)
                .await
        }
        (None, Some(ids)) if !ids.is_empty() => {
            let ph: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
            let sql = format!(
                "SELECT * FROM item WHERE id IN
                 (SELECT item_id FROM item_knowledge WHERE knowledge_id IN ({})) ORDER BY id",
                ph.join(",")
            );
            let mut q = sqlx::query(&sql);
            for id in ids {
                q = q.bind(id);
            }
            q.fetch_all(pool).await
        }
        (None, _) => sqlx::query("SELECT * FROM item ORDER BY id").fetch_all(pool).await,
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
    // 挂靠知识点的全路径：从根沿 parent_id 逐级拼（挂靠到每一级，题目自带完整路径链）
    let krows = sqlx::query(
        "SELECT k.id, k.name, k.parent_id FROM item_knowledge ik
         JOIN knowledge k ON k.id = ik.knowledge_id WHERE ik.item_id = ? ORDER BY k.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| crate::IbError::Db(e.to_string()))?;
    let mut knowledge = Vec::new();
    let mut knowledge_paths = Vec::new();
    for k in &krows {
        let kid: i64 = k.get("id");
        let name: String = k.get("name");
        let parent: Option<i64> = k.get("parent_id");
        knowledge.push(name.clone());
        knowledge_paths.push(knowledge_path_of(pool, kid, name, parent).await?);
    }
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
        examgen_item_id: r.try_get("examgen_item_id").unwrap_or(None),
        examgen_commit: r.try_get("examgen_commit").unwrap_or(None),
        knowledge,
        knowledge_paths,
    })
}

/// 单个知识点节点的全路径（沿 parent_id 上溯；kid 仅供调用方对齐语义，不参与计算）。
#[allow(clippy::unused_async)] // 保持与调用点一致的异步签名（未来可能查库）
async fn knowledge_path_of(
    pool: &SqlitePool,
    _kid: i64,
    name: String,
    parent: Option<i64>,
) -> IbResult<String> {
    let mut segs = vec![name];
    let mut cur = parent;
    while let Some(pid) = cur {
        let row = sqlx::query("SELECT name, parent_id FROM knowledge WHERE id = ?")
            .bind(pid)
            .fetch_optional(pool)
            .await
            .map_err(|e| crate::IbError::Db(e.to_string()))?;
        match row {
            Some(r) => {
                segs.push(r.get::<String, _>("name"));
                cur = r.get("parent_id");
            }
            None => break,
        }
    }
    segs.reverse();
    Ok(segs.join("/"))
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
    async fn knowledge_tree_and_kp_filter() {
        let pool = open_db_memory().await.unwrap();
        let mut d = draft("T1", "集合与函数综合测试题甲");
        d.knowledge = vec!["代数/函数/二次函数".into()];
        add_item(&pool, &d).await.unwrap();
        let mut d = draft("T2", "集合与函数综合测试题乙");
        d.knowledge = vec!["代数/函数".into()];
        add_item(&pool, &d).await.unwrap();

        // 树：代数 → 函数 → 二次函数；子树题数
        let tree = knowledge_tree(&pool, Some("数学")).await.unwrap();
        assert_eq!(tree.len(), 1, "只有一个根");
        assert_eq!(tree[0].name, "代数");
        assert_eq!(tree[0].total_count, 2, "代数子树 2 题");
        assert_eq!(tree[0].children.len(), 1);
        let func = &tree[0].children[0];
        assert_eq!(func.name, "函数");
        assert_eq!(func.own_count, 2, "函数本级挂 2 题（挂靠每一级语义）");
        assert_eq!(func.children.len(), 1);
        assert_eq!(func.children[0].path, "代数/函数/二次函数");

        // 递归筛选：代数/函数 → 2 题；仅本级 → 2 题（挂靠每一级：T1/T2 都挂在「函数」上）
        let all = list_items(
            &pool,
            None,
            Some(&KpFilter {
                path: "代数/函数".into(),
                recursive: true,
                subject: "数学".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(all.len(), 2);
        let exact = list_items(
            &pool,
            None,
            Some(&KpFilter {
                path: "代数/函数".into(),
                recursive: false,
                subject: "数学".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(exact.len(), 2, "仅本级 = 挂在该节点上的题（挂靠每一级语义）");
        // 叶子仅本级 → 只有 T1
        let leaf_exact = list_items(
            &pool,
            None,
            Some(&KpFilter {
                path: "代数/函数/二次函数".into(),
                recursive: false,
                subject: "数学".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(leaf_exact.len(), 1);
        // 裸名兼容（旧扁平数据录入的题）
        let by_name = list_items(
            &pool,
            None,
            Some(&KpFilter {
                path: "二次函数".into(),
                recursive: true,
                subject: "数学".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(by_name.len(), 1);
        // 路径也写进 DbItem（组卷权重前缀匹配用；挂靠每一级 → 含每一级路径）
        assert!(all[1]
            .knowledge_paths
            .iter()
            .any(|p| p == "代数/函数"));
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

    #[tokio::test]
    async fn imported_item_is_idempotent_and_preserves_local_stats() {
        let pool = open_db_memory().await.unwrap();
        let mut d = draft("T1", "已知集合 A = {1,2,3}，则 |A| = ？");
        d.answer = "A".into();
        let id = upsert_imported_item(&pool, &d, "item-stable-1", "commit-v1")
            .await
            .unwrap();
        // 模拟本地教学使用：更新 use_count / p_value。
        sqlx::query("UPDATE item SET use_count = 7, p_value = 0.75 WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();

        // 同一引用重导：只更新题目内容，不新增行、不覆盖本地统计。
        d.answer = "B".into();
        let id2 = upsert_imported_item(&pool, &d, "item-stable-1", "commit-v1")
            .await
            .unwrap();
        assert_eq!(id, id2);
        let items = get_items(&pool, &[id]).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].answer, "B");
        assert_eq!(items[0].use_count, 7);
        assert_eq!(items[0].examgen_item_id.as_deref(), Some("item-stable-1"));
        assert_eq!(items[0].examgen_commit.as_deref(), Some("commit-v1"));

        // 不同 commit 视为新版本，可并存（同 stable_id 不同 commit）。
        let id3 = upsert_imported_item(&pool, &d, "item-stable-1", "commit-v2")
            .await
            .unwrap();
        assert_ne!(id, id3);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM item")
                .fetch_one(&pool)
                .await
                .unwrap(),
            2
        );
    }
}
