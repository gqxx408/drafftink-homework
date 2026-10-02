//! # 学科归一（hw.db 里学科有两种写法混着用）
//!
//! 内核要按学科取预警容差（语数外的波动容忍度不同，见 `hub_core::warning_model`
//! 的 `SubjectConfig`），但库里同一个学科可能以两种面目出现：
//!
//! - **中文名**：「语文」「数学」「英语」，是 `assignments.subject` 与知识点树的落库写法
//!   （前端 `SUBJECTS` 就是这 8 个中文名）；
//! - **英文名**：`Chinese` / `Math` / `English`，是 P2P 事件与中枢的写法
//!   （`p2p_remote_events.subject`、`P2pSync` 构造时传的那个 `subject`）。
//!
//! 如果各处各自 `match` 一遍，就会有人在「语文」上认不出中文、有人在「Math」上认不出英文，
//! 于是同一科被拆成两桶算两遍、容差还取错。所以**所有学科字符串都必须先过
//! [`parse`] / [`canon`]，再交给引擎**，这里就是唯一转换点。
//!
//! ## 为什么「物理/化学/…」也是 Other
//!
//! `Subject` 只有 4 个值（语/数/外/其它）。小四门与史地生共用 `Other`：它们的
//! 容差取中性值（0.5 / 3.0），既不比语文敏感、也不比数学宽容——宁可保守。

use std::str::FromStr;

use hub_core::models::Subject;

/// 中文名 → `Subject`（只列会单独识别的三科，其余走 Common）。
fn by_chinese(s: &str) -> Option<Subject> {
    match s.trim() {
        "语文" | "語文" => Some(Subject::Chinese),
        "数学" | "數學" => Some(Subject::Math),
        "英语" | "英語" => Some(Subject::English),
        _ => None,
    }
}

/// 任意写法 → [`Subject`]：**中文名与英文名都认，认不出（含空/未知学科）一律 Other**。
///
/// 认不出返回 Other 而不是报错，是刻意的：作业表 `subject` 列有 `NOT NULL DEFAULT ''`
/// 的历史，老库里全是空串，让老师为「怎么填学科」卡住不值得——按中性容差算就是了。
pub fn parse(s: &str) -> Subject {
    // 英文名直接复用中枢那份 `FromStr`（它容忍大小写、不认识时回退 Other），
    // 这样两边对同一字符串的判定永远一致，不会各自漂移。
    by_chinese(s)
        .or_else(|| Subject::from_str(s.trim()).ok())
        .unwrap_or(Subject::Other)
}

/// 归一键：`Subject::as_str()` 的英文形式，用于**分组键**与 `warning_id`（跨机器稳定、无中文编码坑）。
pub fn key(s: Subject) -> &'static str {
    s.as_str()
}

/// 库里的原始学科值 → **分组键**。
///
/// - 「语文」/「Chinese」→ `"Chinese"`，两种写法进同一桶（否则一科被拆两半）；
/// - 空串 / 只有空白 → `""`，代表**老库没录学科**的那批作业，单独当一桶按 Other 算。
pub fn canon(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    key(parse(raw)).to_string()
}

/// 界面显示名（中文）：预警原因里前缀用，比 `Subject::as_str()` 的 "Chinese" 好认。
pub fn label(s: Subject) -> &'static str {
    match s {
        Subject::Chinese => "语文",
        Subject::Math => "数学",
        Subject::English => "英语",
        Subject::Other => "其它",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验收：两种写法必须归一到同一个 Subject（这是本模块存在的理由）。
    #[test]
    fn test_parse_accepts_both_conventions() {
        assert_eq!(parse("语文"), Subject::Chinese);
        assert_eq!(parse("Chinese"), Subject::Chinese);
        assert_eq!(parse("chinese"), Subject::Chinese);
        assert_eq!(parse(" 语文 "), Subject::Chinese);
        assert_eq!(parse("数学"), Subject::Math);
        assert_eq!(parse("Math"), Subject::Math);
        assert_eq!(parse("英语"), Subject::English);
        assert_eq!(parse("English"), Subject::English);
    }

    /// 验收：空与未知一律 Other，绝不 panic、绝不报错。
    #[test]
    fn test_parse_falls_back_to_other() {
        for s in ["", "   ", "物理", "化学", "生物", "历史", "地理", "不存在的科", "其它"] {
            assert_eq!(parse(s), Subject::Other, "{s} 应归 Other");
        }
    }

    /// 验收：分组键把中英两种写法并成一桶，空串另成一桶。
    #[test]
    fn test_canon_buckets() {
        assert_eq!(canon("语文"), "Chinese");
        assert_eq!(canon("Chinese"), "Chinese");
        assert_eq!(canon("数学"), "Math");
        assert_eq!(canon("英语"), "English");
        assert_eq!(canon("物理"), "Other");
        assert_eq!(canon(""), "");
        assert_eq!(canon("  "), "");
    }

    /// 验收：显示名是中文（预警原因要给学生/老师看，不能是 "Chinese"）。
    #[test]
    fn test_labels_are_chinese() {
        assert_eq!(label(Subject::Chinese), "语文");
        assert_eq!(label(Subject::Math), "数学");
        assert_eq!(label(Subject::English), "英语");
        assert_eq!(label(Subject::Other), "其它");
        assert_eq!(key(Subject::Math), "Math");
    }
}
