//! 跨 FFI 的尺寸与容量上限。
//!
//! 提示词 §5 的硬规则在这里集中成常量，并被 FFI 层与判定层共同引用：
//! **上限只在端口层定义一次**，绑定层不允许自己拍数字——
//! 拍两遍就会出现「Kotlin 侧限 1000、ArkTS 侧限 500」，
//! 然后同一批数据在两端行为不同，又是一处「双源」。

/// 单页最大条数。`limit` 超过此值按此值截断，不报错（分页是正常用法）。
pub const MAX_PAGE_LIMIT: u32 = 500;

/// 列表类字段（`Vec<T>` 跨桥）的最大元素数。
/// 超出应在**构造 DTO 时**就被拒绝或分页，不靠对端自觉。
pub const MAX_LIST_ITEMS: usize = 1000;

/// 单个文本字段的最大字节数（UTF-8）。
///
/// 选字节而非字符：FFI 边界上真正被拷贝的是字节，
/// 用字符数会让「看起来 300 字的评语」实际占 900 字节。
pub const MAX_EVENT_TEXT_LEN: usize = 4096;

/// 单个 `Record`（键值对记录）序列化后的最大字节数。
pub const MAX_RECORD_BYTES: usize = 16 * 1024;

/// 事件回调的批大小上限。
///
/// 提示词 §4：回调批聚合「每批 16~64 条、10~50ms 合并」。
/// 16 是下限（低于它网络/桥接开销开始反超收益），64 是上限
/// （再大 UI 线程一次要处理太多，掉帧）。
pub const MAX_EVENT_BATCH: usize = 64;

/// 事件批聚合的最小批大小。
pub const MIN_EVENT_BATCH: usize = 16;

/// 把调用方传入的 `limit` 夹到 `[1, MAX_PAGE_LIMIT]`。
///
/// 返回 `1` 而不是 `0`：`LIMIT 0` 在不同 driver 语义不同
/// （SQLite 返回空、某些 ORM 当成「不限」），是典型的跨 driver 分叉点。
pub fn clamp_limit(limit: u32) -> u32 {
    limit.clamp(1, MAX_PAGE_LIMIT)
}

/// 校验文本长度（按字节），超限给一个稳定的 `INVALID_INPUT` 语义。
///
/// 顺带挡 NUL：提示词 §5「全 UTF-8，校验无 NUL」——
/// 内嵌 NUL 会让 C 侧字符串被截断，是典型的 FDI 漏洞面。
pub fn validate_text(field: &str, s: &str) -> Result<(), String> {
    if s.contains('\0') {
        return Err(format!("{field} 不得包含 NUL 字节"));
    }
    if s.len() > MAX_EVENT_TEXT_LEN {
        return Err(format!(
            "{field} 超长：{} 字节 > 上限 {MAX_EVENT_TEXT_LEN}",
            s.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_never_returns_zero() {
        // LIMIT 0 是跨 driver 语义分叉点，必须夹成 1
        assert_eq!(clamp_limit(0), 1);
        assert_eq!(clamp_limit(1), 1);
        assert_eq!(clamp_limit(500), 500);
        assert_eq!(clamp_limit(999_999), MAX_PAGE_LIMIT);
    }

    #[test]
    fn nul_is_rejected() {
        assert!(validate_text("text", "正常文本").is_ok());
        assert!(validate_text("text", "带\u{0}NUL").is_err());
    }

    #[test]
    fn oversize_text_is_rejected() {
        let big = "x".repeat(MAX_EVENT_TEXT_LEN + 1);
        assert!(validate_text("text", &big).is_err());
        let ok = "x".repeat(MAX_EVENT_TEXT_LEN);
        assert!(validate_text("text", &ok).is_ok());
    }

    #[test]
    fn length_is_measured_in_bytes_not_chars() {
        // 3 字节一个的汉字：1365 个字 = 4095 字节（过），1366 字 = 4098（挂）
        let ok = "汉".repeat(MAX_EVENT_TEXT_LEN / 3);
        assert_eq!(ok.len(), 4095);
        assert!(validate_text("text", &ok).is_ok());
        let bad = "汉".repeat(MAX_EVENT_TEXT_LEN / 3 + 1);
        assert!(validate_text("text", &bad).is_err());
    }

    /// 常量之间的关系在**编译期**就该锁死：改错一个数值，
    /// 整仓`cargo build` 就红，而不是等某条批处理路径跑到才炸。
    const _: () = assert!(MIN_EVENT_BATCH < MAX_EVENT_BATCH);
    const _: () = assert!(MAX_EVENT_BATCH <= MAX_LIST_ITEMS);
    const _: () = assert!(MAX_PAGE_LIMIT as usize <= MAX_LIST_ITEMS);
    const _: () = assert!(MAX_RECORD_BYTES > MAX_EVENT_TEXT_LEN);
}
