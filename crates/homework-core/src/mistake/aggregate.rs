//! 掌握度聚合与班级热力图的**纯组装逻辑**（零 SQL）。
//!
//! 从 `db::worker` 提取到这里的动机（C2 服务端化）：SQLite 与 PG 两个仓储
//! 都要产出同一份「学生掌握度视图 / 班级热力图」，算法复制两份必然漂移。
//! 现在两端各自只做查询（方言各异），组装一律调用本模块——单一判定源，
//! 与 `decide_class`（预警）同一条纪律。
//!
//! 输入全是基本类型的行切片（查询结果拍平），输出是 mistake 的视图结构。

use super::{is_systemic, level_of, CauseCounts, ClassHeatmap, HeatmapCell, HeatmapRow, KpMasteryView};
use std::collections::HashMap;

/// 一个知识点的最小标识（查询行的拍平形式）。
#[derive(Debug, Clone)]
pub struct KpNode {
    pub id: i32,
    pub name: String,
    pub parent_id: Option<i32>,
}

/// 一行 (学生, 知识点) 的掌握度记录。
#[derive(Debug, Clone, Copy)]
pub struct MasteryRow {
    pub student_id: i32,
    pub kp_id: i32,
    pub p_mastery: f64,
    pub attempts: i32,
}

/// 一名学生（热力图行）。
#[derive(Debug, Clone)]
pub struct StudentRow {
    pub id: i32,
    pub name: String,
    pub student_number: String,
}

/// 一行错因分布计数：`(student_id, kp_id, error_cause, count)`。
pub type CauseRow = (i32, i32, String, i64);

/// 某生某科目的知识点掌握度（含沿知识点树**自底向上**加权聚合后的各级父级）。
///
/// 聚合规则（设计文档 3.1，多级树推广）：每个节点的值 = 直接子节点按「子树出题次数」
/// 的加权平均；按树深**从深到浅**处理，中间节点先聚好自己的值，祖父级再拿它当输入。
/// 返回顺序：DFS（父在前、子紧随），前端照 `depth` 缩进即可渲染任意层级。
pub fn aggregate_student_mastery(
    kps: &[KpNode],
    mastery_rows: &[MasteryRow],
    concept_counts: &HashMap<i32, usize>,
) -> Vec<KpMasteryView> {
    let mut by_kp: HashMap<i32, (f64, i32)> = HashMap::new();
    for r in mastery_rows {
        by_kp.insert(r.kp_id, (r.p_mastery.clamp(0.0, 1.0), r.attempts.max(0)));
    }

    // children[kp_id] -> 直接子节点（按 id 稳定排序）
    let mut children: HashMap<i32, Vec<&KpNode>> = HashMap::new();
    let mut roots: Vec<&KpNode> = Vec::new();
    for k in kps {
        match k.parent_id {
            Some(pid) => children.entry(pid).or_default().push(k),
            None => roots.push(k),
        }
    }
    for kids in children.values_mut() {
        kids.sort_by_key(|k| k.id);
    }
    roots.sort_by_key(|k| k.id);

    /// 一个节点聚合后的最终值：p = 掌握度，attempts = 子树出题次数，
    /// concept = 子树 concept 类错题数（系统性薄弱沿树向上看总数）。
    #[derive(Debug, Clone, Copy)]
    struct FinalAgg {
        p: f64,
        attempts: i32,
        concept: usize,
    }
    // final[kp_id]：Some = 该节点有值（自身记录或子树聚合），None = 整棵子树都没练过
    let mut final_map: HashMap<i32, FinalAgg> = HashMap::new();

    // 自底向上：后序遍历（子先于父），父级拿「直接子节点的 final 值」做加权。
    // 权重 = 子节点的子树 attempts（至少 1，避免 0 次练习的子节点被完全忽略）。
    fn post_order(
        node: &KpNode,
        children: &HashMap<i32, Vec<&KpNode>>,
        by_kp: &HashMap<i32, (f64, i32)>,
        concept_counts: &HashMap<i32, usize>,
        final_map: &mut HashMap<i32, FinalAgg>,
    ) {
        for kid in children.get(&node.id).into_iter().flatten() {
            post_order(kid, children, by_kp, concept_counts, final_map);
        }
        // 先放自身记录（若有）
        if let Some(&(p, attempts)) = by_kp.get(&node.id) {
            final_map.insert(
                node.id,
                FinalAgg {
                    p,
                    attempts,
                    concept: concept_counts.get(&node.id).copied().unwrap_or(0),
                },
            );
        }
        // 再用直接子节点的 final 值覆盖聚合（文档 3.1：父 = 子加权；聚合优先于自身记录，
        // 因为父节点通常不单独出题，它的水位就该反映整棵子树）
        let mut sum = 0.0_f64;
        let mut wsum = 0.0_f64;
        let mut att_sum = 0_i32;
        let mut concept_sum = 0_usize;
        let mut has_child_data = false;
        if let Some(kids) = children.get(&node.id) {
            for kid in kids {
                if let Some(f) = final_map.get(&kid.id) {
                    has_child_data = true;
                    let w = f.attempts.max(1) as f64;
                    sum += f.p * w;
                    wsum += w;
                    att_sum += f.attempts;
                    concept_sum += f.concept;
                }
            }
        }
        if has_child_data {
            let agg = if wsum <= 0.0 { 0.0 } else { sum / wsum };
            final_map.insert(
                node.id,
                FinalAgg { p: agg.clamp(0.0, 1.0), attempts: att_sum, concept: concept_sum },
            );
        }
    }
    for root in &roots {
        post_order(root, &children, &by_kp, concept_counts, &mut final_map);
    }

    // DFS 输出（父在前、子紧随），带树深；无数据的叶节点不占行，避免空行刷屏
    fn emit(
        node: &KpNode,
        depth: i32,
        children: &HashMap<i32, Vec<&KpNode>>,
        final_map: &HashMap<i32, FinalAgg>,
        out: &mut Vec<KpMasteryView>,
    ) {
        if let Some(f) = final_map.get(&node.id) {
            out.push(KpMasteryView {
                kp_id: node.id,
                kp_name: node.name.clone(),
                parent_id: node.parent_id,
                p_mastery: f.p,
                attempts: f.attempts,
                level: level_of(f.p).label(),
                is_systemic: is_systemic(f.concept, f.p),
                depth,
            });
        }
        if let Some(kids) = children.get(&node.id) {
            for kid in kids {
                emit(kid, depth + 1, children, final_map, out);
            }
        }
    }
    let mut views: Vec<KpMasteryView> = Vec::new();
    for root in &roots {
        emit(root, 0, &children, &final_map, &mut views);
    }
    views
}

/// 班级热力图：行=学生、列=知识点，格子=掌握度 + 错因分布 + 系统性薄弱标记。
///
/// 列只取「本班有掌握度记录的该科目知识点」——没练过的知识点不占列，
/// 与 SQLite 版语义一致（父子都可能，但父通常不写行）。
pub fn build_class_heatmap(
    subject: &str,
    kps: &[(i32, String)],
    stus: &[StudentRow],
    masteries: &[MasteryRow],
    cause_rows: &[CauseRow],
) -> ClassHeatmap {
    let kp_index: HashMap<i32, usize> = kps.iter().enumerate().map(|(i, (id, _))| (*id, i)).collect();
    let row_index: HashMap<i32, usize> = stus.iter().enumerate().map(|(i, s)| (s.id, i)).collect();

    let mut rows: Vec<HeatmapRow> = stus
        .iter()
        .map(|s| HeatmapRow {
            student_id: s.id,
            name: s.name.clone(),
            student_number: s.student_number.clone(),
            cells: vec![HeatmapCell::default(); kps.len()],
        })
        .collect();

    for m in masteries {
        let (Some(&ci), Some(&ri)) = (kp_index.get(&m.kp_id), row_index.get(&m.student_id)) else {
            continue;
        };
        rows[ri].cells[ci] = HeatmapCell {
            p_mastery: Some(m.p_mastery.clamp(0.0, 1.0)),
            attempts: m.attempts.max(0),
            causes: None,
            is_systemic: false,
        };
    }

    let mut cause_map: HashMap<(i32, i32), CauseCounts> = HashMap::new();
    for (sid, kid, cause, cnt) in cause_rows {
        let entry = cause_map.entry((*sid, *kid)).or_default();
        match cause.as_str() {
            "concept" => entry.concept += *cnt,
            "compute" => entry.compute += *cnt,
            "read" => entry.read += *cnt,
            "careless" => entry.careless += *cnt,
            _ => {}
        }
    }
    for ((sid, kid), counts) in cause_map {
        let (Some(&ri), Some(&ci)) = (row_index.get(&sid), kp_index.get(&kid)) else {
            continue;
        };
        let cell = &mut rows[ri].cells[ci];
        let p = cell.p_mastery.unwrap_or(0.0);
        cell.causes = Some(counts.clone());
        cell.is_systemic = is_systemic(counts.concept.max(0) as usize, p);
    }

    ClassHeatmap {
        subject: subject.to_string(),
        kp_ids: kps.iter().map(|(id, _)| *id).collect(),
        kp_names: kps.iter().map(|(_, n)| n.clone()).collect(),
        rows,
    }
}
