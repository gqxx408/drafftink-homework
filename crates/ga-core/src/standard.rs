//! # 导出分数：让不同考试可比（设计方案 §三）
//!
//! 原始分不可比——这次卷子难，75 分含金量高；下次卷子易，85 分反而差。
//! 要追踪学生进退步必须转换：
//!
//! | 分数 | 公式 | 用途 |
//! |---|---|---|
//! | Z | `(x − μ) / σ` | 基础 |
//! | **T** | `T = 10Z + 50` | **推荐主用**：无负数、数量级接近百分制，家长能看懂 |
//! | 百分等级 PR | `100 − (100R − 50) / N` | 最直观的「超过了百分之多少」 |
//! | 标准九分 | `5 + 2Z` 取整，夹到 1–9 | 快速分层 |
//!
//! 报告应同时给原始分和 T 分数，并用 T 分数画跨考次成长曲线。

/// 一名学生的导出分数。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct StandardScores {
    pub z: f32,
    /// T = 10Z + 50。
    pub t: f32,
    /// 百分等级 PR（0–100）：超过了百分之多少的同学。
    pub percentile: f32,
    /// 标准九分（1–9）。
    pub stanine: u8,
}

/// 由原始分 + 群体统计量 + 名次（1 = 最高分）计算。
///
/// `std_dev` 用**样本标准差**（与描述统计、Cronbach α 同口径）；σ=0 时退化处理
/// （全员同分：Z/T 取 0，PR = 100×(N−R+0.5)/N 的中点近似——直接给 50）。
pub fn compute(score: f32, mean: f32, std_dev: f32, rank: u32, n: usize) -> StandardScores {
    let z = if std_dev > 1e-9 { (score - mean) / std_dev } else { 0.0 };
    let t = 10.0 * z + 50.0;
    let percentile = if n == 0 {
        0.0
    } else if std_dev <= 1e-9 {
        50.0
    } else {
        (100.0 - (100.0 * rank as f32 - 50.0) / n as f32).clamp(0.0, 100.0)
    };
    StandardScores { z, t, percentile, stanine: stanine_from_z(z) }
}

/// 标准九分：`5 + 2Z` 四舍五入后夹到 1–9。
pub fn stanine_from_z(z: f32) -> u8 {
    let raw = (5.0 + 2.0 * z).round() as i32;
    raw.clamp(1, 9) as u8
}

/// 给全部实考生批量计算（含并列名次：同分同名次，标准竞赛排名 1,1,3…）。
pub fn batch(scores: &[f32]) -> Vec<StandardScores> {
    let n = scores.len();
    if n == 0 {
        return Vec::new();
    }
    let mean = scores.iter().sum::<f32>() / n as f32;
    let std_dev = if n > 1 {
        (scores.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / (n - 1) as f32).sqrt()
    } else {
        0.0
    };
    scores
        .iter()
        .map(|&s| {
            // 竞赛排名：1 + 严格高于我的人数（同分同名次，PR 公式的 R）
            let rank = 1 + scores.iter().filter(|&&o| o > s).count() as u32;
            compute(s, mean, std_dev, rank, n)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn z_and_t_known_values() {
        let s = compute(85.0, 70.0, 10.0, 1, 40);
        assert!(approx(s.z, 1.5));
        assert!(approx(s.t, 65.0));
        assert_eq!(s.stanine, 8); // 5 + 3 = 8
    }

    #[test]
    fn percentile_formula_from_design() {
        // PR = 100 − (100R − 50)/N；R=1, N=40 → 100 − 50/40 = 98.75
        let s = compute(85.0, 70.0, 10.0, 1, 40);
        assert!(approx(s.percentile, 98.75));
        // R=40, N=40 → 100 − 3950/40 = 1.25
        let s = compute(20.0, 70.0, 10.0, 40, 40);
        assert!(approx(s.percentile, 1.25));
    }

    #[test]
    fn stanine_clamped_to_1_9() {
        assert_eq!(stanine_from_z(-10.0), 1);
        assert_eq!(stanine_from_z(10.0), 9);
        assert_eq!(stanine_from_z(0.0), 5);
    }

    #[test]
    fn batch_competition_ranking_ties() {
        let out = batch(&[90.0, 90.0, 80.0]);
        // 并列第一：两人 rank=1 → PR = 100 − 50/3 ≈ 83.33
        assert!(approx(out[0].percentile, out[1].percentile));
        assert!(approx(out[0].percentile, 100.0 - 50.0 / 3.0));
        // 第三名 rank=3 → PR = 100 − 250/3 ≈ 16.67
        assert!(approx(out[2].percentile, 100.0 - 250.0 / 3.0));
    }

    #[test]
    fn zero_variance_degenerates_gracefully() {
        let out = batch(&[80.0, 80.0, 80.0]);
        assert!(out.iter().all(|s| approx(s.z, 0.0) && approx(s.t, 50.0) && s.percentile == 50.0));
    }
}
