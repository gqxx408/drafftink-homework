//! # 第一层：描述统计（设计方案 §二）
//!
//! 人人都要看的那一层，但有两处**必须做对**：
//!
//! 1. **及格线 / 良好线 / 优秀线全部可配置**（[`Thresholds`]）——这些是政策性的，
//!    随学段、地区、科目变化，硬编码 60/85 是给自己埋雷；
//! 2. **偏态分布时中位数比均分诚实**——所以均分、中位数、众数并列给出，
//!    偏度峰度一并算出，报告据此提示「卷子偏易/偏难」。

use crate::{GaError, GaResult};

/// 比率阈值（均为「占满分百分比」）。默认值是常见口径，不是真理。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Thresholds {
    /// 及格线（默认 60 = 60%）。
    pub pass: f32,
    /// 良好线（默认 75）。
    pub good: f32,
    /// 优秀线（默认 85；小学、中考、会考各不相同）。
    pub excellent: f32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { pass: 60.0, good: 75.0, excellent: 85.0 }
    }
}

/// 分数段（默认 10 分一段）。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ScoreBand {
    /// 展示标签，如 "80–89"。
    pub label: String,
    /// 含下界。
    pub lo: f32,
    /// 不含上界（最后一段含满分）。
    pub hi: f32,
    pub count: usize,
}

/// 一份卷子的描述统计。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DescriptiveStats {
    pub n: usize,
    pub mean: f32,
    pub median: f32,
    /// 众数（全部值频数同为 1 时为 `None`——连续分数没有有意义的众数）。
    pub mode: Option<f32>,
    pub max: f32,
    pub min: f32,
    pub range: f32,
    /// 样本标准差（n−1；与 Cronbach α 的方差口径一致）。
    pub std_dev: f32,
    pub variance: f32,
    /// 变异系数 CV = σ/μ × 100%，用于跨科目 / 跨卷子比较离散程度。
    pub cv: f32,
    /// 四分位数（QUARTILE.INC 口径：位置 (n−1)·p 线性插值）。
    pub q1: f32,
    pub q2: f32,
    pub q3: f32,
    pub iqr: f32,
    /// 偏度 g1 = m₃/m₂^1.5。**负偏（高分堆积）说明卷子偏易**。
    pub skewness: f32,
    /// 超额峰度 g2 = m₄/m₂² − 3。
    pub kurtosis: f32,
    pub pass_rate: f32,
    pub good_rate: f32,
    pub excellent_rate: f32,
    pub bands: Vec<ScoreBand>,
}

/// 对一组实考分数做描述统计。
///
/// `scores` 只应包含**实考生**（缺考生已在导入层剔除）；空集报错而不是返回 0——
/// 一份「n=0 的分析」比没有分析更容易被误用。
pub fn describe(scores: &[f32], full_score: f32, th: &Thresholds) -> GaResult<DescriptiveStats> {
    if scores.is_empty() {
        return Err(GaError::Data("没有实考分数可分析".into()));
    }
    if full_score <= 0.0 {
        return Err(GaError::Data(format!("full_score 必须为正，当前 {full_score}")));
    }
    let n = scores.len();
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));

    let sum: f32 = sorted.iter().sum();
    let mean = sum / n as f32;

    let median = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };

    // 众数：出现次数最多的值（同频取较小值）；全部只出现一次 → None
    let mode = {
        let mut counts: std::collections::BTreeMap<u32, (f32, usize)> = std::collections::BTreeMap::new();
        for &s in scores {
            // 以 0.01 粒度离散化，避免浮点误差把同分拆成多个键
            let key = (s * 100.0).round() as u32;
            counts.entry(key).and_modify(|e| e.1 += 1).or_insert((s, 1));
        }
        let max_freq = counts.values().map(|e| e.1).max().unwrap_or(0);
        if max_freq > 1 {
            counts.values().find(|e| e.1 == max_freq).map(|e| e.0)
        } else {
            None
        }
    };

    let max = sorted[n - 1];
    let min = sorted[0];

    // 样本方差（n−1）；n=1 时方差无定义，记 0 并让 CV 等随之为 0
    let variance = if n > 1 {
        sorted.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / (n - 1) as f32
    } else {
        0.0
    };
    let std_dev = variance.sqrt();
    let cv = if mean != 0.0 { std_dev / mean * 100.0 } else { 0.0 };

    // 四分位（QUARTILE.INC：位置 (n−1)p 线性插值）
    let quantile = |p: f32| -> f32 {
        let pos = (n - 1) as f32 * p;
        let lo = pos.floor() as usize;
        let hi = (lo + 1).min(n - 1);
        let frac = pos - lo as f32;
        sorted[lo] * (1.0 - frac) + sorted[hi] * frac
    };
    let q1 = quantile(0.25);
    let q2 = median;
    let q3 = quantile(0.75);

    // 偏度 / 超额峰度（观测分布的矩估计）
    let (skewness, kurtosis) = if n >= 3 && variance > 0.0 {
        let m2 = variance * (n - 1) as f32 / n as f32; // 总体二阶矩
        if m2 > 0.0 {
            let m3 = scores.iter().map(|s| (s - mean).powi(3)).sum::<f32>() / n as f32;
            let m4 = scores.iter().map(|s| (s - mean).powi(4)).sum::<f32>() / n as f32;
            (m3 / m2.powf(1.5), m4 / (m2 * m2) - 3.0)
        } else {
            (0.0, 0.0)
        }
    } else {
        (0.0, 0.0)
    };

    let pct_of_full = |s: f32| s / full_score * 100.0;
    let rate = |pred: &dyn Fn(f32) -> bool| {
        scores.iter().filter(|&&s| pred(s)).count() as f32 / n as f32 * 100.0
    };
    let pass_rate = rate(&|s| pct_of_full(s) >= th.pass);
    let good_rate = rate(&|s| pct_of_full(s) >= th.good);
    let excellent_rate = rate(&|s| pct_of_full(s) >= th.excellent);

    // 分数段：10 分一段（step 可在调用方按需改）；最后一段右闭，含满分
    let step = 10.0;
    let mut bands: Vec<ScoreBand> = Vec::new();
    let mut lo = 0.0f32;
    while lo < full_score {
        let hi = (lo + step).min(full_score);
        let label = if hi >= full_score {
            format!("{:.0}–{:.0}", lo, full_score)
        } else {
            format!("{:.0}–{:.0}", lo, hi)
        };
        let count = if hi >= full_score {
            scores.iter().filter(|&&s| s >= lo && s <= hi).count()
        } else {
            scores.iter().filter(|&&s| s >= lo && s < hi).count()
        };
        bands.push(ScoreBand { label, lo, hi, count });
        lo = hi;
    }

    Ok(DescriptiveStats {
        n,
        mean,
        median,
        mode,
        max,
        min,
        range: max - min,
        std_dev,
        variance,
        cv,
        q1,
        q2,
        q3,
        iqr: q3 - q1,
        skewness,
        kurtosis,
        pass_rate,
        good_rate,
        excellent_rate,
        bands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn known_small_sample() {
        // 手算样例：0, 50, 60, 70, 100（n=5, mean=56）
        let s = describe(&[0.0, 50.0, 60.0, 70.0, 100.0], 100.0, &Thresholds::default()).unwrap();
        assert_eq!(s.n, 5);
        assert!(approx(s.mean, 56.0));
        assert!(approx(s.median, 60.0));
        assert_eq!(s.mode, None, "全不重复 → 无众数");
        assert!(approx(s.max, 100.0));
        assert!(approx(s.min, 0.0));
        assert!(approx(s.range, 100.0));
        // 样本方差：Σ(x−56)² = 3136+36+16+196+1936 = 5320；/4 = 1330
        assert!(approx(s.variance, 1330.0), "实际 {}", s.variance);
        assert!(approx(s.std_dev, 1330.0f32.sqrt()));
        // QUARTILE.INC: Q1 位置 (5−1)×0.25=1 → sorted[1]=50
        assert!(approx(s.q1, 50.0));
        assert!(approx(s.q3, 70.0), "位置 3 → sorted[3]=70");
        assert!(approx(s.iqr, 20.0));
        // 比率：及格(≥60) = 60,70,100 三人 = 60%；良好(≥75) 只有 100 = 20%
        assert!(approx(s.pass_rate, 60.0), "实际 {}", s.pass_rate);
        assert!(approx(s.good_rate, 20.0), "实际 {}", s.good_rate);
        assert!(approx(s.excellent_rate, 20.0));
        // 分数段：0–9 有 1 人（那个 0 分）
        let band0 = s.bands.iter().find(|b| b.lo == 0.0).unwrap();
        assert_eq!(band0.count, 1);
        let last = s.bands.last().unwrap();
        assert_eq!(last.count, 1, "最后一段右闭含满分");
    }

    #[test]
    fn mode_picks_most_frequent() {
        let s = describe(&[70.0, 70.0, 80.0, 90.0], 100.0, &Thresholds::default()).unwrap();
        assert_eq!(s.mode, Some(70.0));
    }

    #[test]
    fn negative_skew_flags_easy_paper() {
        // 高分堆积 → 负偏
        let s = describe(&[90.0, 92.0, 94.0, 96.0, 98.0, 30.0], 100.0, &Thresholds::default()).unwrap();
        assert!(s.skewness < 0.0, "高分堆积应为负偏，实际 {}", s.skewness);
    }

    #[test]
    fn empty_scores_is_error() {
        assert!(describe(&[], 100.0, &Thresholds::default()).is_err());
    }
}
