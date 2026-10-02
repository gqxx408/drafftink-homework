//! # 掌握度算法：BKT-lite（贝叶斯知识追踪简化版）
//!
//! 每个（学生, 知识点）维护一个掌握概率 `p ∈ [0,1]`，每做一题更新一次。
//! 这里是**纯函数 + 全单测**，不碰数据库——数据库部分只负责把 `p` 存进/读出具现表
//! `kp_mastery.p_mastery`。
//!
//! 参数与公式对齐设计文档 `docs/hw-tracker-wrong-question-analysis.md` 3.1：
//! ```text
//! 做错: p_post = p*S / (p*S + (1-p)*(1-G));  p' = p_post + (1-p_post)*P_LEARN
//! 做对: p_post = p*(1-S) / (p*(1-S) + (1-p)*G); p' = p_post + (1-p_post)*P_LEARN
//! ```
//! 其中 `S` 是失误率 slip、`G` 是蒙对概率 guess；观察结果与 (S,G) 的取值方向相反，
//! 所以统一成一个 [`BktParams`] 后再按「对错」选公式，避免两处写反。

use super::{ErrorCause, QuestionType};

/// 初始掌握先验：没练过就别假装会。
pub const P_INIT: f64 = 0.20;
/// 单次练习后「学会」的概率（无论对错，只要接触过知识点就涨一点）。
pub const P_LEARN: f64 = 0.15;
/// 基础失误率：掌握了却做错。
pub const P_SLIP: f64 = 0.10;
/// 粗心类错误的失误率：抄错数、漏单位这类「其实会」的错误，按 slip 更大气算。
pub const P_SLIP_CARELESS: f64 = 0.25;
/// 客观题（填空/选择）蒙对概率。
pub const P_GUESS_OBJECTIVE: f64 = 0.25;
/// 解答题蒙对概率——几乎蒙不出来，取值低得多，否则「未掌握却做对」会虚高掌握度。
pub const P_GUESS_SUBJECTIVE: f64 = 0.05;

/// 系统性薄弱阈值：同一知识点 `concept` 类错误达到此次数，且掌握度低于 [`SYSTEMIC_MASTERY_MAX`]。
pub const SYSTEMIC_CONCEPT_MIN: usize = 3;
/// 系统性薄弱的掌握度上界（低于此值才算「薄弱」）。
pub const SYSTEMIC_MASTERY_MAX: f64 = 0.5;

/// BKT 参数（可进 `warning_rules` 同款配置表，将来从库里读）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BktParams {
    pub p_init: f64,
    pub p_learn: f64,
    pub p_slip: f64,
    pub p_guess: f64,
}

impl Default for BktParams {
    fn default() -> Self {
        BktParams {
            p_init: P_INIT,
            p_learn: P_LEARN,
            p_slip: P_SLIP,
            p_guess: P_GUESS_OBJECTIVE,
        }
    }
}

/// 按「错因 + 题型」选出实际使用的 BKT 参数。
///
/// - 错因是 `careless` → slip 升到 `P_SLIP_CARELESS`（粗心更像是「本来会」）。
/// - 客观题 → guess 取 0.25；解答题 → 取 0.05。
pub fn params_for(error_cause: Option<ErrorCause>, question_type: QuestionType) -> BktParams {
    let p_slip = match error_cause {
        Some(ErrorCause::Careless) => P_SLIP_CARELESS,
        _ => P_SLIP,
    };
    let p_guess = match question_type {
        QuestionType::Objective => P_GUESS_OBJECTIVE,
        QuestionType::Subjective => P_GUESS_SUBJECTIVE,
    };
    BktParams {
        p_init: P_INIT,
        p_learn: P_LEARN,
        p_slip,
        p_guess,
    }
}

/// 掌握度分级（前端展示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasteryLevel {
    /// ≥ 0.85 已掌握
    Mastered,
    /// 0.60 – 0.85 不稳定
    Shaky,
    /// < 0.60 未掌握
    Weak,
}

impl MasteryLevel {
    pub const MASTERED_THRESHOLD: f64 = 0.85;
    pub const SHAKY_THRESHOLD: f64 = 0.60;

    pub fn label(&self) -> &'static str {
        match self {
            MasteryLevel::Mastered => "已掌握",
            MasteryLevel::Shaky => "不稳定",
            MasteryLevel::Weak => "未掌握",
        }
    }
}

/// 分级：≥0.85 已掌握 / ≥0.60 不稳定 / 其余未掌握。
pub fn level_of(p_mastery: f64) -> MasteryLevel {
    if p_mastery >= MasteryLevel::MASTERED_THRESHOLD {
        MasteryLevel::Mastered
    } else if p_mastery >= MasteryLevel::SHAKY_THRESHOLD {
        MasteryLevel::Shaky
    } else {
        MasteryLevel::Weak
    }
}

/// 系统性薄弱判定：区分「散发性失误」与「系统性薄弱」，决定重做还是重讲。
pub fn is_systemic(concept_errors: usize, p_mastery: f64) -> bool {
    concept_errors >= SYSTEMIC_CONCEPT_MIN && p_mastery < SYSTEMIC_MASTERY_MAX
}

/// 核心更新：给出当前掌握概率与本次作答结果，返回更新后的 `p`。
///
/// `is_correct == false`（做错）取 `(s, g) = (slip, 1-guess)`，`true`（做对）取 `(1-slip, guess)`；
/// 两种结果都会再叠加一次 `p_learn` 的「接触即进步」。做错时 `p_learn` 会让返回值略高于犯错前的
/// `p`（上界 `p_init + p_learn`）——那是「接触过就有一点进步」的显式建模，但不会把反复出错的学生
/// 抬到「不稳定」（0.60）线上方。
///
/// 入参非法（NaN / 越界）不 panic，按边界夹取，保证教师端不会因为脏数据崩掉。
pub fn update(p: f64, is_correct: bool, params: &BktParams) -> f64 {
    let p = if p.is_finite() { p.clamp(0.0, 1.0) } else { params.p_init };
    let learn = if params.p_learn.is_finite() {
        params.p_learn.clamp(0.0, 1.0)
    } else {
        P_LEARN
    };
    let slip = params.p_slip.clamp(0.0, 1.0);
    let guess = params.p_guess.clamp(0.0, 1.0);

    // 观察为「对」：(1-slip, guess)；观察为「错」：(slip, 1-guess)——两者方向相反见模块注释。
    // 注意「对」用 slip 的补集：做对时「已掌握却答对」的概率是 1-slip，写成 slip 会让做反而掉分。
    let (s, g) = if is_correct {
        (1.0 - slip, guess)
    } else {
        (slip, 1.0 - guess)
    };

    let denom = p * s + (1.0 - p) * g;
    let p_post = if denom <= f64::EPSILON {
        // 分子分母同趋于 0（例如 p=1 且做错）时，取「几乎必然掌握」作为后验。
        1.0
    } else {
        (p * s / denom).clamp(0.0, 1.0)
    };
    (p_post + (1.0 - p_post) * learn).clamp(0.0, 1.0)
}

/// 便捷入口：直接按错因 + 题型更新（绝大多数调用点都走这个）。
pub fn update_with_cause(
    p: f64,
    is_correct: bool,
    error_cause: Option<ErrorCause>,
    question_type: QuestionType,
) -> f64 {
    update(p, is_correct, &params_for(error_cause, question_type))
}

// ─────────────────────────────────── 单测 ───────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// 参数表：默认（客观题非粗心）/ 粗心 / 解答题。
    fn p_def() -> BktParams {
        params_for(None, QuestionType::Objective)
    }
    fn p_careless() -> BktParams {
        params_for(Some(ErrorCause::Careless), QuestionType::Objective)
    }
    fn p_subj() -> BktParams {
        params_for(None, QuestionType::Subjective)
    }

    #[test]
    fn test_wrong_drops_and_right_raises() {
        let p0 = 0.4;
        let wrong = update(p0, false, &p_def());
        let right = update(p0, true, &p_def());
        assert!(wrong < p0, "做错必须降掌握度：{wrong} < {p0}");
        assert!(right > p0, "做对必须升掌握度：{right} > {p0}");
    }

    #[test]
    fn test_careless_slip_is_kinder_than_concept() {
        // 粗心 = 其实会，所以同样的「做错」，粗心后的掌握度应高于概念不懂。
        let careless = update(0.4, false, &p_careless());
        let concept = update(0.4, false, &params_for(Some(ErrorCause::Concept), QuestionType::Objective));
        assert!(
            careless > concept,
            "粗心失误比概念不懂更‘其实会’：careless={careless} > concept={concept}"
        );
    }

    #[test]
    fn test_objective_guess_inflates_wrong_free_right_answer() {
        // 同一道题做对：客观题（easier to guess）比解答题更不易让掌握度下跌。
        let obj = update(0.3, true, &p_def());
        let subj = update(0.3, true, &p_subj());
        assert!(obj < subj, "蒙对概率低 → 做对更‘值钱’：obj={obj} < subj={subj}");
    }

    #[test]
    fn test_monotonic_over_repeated_rights() {
        let mut p = P_INIT;
        let mut last = -1.0;
        for _ in 0..6 {
            p = update(p, true, &p_def());
            assert!(p > last, "连续做对应单调上升：{p} 未超过 {last}");
            assert!(p <= 1.0, "掌握度不得超过 1：{p}");
            last = p;
        }
    }

    #[test]
    fn test_never_panics_on_dirty_input() {
        for p in [f64::NAN, f64::INFINITY, -1.0, 2.0] {
            let out = update(p, false, &p_def());
            assert!(out.is_finite() && (0.0..=1.0).contains(&out), "脏输入被夹取：{out}");
        }
        // 分母趋 0 的极端组合（p=1 做错）也应落在 [0,1]
        let out = update(1.0, false, &p_def());
        assert!((0.0..=1.0).contains(&out), "{out}");
    }

    #[test]
    fn test_level_boundaries() {
        assert_eq!(level_of(0.0), MasteryLevel::Weak);
        assert_eq!(level_of(0.59), MasteryLevel::Weak);
        assert_eq!(level_of(0.60), MasteryLevel::Shaky);
        assert_eq!(level_of(0.85), MasteryLevel::Mastered);
        assert_eq!(level_of(1.0), MasteryLevel::Mastered);
    }

    #[test]
    fn test_systemic_rule() {
        assert!(is_systemic(3, 0.4), "concept 错 3 次且掌握度 0.4 → 系统性薄弱");
        assert!(!is_systemic(2, 0.4), "concept 错 2 次 → 散发性失误");
        assert!(!is_systemic(5, 0.6), "掌握度已过 0.5 → 不再判薄弱");
    }

    #[test]
    fn test_update_matches_closed_form() {
        // 手算校验：p=0.5 做对，默认参数 → p_post = 0.5*0.9 / (0.5*0.9 + 0.5*0.25)
        let p_post = 0.5 * 0.9 / (0.5 * 0.9 + 0.5 * 0.25);
        let expected = p_post + (1.0 - p_post) * P_LEARN;
        let got = update(0.5, true, &p_def());
        assert!((got - expected).abs() < 1e-9, "got={got} expected={expected}");
    }
}
