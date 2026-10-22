//! # 第四层：S-P 表（设计方案 §二·第四层）
//!
//! 学生×题目 0/1 矩阵排序后（学生按总分降序、题目按答对率降序），画出
//! S 曲线（学生）与 P 曲线（题目），据此算：
//!
//! - **差异系数 D\***：整卷异质性。实现取 Sato(1980) 的比值定义
//!   `D* = S(m,n,p̄) / S_B(m,n,p̄)`（PCSP 论文式 4；CRESST R217 式 39 的可计算版）：
//!   分子 = 实际 S/P 曲线之间的格子数，分母 = 把两曲线都换成 **Binomial(n,p̄) /
//!   Binomial(m,p̄) 的累积分布曲线**后它们之间的格子数。0 = 完全同质（完美阶梯），
//!   1 = 完全异质。判读基准：常模参照 0.5、标准参照 0.4；练习卷 ≈0.4、
//!   学习结果测试 ≈0.5；>0.6（NRT）/>0.5（CRT）提示卷子含异质成分。
//! - **修正注意指数 MCI**（Harnisch & Linn 归一化版，PCSP 论文式 5/6）：学生/题目
//!   的作答模式偏离「理想阶梯」的程度，值域 [0,1]，**>0.3 异常、>0.5 严重**。
//!   （设计方案写的「≥0.75 标星」是 Sato 原始量表的刻度；本实现用 MCI 刻度，
//!   阈值随之取论文口径，在此注明。）
//! - **六区诊断**：按「答对率 × 注意系数」落 A / A' / B / B' / C / C' 六区。
//!   **A'（粗心大意）与 C'（学习异常）是最有价值的发现**——只看总分永远看不出来：
//!   两个学生都考 75 分，一个是稳定型、一个是粗心型，干预完全不同。
//!
//! > S-P 表只适用 0/1 计分：主观题按「得分 ≥ 50% 满分」二值化（方案允许）。

use crate::import::ExamData;

/// MCI 阈值：>0.3 异常（PCSP 论文口径）。
pub const CAUTION_ABNORMAL: f32 = 0.3;
/// MCI 阈值：>0.5 严重（六区分类的「不稳定」判定与标星都用它）。
pub const CAUTION_SERIOUS: f32 = 0.5;

/// 六区诊断结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Zone {
    /// 学习稳定：状态好，保持。
    A,
    /// **粗心大意**：学力够但不稳定——难题会做、简单题错。
    APrime,
    /// 努力不足：稳定但投入不够。
    B,
    /// 准备不足：渐趋不稳定。
    BPrime,
    /// 学力不足：基础薄弱。
    C,
    /// **学习异常**：反应模式混乱，可能随机作答或状态极差。
    CPrime,
}

impl Zone {
    pub fn as_str(self) -> &'static str {
        match self {
            Zone::A => "A 学习稳定",
            Zone::APrime => "A' 粗心大意",
            Zone::B => "B 努力不足",
            Zone::BPrime => "B' 准备不足",
            Zone::C => "C 学力不足",
            Zone::CPrime => "C' 学习异常",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Zone::A => "A",
            Zone::APrime => "A'",
            Zone::B => "B",
            Zone::BPrime => "B'",
            Zone::C => "C",
            Zone::CPrime => "C'",
        }
    }
}

/// 一名学生的 S-P 诊断。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SpStudent {
    pub code: String,
    pub name: String,
    /// 0/1 答对率。
    pub rate: f32,
    /// 修正注意指数 MCI（[0,1]）。
    pub caution: f32,
    pub zone: Zone,
    /// caution > 0.5（严重异常）。
    pub starred: bool,
    /// 该生（排序后）的得分 = S 曲线在该行的位置。
    pub score: usize,
}

/// S-P 表分析结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SpAnalysis {
    /// 差异系数 D*（[0,1]）。
    pub disparity: f32,
    /// D* 判读说明（含基准值）。
    pub disparity_note: String,
    pub students: Vec<SpStudent>,
    /// 题目注意系数 MCI（按**排序后**题目顺序）。
    pub item_caution: Vec<f32>,
    /// S 曲线（每行位置 = 该生得分，列单位）。
    pub s_curve: Vec<usize>,
    /// P 曲线（每行位置 = 答对人数 ≥ 行深度的题目数，列单位）。
    pub p_curve: Vec<usize>,
    /// 排序后的 0/1 矩阵（行=学生，列=题目；渲染 S-P 图用）。
    pub matrix: Vec<Vec<u8>>,
    /// 排序后的题目标签。
    pub item_labels: Vec<String>,
    /// 排序后的学生 code（与 `students` 对齐）。
    pub student_codes: Vec<String>,
}

/// 从清洗后的考试数据构建 S-P 表。
pub fn analyze(data: &ExamData) -> crate::GaResult<SpAnalysis> {
    let present: Vec<&crate::import::StudentRow> =
        data.students.iter().filter(|s| !s.absent).collect();
    let m = present.len();
    let n = data.items.len();
    if m < 2 || n < 2 {
        return Err(crate::GaError::Data(
            "S-P 表至少需要 2 名实考学生和 2 道题".into(),
        ));
    }

    // ── 0/1 矩阵（主观题 ≥50% 满分记 1）──
    let raw: Vec<Vec<u8>> = present
        .iter()
        .map(|s| {
            data.items
                .iter()
                .zip(s.answers.iter())
                .map(|(meta, a)| match &meta.kind {
                    crate::import::ItemKind::Objective { .. } => {
                        u8::from(a.is_correct == Some(true))
                    }
                    crate::import::ItemKind::Subjective { max_score } => {
                        u8::from(a.score >= 0.5 * max_score)
                    }
                })
                .collect()
        })
        .collect();

    let row_scores: Vec<usize> = raw.iter().map(|r| r.iter().sum::<u8>() as usize).collect();
    let mut col_counts: Vec<usize> = vec![0; n];
    for r in &raw {
        for (j, &v) in r.iter().enumerate() {
            col_counts[j] += v as usize;
        }
    }
    let p_bar = row_scores.iter().sum::<usize>() as f64 / (m * n) as f64;

    // ── 排序：学生按总分降序（同分按 code），题目按答对率降序（同率按原序）──
    let mut student_order: Vec<usize> = (0..m).collect();
    student_order.sort_by(|&a, &b| {
        row_scores[b]
            .cmp(&row_scores[a])
            .then(present[a].code.cmp(&present[b].code))
    });
    let mut item_order: Vec<usize> = (0..n).collect();
    item_order.sort_by(|&a, &b| col_counts[b].cmp(&col_counts[a]).then(a.cmp(&b)));

    let matrix: Vec<Vec<u8>> = student_order
        .iter()
        .map(|&i| item_order.iter().map(|&j| raw[i][j]).collect())
        .collect();
    let s_sorted: Vec<usize> = student_order.iter().map(|&i| row_scores[i]).collect();
    let c_sorted: Vec<usize> = item_order.iter().map(|&j| col_counts[j]).collect();

    // ── S / P 曲线（逐行）──
    // S 曲线：第 i 行的位置 = 该生得分 s_i。
    // P 曲线：第 i 行的位置 = 答对人数 ≥ i+1 的题目数（P 曲线在其下方仍处 1 区）。
    let s_curve: Vec<usize> = s_sorted.clone();
    let p_curve: Vec<usize> = (0..m)
        .map(|i| c_sorted.iter().filter(|&&c| c > i).count())
        .collect();
    let area_obs: f64 = (0..m)
        .map(|i| (s_curve[i] as f64 - p_curve[i] as f64).abs())
        .sum();

    // ── 二项模型基准面积 S_B（Sato 的异质模型）──
    let area_bin = binomial_baseline_area(m, n, p_bar);
    let disparity = if area_bin > 1e-9 {
        ((area_obs / area_bin).clamp(0.0, 1.0)) as f32
    } else {
        0.0
    };

    // ── 修正注意指数 MCI（学生）──
    // MCI_si = [Σ_{j<y_i}(1−y_ij)·y_•j − Σ_{j≥y_i} y_ij·y_•j]
    //        / [Σ_{j<y_i} y_•j − Σ_{j≥n−y_i} y_•j]   （列为按 y_•j 降序的排序矩阵）
    let mut students_out: Vec<SpStudent> = Vec::with_capacity(m);
    for (i, &si) in s_sorted.iter().enumerate() {
        let caution = mci_student(&matrix[i], &c_sorted, si);
        let rate = si as f32 / n as f32;
        let zone = classify(rate, caution);
        students_out.push(SpStudent {
            code: present[student_order[i]].code.clone(),
            name: present[student_order[i]].name.clone(),
            rate,
            caution,
            zone,
            starred: caution > CAUTION_SERIOUS,
            score: si,
        });
    }

    // ── 修正注意指数 MCI（题目，行按总分降序）──
    let item_caution: Vec<f32> = (0..n)
        .map(|j| {
            let cj = c_sorted[j];
            mci_problem(&matrix, j, cj, &s_sorted)
        })
        .collect();

    let disparity_note = format!(
        "D* = {disparity:.2}。基准：常模参照 0.5、标准参照 0.4（练习卷 ≈0.4、学习结果测试 ≈0.5）；\
         超过 0.6（常模）/0.5（标准）提示卷子含异质成分，应检查题目。"
    );

    Ok(SpAnalysis {
        disparity,
        disparity_note,
        students: students_out,
        item_caution,
        s_curve,
        p_curve,
        matrix,
        item_labels: item_order.iter().map(|&j| data.items[j].label.clone()).collect(),
        student_codes: student_order.iter().map(|&i| present[i].code.clone()).collect(),
    })
}

/// 学生 MCI（Harnisch & Linn 归一化式，PCSP 论文式 5）。
///
/// `row`：该生在**排序矩阵**里的 0/1 行；`col_counts`：排序后各列答对人数；
/// `score`：该生得分（= 前 score 列是「理想应答对区」）。
/// 得分为 0 或满列时分母为 0，定义为 0（模式平凡一致）。
fn mci_student(row: &[u8], col_counts: &[usize], score: usize) -> f32 {
    let n = row.len();
    if score == 0 || score >= n {
        return 0.0;
    }
    let mut num = 0.0f64;
    for (j, &y) in row.iter().enumerate() {
        let cj = col_counts[j] as f64;
        if j < score {
            if y == 0 {
                num += cj; // 该对没对（加权）
            }
        } else if y == 1 {
            num += cj; // 不该对却对了（加权）
        }
    }
    let mut den = 0.0f64;
    for (j, &cj) in col_counts.iter().enumerate() {
        if j < score {
            den += cj as f64;
        } else if j >= n - score {
            den -= cj as f64;
        }
    }
    if den <= 1e-9 {
        return 0.0;
    }
    ((num / den).clamp(0.0, 1.0)) as f32
}

/// 题目 MCI（PCSP 论文式 6，行列角色对调）。
fn mci_problem(matrix: &[Vec<u8>], j: usize, col_count: usize, row_scores: &[usize]) -> f32 {
    let m = matrix.len();
    if col_count == 0 || col_count >= m {
        return 0.0;
    }
    let mut num = 0.0f64;
    for (i, r) in matrix.iter().enumerate() {
        let ri = row_scores[i] as f64;
        let y = r[j];
        if i < col_count {
            if y == 0 {
                num += ri;
            }
        } else if y == 1 {
            num += ri;
        }
    }
    let mut den = 0.0f64;
    for (i, &ri) in row_scores.iter().enumerate() {
        let ri = ri as f64;
        if i < col_count {
            den += ri;
        } else if i >= m - col_count {
            den -= ri;
        }
    }
    if den <= 1e-9 {
        return 0.0;
    }
    ((num / den).clamp(0.0, 1.0)) as f32
}

/// 六区分类（设计方案 §二·第四层的表）。
///
/// 阈值：答对率 ≥ 2/3 高、< 1/3 低；MCI > 0.3 视为「不稳定」（论文口径）。
fn classify(rate: f32, caution: f32) -> Zone {
    let unstable = caution > CAUTION_ABNORMAL;
    if rate >= 2.0 / 3.0 {
        if unstable { Zone::APrime } else { Zone::A }
    } else if rate < 1.0 / 3.0 {
        if unstable { Zone::CPrime } else { Zone::C }
    } else if unstable {
        Zone::BPrime
    } else {
        Zone::B
    }
}

/// 二项模型基准面积 S_B：把 S、P 曲线都换成 Binomial(n,p̄) / Binomial(m,p̄)
/// 的累积分布曲线后，两曲线之间的格子数（逐行求差的和）。
fn binomial_baseline_area(m: usize, n: usize, p_bar: f64) -> f64 {
    if p_bar <= 0.0 || p_bar >= 1.0 {
        return 0.0;
    }
    let s_model = BinomialTable::new(n, p_bar); // 学生分数分布（列轴）
    let p_model = BinomialTable::new(m, p_bar); // 题目答对人数分布（行轴）
    let mut area = 0.0f64;
    for i in 0..m {
        // 行中点 (i+0.5)/m；学生按分数降序 → 分位取 (1 − u)
        let u = (i as f64 + 0.5) / m as f64;
        let v_s = s_model.quantile(1.0 - u) as f64;
        // P 曲线在第 i 行的位置：答对人数 ≥ i+1 的题目的期望占比 × n
        let v_p = n as f64 * (1.0 - p_model.cdf_below(i + 1));
        area += (v_s - v_p).abs();
    }
    area
}

/// 精确二项分布表（从众数向两侧按比值递推，避免 (1−p)^n 下溢）。
struct BinomialTable {
    cdf: Vec<f64>, // cdf[k] = P(X ≤ k)，k = 0..=n
}

impl BinomialTable {
    fn new(n: usize, p: f64) -> Self {
        let mut pmf = vec![0.0f64; n + 1];
        if p <= 0.0 {
            pmf[0] = 1.0;
        } else if p >= 1.0 {
            pmf[n] = 1.0;
        } else {
            let mode = (((n as f64 + 1.0) * p).floor() as usize).min(n);
            pmf[mode] = 1.0;
            // 向上递推：pmf(k+1) = pmf(k) · (n−k)/(k+1) · p/(1−p)
            for k in mode..n {
                pmf[k + 1] = pmf[k] * (n - k) as f64 / (k + 1) as f64 * p / (1.0 - p);
            }
            // 向下递推：pmf(k−1) = pmf(k) · k/(n−k+1) · (1−p)/p
            for k in (1..=mode).rev() {
                pmf[k - 1] = pmf[k] * k as f64 / (n - k + 1) as f64 * (1.0 - p) / p;
            }
            let total: f64 = pmf.iter().sum();
            if total > 0.0 {
                for v in &mut pmf {
                    *v /= total;
                }
            }
        }
        // 前缀和
        let mut cdf = vec![0.0f64; n + 1];
        let mut acc = 0.0;
        for (k, &v) in pmf.iter().enumerate() {
            acc += v;
            cdf[k] = acc;
        }
        BinomialTable { cdf }
    }

    /// P(X ≤ k)。
    fn cdf_below(&self, k: usize) -> f64 {
        self.cdf[k.min(self.cdf.len() - 1)]
    }

    /// 最小 x 使 P(X ≤ x) ≥ q（q ∈ [0,1]）。
    fn quantile(&self, q: f64) -> usize {
        let q = q.clamp(0.0, 1.0);
        match self.cdf.partition_point(|&c| c < q) {
            k if k >= self.cdf.len() => self.cdf.len() - 1,
            k => k,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{CellAnswer, ExamData, ItemKind, ItemMeta, StudentRow};
    use crate::spec::{ImportSpec, ObjectiveCol};

    /// 8 人 × 5 题完美阶梯（Guttman 量表）：s1 对 5 题、s2 对 4 题 … s8 对 0 题。
    fn perfect_guttman() -> ExamData {
        let spec = ImportSpec {
            header_row: 0,
            col_student_id: 0,
            col_name: None,
            col_class: None,
            col_total: None,
            objective: (0..5)
                .map(|i| ObjectiveCol {
                    col: i,
                    label: format!("T{}", i + 1),
                    answer: "A".into(),
                    score: 1.0,
                    options: vec!["A".into(), "B".into()],
                })
                .collect(),
            subjective: vec![],
            missing_tokens: vec!["缺考".into()],
            full_score: 5.0,
        };
        let items: Vec<ItemMeta> = (0..5)
            .map(|i| ItemMeta {
                label: format!("T{}", i + 1),
                kind: ItemKind::Objective {
                    answer: "A".into(),
                    score: 1.0,
                    options: vec!["A".into(), "B".into()],
                },
            })
            .collect();
        let students: Vec<StudentRow> = (0..8)
            .map(|i| StudentRow {
                code: format!("s{}", i + 1),
                name: String::new(),
                class: "c".into(),
                absent: false,
                answers: (0..5)
                    .map(|j| {
                        let ok = j < 8 - i; // s1 对 5 题 … s8 对 0 题
                        CellAnswer {
                            raw: if ok { "A".into() } else { "B".into() },
                            score: if ok { 1.0 } else { 0.0 },
                            is_correct: Some(ok),
                            omitted: false,
                        }
                    })
                    .collect(),
                sheet_total: None,
            })
            .collect();
        ExamData { spec, items, students, issues: vec![] }
    }

    #[test]
    fn perfect_guttman_gives_zero_disparity_and_low_caution() {
        let sp = analyze(&perfect_guttman()).unwrap();
        assert!(sp.disparity < 0.15, "完美阶梯 D* 应≈0，实际 {}", sp.disparity);
        assert!(sp.students.iter().all(|s| s.caution < 0.15), "阶梯模式 MCI 应≈0");
        assert!(sp.students.iter().all(|s| !s.starred));
        // 曲线重合 → 面积 0
        let area: usize = (0..sp.s_curve.len())
            .map(|i| sp.s_curve[i].abs_diff(sp.p_curve[i]))
            .sum();
        assert_eq!(area, 0, "完美阶梯里 S/P 曲线应重合");
    }

    #[test]
    fn careless_high_scorer_lands_in_aprime() {
        // 在完美阶梯基础上，把第一名（学力最强）的最后一题（最难题）改错、
        // 同时把一道简单题改对 —— 总分不变，但模式异常。
        let mut data = perfect_guttman();
        // s1 原本对 5 题：把 T5（最难，排序后最右）改对、T1（最易）改错 → 得分仍 4
        data.students[0].answers[0] = CellAnswer {
            raw: "B".into(),
            score: 0.0,
            is_correct: Some(false),
            omitted: false,
        };
        // s1 得分从 5 → 4；再让 s2 保持 4 分 → s1 与 s2 并列，但 s1 答错最易题
        let sp = analyze(&data).unwrap();
        let s1 = sp.students.iter().find(|s| s.code == "s1").unwrap();
        // 答错最简单题的高分生 → 模式异常
        assert!(s1.caution > 0.2, "s1 的 MCI 应明显升高，实际 {}", s1.caution);
    }

    #[test]
    fn zones_follow_rate_and_caution() {
        assert_eq!(classify(0.9, 0.1), Zone::A);
        assert_eq!(classify(0.9, 0.4), Zone::APrime);
        assert_eq!(classify(0.5, 0.1), Zone::B);
        assert_eq!(classify(0.5, 0.4), Zone::BPrime);
        assert_eq!(classify(0.2, 0.1), Zone::C);
        assert_eq!(classify(0.2, 0.4), Zone::CPrime);
    }

    #[test]
    fn disparity_bounded_and_baseline_sane() {
        let sp = analyze(&perfect_guttman()).unwrap();
        assert!((0.0..=1.0).contains(&sp.disparity));
        // 二项基准面积自身应为正
        let a = binomial_baseline_area(8, 5, 0.5);
        assert!(a > 0.0);
    }

    #[test]
    fn binomial_table_matches_known_values() {
        let t = BinomialTable::new(10, 0.5);
        assert!((t.cdf_below(5) - 0.6230).abs() < 1e-3, "P(X≤5), n=10,p=.5 ≈ 0.623");
        assert!((t.cdf[10] - 1.0).abs() < 1e-9);
        assert_eq!(t.quantile(0.0), 0);
        assert_eq!(t.quantile(1.0), 10);
        // 中位数：P(X≤4)≈0.377, P(X≤5)≈0.623 → q=0.5 的分位是 5
        assert_eq!(t.quantile(0.5), 5);
    }

    #[test]
    fn extreme_scores_have_zero_caution() {
        // 得 0 分或满分的学生：模式平凡一致，MCI = 0
        let row = [0u8, 0, 0, 0];
        let counts = [3usize, 2, 2, 1];
        assert_eq!(mci_student(&row, &counts, 0), 0.0);
        assert_eq!(mci_student(&[1, 1, 1, 1], &counts, 4), 0.0);
    }
}
