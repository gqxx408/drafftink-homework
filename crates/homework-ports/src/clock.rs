//! 时钟端口：领域逻辑**不直接**取墙上时间。
//!
//! ## 为什么必须抽出来（这不是架构洁癖，是本项目的一个真实隐患）
//!
//! 改造前 `local_engine.rs` 用 `chrono::Local::now()` 算 14 天缺交窗口，
//! 而 `Local` 取的是**设备本地时区**。判定一旦依赖设备时区：
//! - 同一份 `hw.db`，桌面机在 UTC+8、手机在 UTC+0 → `since` 那天边界不同
//!   → 落在窗口内/外的作业条数不同 → 缺交次数不同 → 预警等级不同。
//! - 提示词 §8「双端一致（最重要）」要求 Android / 鸿蒙 / 桌面**逐条一致**，
//!   时区依赖让这条验收在原理上就不可能通过。
//!
//! 所以：领域逻辑只收一个「窗口起点日期」字符串，由调用方从 [`Clock`] 取。
//! 桌面传 [`SystemClock`]，契约测试传 [`FixedClock`] 冻结时间。
//!
//! ## 为什么是**固定偏移**而不是 IANA 时区库
//!
//! `chrono::Tz`（IANA 名）需要 `chrono-tz`，内嵌整张时区数据库，
//! 对移动端 `.so` 体积不友好（提示词 §8 要求测 APK/HAP 增量体积）。
//! 而本项目是**中国校区**业务：1991 年后无夏令时，UTC+8 是精确值而非近似。
//! 于是 `business_tz` 用「名字 + 固定偏移」两字段表达：
//! 名字只进日志便于排障，判定只认偏移。将来要支持海外校区，
//! 再把偏移换成查表也不影响判定层签名。

use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Utc};
use std::sync::Arc;

/// 业务时区（固定偏移）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusinessTz {
    offset: FixedOffset,
}

impl BusinessTz {
    /// 构造：偏移秒数（东八区 = 8 * 3600）。
    ///
    /// 边界按 chrono 的 `east_opt`：`-86400 < secs < 86400`（严格小于，
    /// 正好 ±24h 不是任何真实时区，chrono 也拒）。
    pub fn from_offset_secs(secs: i32) -> Result<Self, String> {
        FixedOffset::east_opt(secs)
            .map(|offset| Self { offset })
            .ok_or_else(|| format!("时区偏移越界（应在 -86400 < 秒 < 86400 内）：{secs}"))
    }

    /// 东八区（中国标准时间）。本项目默认值。
    pub const CST_PLUS_8: i32 = 8 * 3600;

    pub fn cst() -> Self {
        Self::from_offset_secs(Self::CST_PLUS_8).expect("+8h 是合法偏移")
    }

    /// 解析配置里的写法：接受 `"UTC"` / `"UTC+8"` / `"+08:00"` / `"28800"` 四种。
    ///
    /// ⚠️ **刻意不接受 IANA 名**（`"Asia/Shanghai"`）：接受它就得引 `chrono-tz`，
    /// 而它对无夏令时区系是纯负担。遇到 IANA 名会明确报错并提示改写法，
    /// 而不是静默按 UTC 处理（那是会算错预警的静默失败）。
    pub fn parse(s: &str) -> Result<Self, String> {
        let t = s.trim();
        if t.is_empty() {
            return Err("businessTz 不能为空（例：\"UTC+8\"）".into());
        }
        // 裸 "UTC" = 偏移 0，**不是**东八区。
        // （默认值已经是 UTC+8，这里若也返回 +8 就成了「写 UTC 拿到东八区」的静默错。）
        if t.eq_ignore_ascii_case("UTC") || t == "Z" {
            return Self::from_offset_secs(0);
        }
        if let Some(rest) = t.strip_prefix("UTC") {
            return Self::parse_signed_hms(rest);
        }
        if let Some(rest) = t.strip_prefix('+') {
            return Self::parse_hms(rest);
        }
        if let Some(rest) = t.strip_prefix('-') {
            let pos = Self::parse_hms(rest)?;
            return Self::from_offset_secs(-pos.offset.local_minus_utc());
        }
        if let Ok(secs) = t.parse::<i32>() {
            return Self::from_offset_secs(secs);
        }
        Err(format!(
            "businessTz 写法无法识别：{s:?}。请用 \"UTC+8\" / \"+08:00\" / \"28800\" \
             （本项目按固定偏移表达，不接受 IANA 时区名）"
        ))
    }

    /// 解析 `UTC` 之后的部分（**必带**正负号，如 `+8` / `+08:00` / `+0530`）。
    fn parse_signed_hms(s: &str) -> Result<Self, String> {
        let t = s.trim();
        if t.is_empty() {
            return Err("UTC 后面缺偏移（如 UTC+8）".into());
        }
        match t.as_bytes()[0] {
            b'+' => Self::parse_hms(&t[1..]),
            b'-' => {
                let pos = Self::parse_hms(&t[1..])?;
                Self::from_offset_secs(-pos.offset.local_minus_utc())
            }
            _ => Err(format!("UTC 后的偏移必须带正负号：{t:?}")),
        }
    }

    /// 解析**不带符号**的 `HH:MM[:SS]` / `HHMM` / `HH`。
    fn parse_hms(s: &str) -> Result<Self, String> {
        let t = s.trim();
        if t.is_empty() {
            return Err("时区偏移为空".into());
        }
        let (h, m, sec) = if let Some((h, m)) = t.split_once(':') {
            // HH:MM[:SS]
            let (h, m) = (h.trim(), m.trim());
            match m.split_once(':') {
                Some((m, s)) => (h, m, s.trim()),
                None => (h, m, "0"),
            }
        } else if t.len() == 4 && t.bytes().all(|b| b.is_ascii_digit()) {
            // 0800
            (&t[..2], &t[2..], "0")
        } else {
            (t, "0", "0")
        };
        let h: i32 = h.parse().map_err(|_| format!("时区小时位非法：{h:?}"))?;
        let m: i32 = m.parse().map_err(|_| format!("时区分钟位非法：{m:?}"))?;
        let sec: i32 = sec.parse().map_err(|_| format!("时区秒位非法：{sec:?}"))?;
        if m >= 60 || sec >= 60 {
            return Err(format!("时区分/秒位越界：{m:?}:{sec:?}"));
        }
        Self::from_offset_secs(h * 3600 + m * 60 + sec)
    }

    /// 偏移秒数（东为正）。
    pub fn offset_secs(&self) -> i32 {
        self.offset.local_minus_utc()
    }
    /// 显示名，仅用于日志与配置回显。
    pub fn label(&self) -> String {
        format!("UTC{}", self.offset)
    }

    /// 把 UTC 瞬时时间换算成业务时区的日期 `YYYY-MM-DD`。
    pub fn date_of(&self, at: DateTime<Utc>) -> String {
        at.with_timezone(&self.offset)
            .format("%Y-%m-%d")
            .to_string()
    }
}

impl Default for BusinessTz {
    fn default() -> Self {
        Self::cst()
    }
}

/// 时钟端口。实现必须 [`Send + Sync`]：判定层跑在共享 worker 上。
pub trait Clock: Send + Sync {
    /// 当前 UTC 瞬时时间。
    fn now(&self) -> DateTime<Utc>;

    /// 业务时区。
    fn tz(&self) -> BusinessTz;

    /// 「今天」在业务时区里的日期，`YYYY-MM-DD`。
    ///
    /// 预警窗口是**按天**切的（`date >= since` 是字符串比较），
    /// 判定层真正需要的其实是这一个方法而不是 `now()`。
    fn today(&self) -> String {
        self.tz().date_of(self.now())
    }

    /// 以 `days` 天前为起点的 `YYYY-MM-DD`，直接给判定层算窗口用。
    ///
    /// 默认实现走 `today()` 的字面减法，**不经过 UTC 瞬时时间**——
    /// 这条路径上没有任何时区换算，也就没有跨设备漂移。
    fn days_ago(&self, days: i64) -> String {
        let today = NaiveDate::parse_from_str(&self.today(), "%Y-%m-%d")
            .unwrap_or_else(|_| Utc::now().date_naive());
        (today - chrono::Duration::days(days))
            .format("%Y-%m-%d")
            .to_string()
    }
}

/// 共享句柄：判定层按值接收 `Arc<dyn Clock>`，便于测试注入。
pub type SharedClock = Arc<dyn Clock>;

/// 生产时钟：锚定**业务时区**，不是设备时区。
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    tz: BusinessTz,
}

impl SystemClock {
    pub fn new(tz: BusinessTz) -> Self {
        Self { tz }
    }
    /// 从配置字符串构造；解析失败回落东八区（§6：能力缺失不阻启动）。
    pub fn from_config(s: &str) -> Self {
        Self {
            tz: BusinessTz::parse(s).unwrap_or_default(),
        }
    }
}

impl Default for SystemClock {
    /// 默认东八区。换设备、换时区**都不改结果**——这正是要的效果。
    fn default() -> Self {
        Self::new(BusinessTz::cst())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
    fn tz(&self) -> BusinessTz {
        self.tz
    }
}

/// 测试时钟：时间冻结。
#[derive(Debug, Clone)]
pub struct FixedClock {
    at: DateTime<Utc>,
    /// `today()` 的返回值。独立于 `at`，可构造
    /// 「UTC 已过午夜但业务时区还没过」这类边界。
    today_override: Option<String>,
}

impl FixedClock {
    pub fn at(at: DateTime<Utc>) -> Self {
        Self {
            at,
            today_override: None,
        }
    }
    /// 只冻结业务日期，`now()` 走真实时间。
    pub fn today_on(today: &str) -> Self {
        Self {
            at: Utc::now(),
            today_override: Some(today.to_string()),
        }
    }
    /// 同时冻结瞬时时间与业务日期（构造跨日边界的测试用）。
    pub fn frozen(at: DateTime<Utc>, business_date: &str) -> Self {
        Self {
            at,
            today_override: Some(business_date.to_string()),
        }
    }
}

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.at
    }
    fn tz(&self) -> BusinessTz {
        BusinessTz::cst()
    }
    fn today(&self) -> String {
        self.today_override
            .clone()
            .unwrap_or_else(|| BusinessTz::cst().date_of(self.at))
    }
}

/// 从 Unix 毫秒构造（供绑定层把原生时间戳喂进来）。
pub fn from_unix_millis(ms: i64) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(chrono::Utc::now)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一个「给定 UTC 时刻在某时区的真实日期」——用 chrono 自己的换算当参照，
    /// 避免测试自己重写一遍时区算术（那就是自己验自己）。
    fn ref_date(tz: &BusinessTz, day: &str, hh: u32, mm: u32) -> String {
        let at = NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(hh, mm, 0)
            .unwrap()
            .and_utc();
        at.with_timezone(&tz.offset).format("%Y-%m-%d").to_string()
    }

    #[test]
    fn cst_is_plus_8() {
        assert_eq!(BusinessTz::cst().offset_secs(), 28_800);
        assert_eq!(BusinessTz::cst().label(), "UTC+08:00");
    }

    #[test]
    fn business_tz_not_device_tz_is_the_whole_point() {
        // 同一条 UTC 瞬时时间（23:30Z），东八区与 UTC 落在不同业务日期。
        // 改造前用 Local() 时，这两个数会随**运行机器**的时区变，
        // 于是「同一份 hw.db 在两台设备上算出不同预警」——这正是要消灭的。
        let cst = BusinessTz::cst();
        let utc = BusinessTz::from_offset_secs(0).unwrap();
        assert_ne!(
            ref_date(&cst, "2026-10-03", 23, 30),
            ref_date(&utc, "2026-10-03", 23, 30)
        );
        assert_eq!(ref_date(&cst, "2026-10-03", 23, 30), "2026-10-04");
        assert_eq!(ref_date(&utc, "2026-10-03", 23, 30), "2026-10-03");
        // 同一天正午则两者一致——说明差异确实来自跨日边界，不是恒定偏移
        assert_eq!(
            ref_date(&cst, "2026-10-03", 4, 0),
            ref_date(&utc, "2026-10-03", 4, 0)
        );
    }

    #[test]
    fn same_result_regardless_of_where_code_runs() {
        // 这是可断言的「跨端一致」：同一条数据 + 同一个业务时区 → 同一个窗口起点，
        // 与运行机器的时区无关。SystemClock 不读Local()，所以天然满足。
        let c = SystemClock::default();
        assert_eq!(c.tz().offset_secs(), 28_800);
        // 冻结到 2026-10-03 12:00Z（东八区 20:00，同日）
        let c = FixedClock::at(
            NaiveDate::parse_from_str("2026-10-03", "%Y-%m-%d")
                .unwrap()
                .and_hms_opt(12, 0, 0)
                .unwrap()
                .and_utc(),
        );
        assert_eq!(c.today(), "2026-10-03");
        assert_eq!(c.days_ago(14), "2026-09-19");
    }

    #[test]
    fn parse_accepts_four_written_forms() {
        for s in [
            "UTC+8", "+08:00", "28800", "UTC", "0", "-05:00", "UTC+0530", "UTC-5", "+8",
        ] {
            assert!(BusinessTz::parse(s).is_ok(), "应接受 {s:?}");
        }
        assert_eq!(BusinessTz::parse("UTC+8").unwrap().offset_secs(), 28_800);
        assert_eq!(BusinessTz::parse("+08:00").unwrap().offset_secs(), 28_800);
        assert_eq!(BusinessTz::parse("28800").unwrap().offset_secs(), 28_800);
        assert_eq!(BusinessTz::parse("+8").unwrap().offset_secs(), 28_800);
        assert_eq!(BusinessTz::parse("UTC+0530").unwrap().offset_secs(), 5 * 3600 + 1800);
        assert_eq!(BusinessTz::parse("UTC-5").unwrap().offset_secs(), -18_000);
        assert_eq!(BusinessTz::parse("-05:00").unwrap().offset_secs(), -18_000);
        // 裸 "UTC" 必须是偏移 0。若这里也返回 +8，就成了「写 UTC 拿到东八区」的静默错，
        // 而窗口整体偏 8 小时没人会发现。
        assert_eq!(BusinessTz::parse("UTC").unwrap().offset_secs(), 0);
        assert_eq!(BusinessTz::parse("Z").unwrap().offset_secs(), 0);
    }

    #[test]
    fn bare_utc_is_not_the_default_cst() {
        // 默认是东八区，但显式写 UTC 必须拿到 0——两者必须可区分
        assert_ne!(
            BusinessTz::parse("UTC").unwrap().offset_secs(),
            BusinessTz::default().offset_secs()
        );
    }

    #[test]
    fn parse_rejects_iana_name_loudly_not_silently_as_utc() {
        // 关键：IANA 名必须**报错**，不能静默当UTC。
        // 静默当 UTC 会让东八区用户的窗口整体偏 8 小时 → 算错预警且无人察觉。
        let e = BusinessTz::parse("Asia/Shanghai").unwrap_err();
        assert!(e.contains("Asia/Shanghai"), "错误信息应回显原值：{e}");
        assert!(e.contains("固定偏移"), "错误信息应说明正确写法：{e}");
        assert!(BusinessTz::parse("").is_err());
        assert!(BusinessTz::parse("nonsense").is_err());
    }

    #[test]
    fn parse_rejects_out_of_range() {
        assert!(BusinessTz::from_offset_secs(90_000).is_err());
        assert!(BusinessTz::parse("UTC+99:00").is_err());
        assert!(BusinessTz::parse("UTC+8:99").is_err());
    }

    #[test]
    fn days_ago_crosses_month_and_year_boundary() {
        let c = FixedClock::today_on("2026-10-03");
        assert_eq!(c.days_ago(1), "2026-10-02");
        // 10-03 减 14 天：10-03→09-30 是 3 天，再 11 天 → 09-19
        assert_eq!(c.days_ago(14), "2026-09-19"); // 跨月
        let y = FixedClock::today_on("2026-01-05");
        // 01-05 减 30 天：01-05→12-31 是 5 天，再 25 天 → 12-06
        assert_eq!(y.days_ago(30), "2025-12-06"); // 跨年
    }

    #[test]
    fn days_ago_handles_leap_day() {
        let c = FixedClock::today_on("2024-03-01");
        assert_eq!(c.days_ago(1), "2024-02-29");
    }

    #[test]
    fn today_can_diverge_from_utc_instant_at_midnight_edge() {
        // 23:59Z：UTC 已到 10-03 末尾，东八区已是 10-04
        let at = NaiveDate::parse_from_str("2026-10-03", "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(23, 59, 0)
            .unwrap()
            .and_utc();
        let c = FixedClock::at(at);
        assert_eq!(c.today(), "2026-10-04");
        // 但也可以显式冻结业务日期不等 UTC —— 判定层只认 today()
        let pinned = FixedClock::frozen(at, "2026-10-03");
        assert_eq!(pinned.today(), "2026-10-03");
        assert_eq!(pinned.days_ago(14), "2026-09-19");
    }

    #[test]
    fn bad_tz_config_does_not_block_startup() {
        // §6：依赖能力缺失不允许 panic / 阻断启动
        let c = SystemClock::from_config("Not/AZone");
        assert_eq!(c.tz().offset_secs(), 28_800, "应回落东八区而非崩");
        assert_eq!(c.today().len(), 10);
    }

    #[test]
    fn unix_millis_never_panics_on_junk() {
        // 绑定层把原生时间戳喂进来，脏数据不能让整个 Core 起不来
        let a = from_unix_millis(1_700_000_000_000);
        assert_eq!(a.timestamp(), 1_700_000_000);
        // 越界值回落 now()，不 panic
        let _ = from_unix_millis(i64::MAX);
        let _ = from_unix_millis(i64::MIN);
    }
}
