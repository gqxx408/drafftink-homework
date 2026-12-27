//! # 自动组卷（设计方案 §三 / §四：分层抽样填满硬约束 + 局部搜索优化软约束）
//!
//! 学术论文清一色遗传算法，对几百题规模是过度设计（早熟、要调参）。本实现：
//!
//! 1. **分层抽样**按题型配额把硬约束（总分/题数/必选/近期排除/同知识点上限）填满；
//! 2. **局部搜索**（多次重启 × 爬山换题）优化软约束——难度均值、知识点分值偏离、
//!    总时长、曝光惩罚；
//! 3. **`seed` 可复现**：同 seed 出同卷，换 seed 出平行卷（A/B 卷靠这个）。
//!
//! 代价函数权重照抄方案：`10·d² + 4·k + 1.5·t + 0.8·e`。

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::db::DbItem;
use crate::models::QType;
use crate::IbResult;

/// 题型配额：(题型, 题数, 每题分)。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TypeQuota {
    pub qtype: QType,
    pub count: u32,
    pub score_per: f32,
}

/// 组卷参数（落库为 `paper.spec_json`，三个月后可精确复现）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Spec {
    pub subject: String,
    pub total_score: f32,
    pub type_quota: Vec<TypeQuota>,
    /// 知识点 → 目标分值（软约束，偏差进代价函数）。
    #[serde(default)]
    pub knowledge_weights: Vec<(String, f32)>,
    /// 目标难度（0..1，越大越难）。
    pub target_difficulty: f32,
    /// 目标总作答时长（秒）。
    pub target_time: u32,
    /// 近 N 天考过的题排除（曝光控制的一半）。
    #[serde(default)]
    pub exclude_recent_days: u32,
    /// 必选题 label。
    #[serde(default)]
    pub must_include: Vec<String>,
    /// 同一知识点最多出几题（硬约束）。
    #[serde(default = "default_max_per_k")]
    pub max_per_knowledge: u32,
}

fn default_max_per_k() -> u32 {
    3
}

/// 命中的题。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Pick {
    pub id: i64,
    pub label: String,
    pub qtype: String,
    pub score: f32,
    pub difficulty: f32,
    pub knowledge: Vec<String>,
    pub section: String,
}

/// 组卷结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ComposeOutcome {
    /// 由易到难排序后的选题（卷面顺序）。
    pub picks: Vec<Pick>,
    pub total_score: f32,
    pub total_time: u32,
    pub pred_difficulty: f32,
    pub cost: f64,
}

/// 重启次数与单轮局部搜索迭代数（方案：8~32 次重启；几百题规模毫秒级）。
const RESTART: usize = 8;
const ITER: usize = 300;

/// 题目难度（0..1，越大越难）：实测 P 优先（1−P），冷启动用主观星数/5，都没有取 0.5。
pub fn item_difficulty(it: &DbItem) -> f32 {
    if let Some(p) = it.p_value {
        (1.0 - p).clamp(0.0, 1.0)
    } else if let Some(d) = it.diff_manual {
        (d as f32 / 5.0).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

/// 近期考过判定。
fn recently_used(it: &DbItem, now: i64, exclude_recent_days: u32) -> bool {
    match it.last_used_at {
        Some(t) if exclude_recent_days > 0 => (now - t) < exclude_recent_days as i64 * 86400,
        _ => false,
    }
}

/// 软约束代价，越小越好（方案 §三 的权重）。
pub fn cost(picks: &[&DbItem], spec: &Spec, now: i64) -> f64 {
    if picks.is_empty() {
        return f64::INFINITY;
    }
    // 难度均值偏离
    let mean_d: f32 = picks.iter().map(|i| item_difficulty(i)).sum::<f32>() / picks.len() as f32;
    let d = (mean_d - spec.target_difficulty).powi(2);

    // 知识点分值偏离（归一化到 total_score 量纲；路径前缀匹配——spec 里可写
    // `代数/函数/二次函数` 全路径，也兼容旧扁平裸名）
    let mut k = 0.0f32;
    for (name, target) in &spec.knowledge_weights {
        let got: f32 = picks
            .iter()
            .filter(|it| it.knowledge_paths.iter().any(|p| kp_matches(p, name)))
            .map(|it| it.score)
            .sum();
        k += (got - target).abs();
    }
    if spec.total_score > 0.0 {
        k /= spec.total_score;
    }

    // 时长超出（分钟）
    let total_time: u32 = picks.iter().map(|i| i.time_sec.max(0) as u32).sum();
    let t = total_time.saturating_sub(spec.target_time) as f64 / 60.0;

    // 曝光惩罚（方案 §四）
    let e: f64 = picks
        .iter()
        .map(|i| {
            let recency = i
                .last_used_at
                .map(|t| (now - t).clamp(0, 365 * 86400) as f64 / 86400.0)
                .unwrap_or(999.0);
            0.5 * i.use_count as f64 - 0.02 * recency.min(365.0)
        })
        .sum();

    10.0 * d as f64 + 4.0 * k as f64 + 1.5 * t + 0.8 * e
}

/// 主流程：分层抽样 → 多次重启局部搜索，返回最优卷。
pub fn compose(candidates: &[DbItem], spec: &Spec, seed: u64, now: i64) -> IbResult<ComposeOutcome> {
    // 稳定序：id 升序——同 seed 出同卷的前提
    let mut sorted: Vec<&DbItem> = candidates
        .iter()
        .filter(|it| it.quality != "deprecated")
        .filter(|it| !recently_used(it, now, spec.exclude_recent_days))
        .collect();
    sorted.sort_by_key(|it| it.id);

    // 必选题：强制在卷内（即使近期用过也放行——老师点名必出）
    let mut must: Vec<&DbItem> = Vec::new();
    for label in &spec.must_include {
        match sorted.iter().find(|it| &it.label == label) {
            Some(it) => must.push(it),
            None => {
                return Err(crate::IbError::Data(format!(
                    "必选题 {label} 不在候选池（不存在/已弃用/近期用过）"
                )))
            }
        }
    }

    let mut rng = StdRng::seed_from_u64(seed);
    let mut best: Option<(Vec<&DbItem>, f64)> = None;

    for _ in 0..RESTART {
        let Some(mut paper) = stratified_sample(&sorted, &must, spec, &mut rng) else {
            continue; // 本轮没凑满，重启
        };
        let mut cur = cost(&paper, spec, now);
        for _ in 0..ITER {
            let Some((out_idx, new_item)) = propose_swap(&sorted, &paper, &must, &mut rng) else {
                break;
            };
            let old = paper[out_idx];
            paper[out_idx] = new_item;
            let next = cost(&paper, spec, now);
            if next < cur {
                cur = next;
            } else {
                paper[out_idx] = old; // 爬山：不接受变差
            }
        }
        if best.as_ref().is_none_or(|(_, c)| cur < *c) {
            best = Some((paper, cur));
        }
    }

    let (picks_items, best_cost) = best.ok_or_else(|| {
        crate::IbError::Data("题量不足或约束不可满足（检查题型配额/近期排除/知识点上限）".into())
    })?;

    // 卷面顺序：由易到难；分值来自配额（必选题按其自身 score）
    let mut picks: Vec<Pick> = picks_items
        .iter()
        .map(|it| {
            let qtype = it.qtype.clone();
            let quota = spec
                .type_quota
                .iter()
                .find(|q| q.qtype.as_str() == qtype);
            let score = if must.iter().any(|m| m.id == it.id) {
                it.score
            } else {
                quota.map(|q| q.score_per).unwrap_or(it.score)
            };
            Pick {
                id: it.id,
                label: it.label.clone(),
                qtype,
                score,
                difficulty: item_difficulty(it),
                knowledge: it.knowledge.clone(),
                section: it.qtype.clone(),
            }
        })
        .collect();
    picks.sort_by(|a, b| a.difficulty.total_cmp(&b.difficulty).then(a.id.cmp(&b.id)));

    Ok(ComposeOutcome {
        total_score: picks.iter().map(|p| p.score).sum(),
        total_time: picks_items.iter().map(|i| i.time_sec.max(0) as u32).sum(),
        pred_difficulty: picks.iter().map(|p| p.difficulty).sum::<f32>() / picks.len() as f32,
        cost: best_cost,
        picks,
    })
}

/// 分层抽样：按题型配额随机取题，必选题先占坑；同知识点上限硬约束。
fn stratified_sample<'a>(
    pool: &[&'a DbItem],
    must: &[&'a DbItem],
    spec: &Spec,
    rng: &mut StdRng,
) -> Option<Vec<&'a DbItem>> {
    let mut paper: Vec<&DbItem> = must.to_vec();
    for quota in &spec.type_quota {
        let already = paper
            .iter()
            .filter(|it| it.qtype == quota.qtype.as_str())
            .count();
        let need = quota.count as usize - already;
        if need == 0 {
            continue;
        }
        let mut cands: Vec<&DbItem> = pool
            .iter()
            .copied()
            .filter(|it| it.qtype == quota.qtype.as_str())
            .filter(|it| !paper.iter().any(|p| p.id == it.id))
            .filter(|it| knowledge_ok(&paper, it, spec.max_per_knowledge))
            .collect();
        if cands.len() < need {
            return None;
        }
        for _ in 0..need {
            let idx = rng.gen_range(0..cands.len());
            let it = cands.remove(idx);
            paper.push(it);
        }
    }
    Some(paper)
}

/// 同知识点不重复超 K 题（硬约束；无知识点标注的题不受限）。
fn knowledge_ok(paper: &[&DbItem], it: &DbItem, max_k: u32) -> bool {
    if it.knowledge.is_empty() {
        return true;
    }
    it.knowledge.iter().all(|k| {
        let n = paper
            .iter()
            .filter(|p| p.knowledge_paths.iter().any(|pk| kp_matches(pk, k)))
            .count() as u32;
        n < max_k
    })
}

/// 知识点匹配：全路径相等/前缀命中（祖先筛选含子树），或叶子裸名相等（兼容旧数据）。
pub fn kp_matches(path: &str, target: &str) -> bool {
    path == target
        || path.starts_with(&format!("{target}/"))
        || path.rsplit('/').next() == Some(target)
}

/// 提议一次换题：卷内非必选的随机一格 ↔ 池内同题型随机一题。
fn propose_swap<'a>(
    pool: &[&'a DbItem],
    paper: &[&'a DbItem],
    must: &[&DbItem],
    rng: &mut StdRng,
) -> Option<(usize, &'a DbItem)> {
    let swappable: Vec<usize> = (0..paper.len())
        .filter(|i| !must.iter().any(|m| m.id == paper[*i].id))
        .collect();
    if swappable.is_empty() {
        return None;
    }
    let out_idx = swappable[rng.gen_range(0..swappable.len())];
    let out = paper[out_idx];
    let cands: Vec<&DbItem> = pool
        .iter()
        .copied()
        .filter(|it| it.qtype == out.qtype)
        .filter(|it| !paper.iter().any(|p| p.id == it.id))
        .filter(|it| knowledge_ok(
            &paper.iter().enumerate().filter(|(i, _)| *i != out_idx).map(|(_, p)| *p).collect::<Vec<_>>(),
            it,
            3,
        ))
        .collect();
    if cands.is_empty() {
        return None;
    }
    Some((out_idx, cands[rng.gen_range(0..cands.len())]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, label: &str, qtype: &str, diff: Option<i32>, p: Option<f32>, k: &[&str], use_count: i32) -> DbItem {
        DbItem {
            id,
            label: label.into(),
            subject: "数学".into(),
            qtype: qtype.into(),
            stem: format!("题干{id}"),
            options: vec![],
            answer: "A".into(),
            solution: String::new(),
            diff_manual: diff,
            p_value: p,
            disc_ctt: None,
            point_biserial: None,
            time_sec: 60,
            score: 2.0,
            use_count,
            last_used_at: None,
            quality: "ok".into(),
            simhash: id,
            examgen_item_id: None,
            examgen_commit: None,
            knowledge: k.iter().map(|s| s.to_string()).collect(),
            knowledge_paths: vec![],
        }
    }

    fn spec() -> Spec {
        Spec {
            subject: "数学".into(),
            total_score: 12.0,
            type_quota: vec![
                TypeQuota { qtype: QType::Single, count: 4, score_per: 2.0 },
                TypeQuota { qtype: QType::Calc, count: 2, score_per: 2.0 },
            ],
            knowledge_weights: vec![("集合".into(), 4.0)],
            target_difficulty: 0.5,
            target_time: 240,
            exclude_recent_days: 30,
            must_include: vec![],
            max_per_knowledge: 3,
        }
    }

    fn pool() -> Vec<DbItem> {
        let mut v = Vec::new();
        for i in 1..=12 {
            let diff = Some((i % 5 + 1) as i32);
            let k = if i % 2 == 0 { ["集合"] } else { ["函数"] };
            v.push(item(i, &format!("S{i}"), "single", diff, None, &k, 0));
        }
        for i in 13..=16 {
            v.push(item(i, &format!("C{}", i - 12), "calc", Some(3), None, &["综合"], 0));
        }
        v
    }

    #[test]
    fn same_seed_same_paper() {
        let p = pool();
        let s = spec();
        let a = compose(&p, &s, 42, 0).unwrap();
        let b = compose(&p, &s, 42, 0).unwrap();
        let ids_a: Vec<i64> = a.picks.iter().map(|x| x.id).collect();
        let ids_b: Vec<i64> = b.picks.iter().map(|x| x.id).collect();
        assert_eq!(ids_a, ids_b, "同 seed 必须出同卷");
        assert_eq!(a.picks.len(), 6, "4 单选 + 2 解答");
        assert!((a.total_score - 12.0).abs() < 1e-6, "总分 12");
    }

    #[test]
    fn different_seed_differs_and_order_easy_to_hard() {
        let p = pool();
        let s = spec();
        let a = compose(&p, &s, 1, 0).unwrap();
        let b = compose(&p, &s, 2, 0).unwrap();
        let ids_a: Vec<i64> = a.picks.iter().map(|x| x.id).collect();
        let ids_b: Vec<i64> = b.picks.iter().map(|x| x.id).collect();
        assert_ne!(ids_a, ids_b, "不同 seed 应给出不同卷");
        // 由易到难
        let diffs: Vec<f32> = a.picks.iter().map(|x| x.difficulty).collect();
        let mut sorted = diffs.clone();
        sorted.sort_by(|x, y| x.total_cmp(y));
        assert_eq!(diffs, sorted, "卷面应由易到难");
    }

    #[test]
    fn must_include_and_quota_respected() {
        let p = pool();
        let mut s = spec();
        s.must_include = vec!["S7".into()];
        let out = compose(&p, &s, 7, 0).unwrap();
        assert!(out.picks.iter().any(|x| x.label == "S7"), "必选题必须在卷内");
        let singles = out.picks.iter().filter(|x| x.qtype == "single").count();
        let calcs = out.picks.iter().filter(|x| x.qtype == "calc").count();
        assert_eq!((singles, calcs), (4, 2), "题型配额：4 单选 + 2 解答");
    }

    #[test]
    fn exposure_penalty_avoids_heavily_used_items() {
        let mut p = pool();
        // S1 用得极烂（use_count 高）→ 曝光惩罚应把它挤出
        p.iter_mut().find(|x| x.label == "S1").unwrap().use_count = 50;
        let s = spec();
        let mut avoided = 0;
        for seed in 0..20u64 {
            let out = compose(&p, &s, seed, 0).unwrap();
            if !out.picks.iter().any(|x| x.label == "S1") {
                avoided += 1;
            }
        }
        assert!(avoided >= 15, "20 个 seed 里至少 15 次应避开高曝光题，实际 {avoided}");
    }

    #[test]
    fn recently_used_excluded() {
        let mut p = pool();
        let now = 1_000_000_000i64;
        // S1 在 5 天前用过 → exclude_recent_days=30 应排除
        p.iter_mut().find(|x| x.label == "S1").unwrap().last_used_at = Some(now - 5 * 86400);
        let s = spec();
        let out = compose(&p, &s, 3, now).unwrap();
        assert!(!out.picks.iter().any(|x| x.label == "S1"));
    }

    #[test]
    fn impossible_quota_is_error() {
        let p = pool();
        let mut s = spec();
        s.type_quota[0].count = 999;
        assert!(compose(&p, &s, 1, 0).is_err());
    }
}
