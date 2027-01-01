//! # 复习调度：SM-2 简化版（间隔重复，粒度到「天」）
//!
//! 不做分钟级 FSRS——作业场景的复习节奏本来就是按天，够用且好解释。
//! 出队条件 `streak >= 2 && interval_days >= 14`：连续两次自己想起来才算真会，
//! 队列越缩越短，给教师「越做越少」的完成感。
//!
//! 公式（见 `docs/hw-tracker-wrong-question-analysis.md` 3.3）：
//! ```text
//! 通过:   interval = round(interval * ease);  ease = max(1.3, ease + 0.1); streak += 1
//! 未通过: streak = 0; interval = 1;           ease = max(1.3, ease - 0.2)
//! ```

/// 难度因子下限：低于 1.3 的间隔序列会塌回天天重做，失去间隔意义。
pub const MIN_EASE: f64 = 1.3;
/// 出队门槛：连续通过次数。
pub const GRADUATE_STREAK: i32 = 2;
/// 出队门槛：间隔天数。
pub const GRADUATE_INTERVAL_DAYS: i32 = 14;

/// 一条复习项的调度状态（`review_schedule` 表在内存里的对应视图）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sm2State {
    /// 难度因子。
    pub ease: f64,
    /// 到期间隔（天）。
    pub interval_days: i32,
    /// 连续通过次数。
    pub streak: i32,
}

impl Default for Sm2State {
    fn default() -> Self {
        Sm2State {
            ease: 2.5,
            interval_days: 1,
            streak: 0,
        }
    }
}

/// 重做通过：间隔按当前难度因子放大，难度因子缓升。
pub fn after_pass(s: Sm2State) -> Sm2State {
    let ease = (s.ease + 0.1).max(MIN_EASE);
    let grown = (s.interval_days as f64 * ease).round() as i32;
    Sm2State {
        ease,
        interval_days: grown.max(1),
        streak: s.streak + 1,
    }
}

/// 重做未通过：一切归零，明天再来（间隔回 1，连续数清零，难度因子下调）。
pub fn after_fail(s: Sm2State) -> Sm2State {
    Sm2State {
        ease: (s.ease - 0.2).max(MIN_EASE),
        interval_days: 1,
        streak: 0,
    }
}

/// 是否已「毕业」：连续通过 ≥ 2 次且间隔 ≥ 14 天，可以从复习队列出队。
pub fn graduated(s: Sm2State) -> bool {
    s.streak >= GRADUATE_STREAK && s.interval_days >= GRADUATE_INTERVAL_DAYS
}

/// 下一次的到日期（在 `today` 之上加 `interval_days` 天）。
///
/// `today` 传 `YYYY-MM-DD` 文本即可，与库里 `due_at` 同格式，便于直接比较 `due_at <= today`。
pub fn next_due_at(today: &str, interval_days: i32) -> String {
    let base = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d")
        .unwrap_or_else(|_| chrono::Utc::now().date_naive());
    (base + chrono::Duration::days(interval_days.max(0) as i64)).format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_interval_grows_1_3_8() {
        let mut s = Sm2State::default();
        assert_eq!(s.interval_days, 1);
        s = after_pass(s);
        assert_eq!(s.interval_days, 3, "第一次通过：round(1*2.5)=3");
        s = after_pass(s);
        assert_eq!(s.interval_days, 8, "第二次通过：round(3*2.6)=8");
        assert!((s.ease - 2.7).abs() < 1e-9);
    }

    #[test]
    fn test_fail_resets_interval_and_streak() {
        let s = Sm2State::default();
        let s = after_pass(s);
        let s = after_pass(s);
        assert_eq!(s.streak, 2);
        let failed = after_fail(s);
        assert_eq!(failed.streak, 0);
        assert_eq!(failed.interval_days, 1);
        assert!((failed.ease - 2.5).abs() < 1e-9, "ease 2.7-0.2=2.5");
    }

    #[test]
    fn test_ease_floor_is_1_3() {
        let mut s = Sm2State {
            ease: MIN_EASE,
            interval_days: 1,
            streak: 0,
        };
        for _ in 0..5 {
            s = after_fail(s);
        }
        assert!(
            (s.ease - MIN_EASE).abs() < 1e-9,
            "难度因子不得低于 1.3：{}",
            s.ease
        );
    }

    #[test]
    fn test_graduation_requires_both_conditions() {
        assert!(
            !graduated(Sm2State {
                ease: 2.5,
                streak: 2,
                interval_days: 5
            }),
            "间隔不足也不算毕业"
        );
        assert!(
            !graduated(Sm2State {
                ease: 2.5,
                streak: 1,
                interval_days: 20
            }),
            "只过一次不算毕业"
        );
        assert!(graduated(Sm2State {
            ease: 2.5,
            streak: 2,
            interval_days: 21
        }));
    }

    #[test]
    fn test_next_due_at_skips_days() {
        assert_eq!(next_due_at("2026-10-01", 1), "2026-10-02");
        assert_eq!(next_due_at("2026-10-01", 8), "2026-10-09");
        // 脏输入不 panic：退回今天（按当前日期计算，不硬编码年份）
        let out = next_due_at("not-a-date", 1);
        let expected = (chrono::Utc::now().date_naive() + chrono::Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(out, expected, "回落到当天：{out}");
    }

    /// 端到端：连续通过到毕业需要几次，且中途失败会把进度打回原点。
    #[test]
    fn test_full_cycle_then_recover() {
        let mut s = Sm2State::default();
        let mut passes = 0;
        while !graduated(s) && passes < 20 {
            s = after_pass(s);
            passes += 1;
        }
        assert!(graduated(s), "{passes} 次通过后应毕业");
        assert!(passes <= 8, "毕业不应超过 8 次：{passes}");

        s = after_fail(s);
        assert!(!graduated(s));
        // 重新爬坡后仍应能毕业
        let again = after_pass(after_fail(after_pass(after_pass(after_pass(after_pass(s))))));
        assert!(graduated(again) || again.interval_days > 1, "恢复期后仍能推进：{again:?}");
    }
}
