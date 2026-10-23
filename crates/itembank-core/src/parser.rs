//! # 题目录入解析（设计方案 §七：格式约定越简单越好）
//!
//! 一段题一块，块首行是 `【】` 标签（题型 / 知识点 / 难度N / 题号）：
//!
//! ```text
//! 【单选】【二次函数】【难度3】【T1】
//! 函数 $f(x) = x^2 - 4x + 3$ 的最小值是？
//! A. -1   B. 0   C. 1   D. 3
//! 答案：A
//! 解析：配方得 $f(x) = (x-2)^2 - 1$，故最小值为 -1。
//! ```
//!
//! - `【单选】` 等 → 题型（单选/多选/填空/解答/计算/阅读/判断）；
//! - `【难度3】` → 主观难度 1..5（冷启动标定）；
//! - 形如 `T1` / `Q16` 的标签 → `label`（**G8 闭环按它对齐 item_stat**）；
//! - 其余标签 → 知识点（可多个，未建档的入库时自动补建）；
//! - 选项支持一行多选项（`A. x   B. y`）或每行一个；
//! - `答案：` / `解析：` 后到下一块之间的内容分别归答案、解析。

use crate::models::{ItemDraft, QType};
use crate::IbResult;

/// 解析产物：题目 + 逐块告警（不静默吞任何可疑输入）。
#[derive(Debug, Default)]
pub struct ParseReport {
    pub items: Vec<ItemDraft>,
    pub warnings: Vec<String>,
}

/// 解析整份录入文本。
pub fn parse_items(text: &str, subject: &str) -> IbResult<ParseReport> {
    let mut report = ParseReport::default();
    // 按块切：新块从「【」开头的行开始；全空的残留块（如开头空行）静默丢弃
    let mut blocks_owned: Vec<String> = Vec::new();
    let mut cur_owned: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with('【')
            && cur_owned.iter().any(|l| !l.trim().is_empty())
        {
            blocks_owned.push(cur_owned.join("\n"));
            cur_owned.clear();
        }
        cur_owned.push(line.to_string());
    }
    if cur_owned.iter().any(|l| !l.trim().is_empty()) {
        blocks_owned.push(cur_owned.join("\n"));
    }

    for (i, block) in blocks_owned.iter().enumerate() {
        match parse_block(block, subject, i + 1) {
            Ok(item) => report.items.push(item),
            Err(w) => report.warnings.push(format!("第 {} 块：{w}", i + 1)),
        }
    }
    Ok(report)
}

/// 解析单块。
fn parse_block(block: &str, subject: &str, idx: usize) -> Result<ItemDraft, String> {
    let mut lines = block.lines().map(|l| l.trim()).filter(|l| !l.is_empty());

    // ── 1) 首行标签 ──
    let first = lines.next().ok_or_else(|| "空块".to_string())?;
    let mut qtype: Option<QType> = None;
    let mut diff_manual: Option<i32> = None;
    let mut knowledge: Vec<String> = Vec::new();
    let mut label = String::new();
    for tag in first
        .split('【')
        .skip(1)
        .filter_map(|t| t.split('】').next())
        .filter(|t| !t.is_empty())
    {
        if let Some(q) = QType::from_tag(tag) {
            qtype = Some(q);
        } else if let Some(rest) = tag.strip_prefix("难度") {
            if let Ok(n) = rest.trim().parse::<i32>() {
                if (1..=5).contains(&n) {
                    diff_manual = Some(n);
                } else {
                    return Err(format!("难度 {n} 超出 1..5"));
                }
            }
        } else if is_label_tag(tag) {
            label = tag.to_string();
        } else {
            knowledge.push(tag.to_string());
        }
    }
    let qtype = qtype.ok_or_else(|| format!("块 {idx}：首行缺题型标签（如【单选】）"))?;

    // ── 2) 题干 / 选项 / 答案 / 解析 四段状态机 ──
    let mut stem_lines: Vec<String> = Vec::new();
    let mut options: Vec<String> = Vec::new();
    let mut answer = String::new();
    let mut solution_lines: Vec<String> = Vec::new();
    #[derive(PartialEq)]
    enum Sec {
        Stem,
        Solution,
    }
    let mut sec = Sec::Stem;

    for line in lines {
        if let Some(rest) = strip_marker(line, "答案") {
            answer = rest.trim().to_string();
            sec = Sec::Stem; // 答案行后可能还有选项行少见；进入「已见答案」状态由 answer 非空体现
            continue;
        }
        if let Some(rest) = strip_marker(line, "解析") {
            solution_lines.push(rest.trim().to_string());
            sec = Sec::Solution;
            continue;
        }
        match sec {
            Sec::Solution => solution_lines.push(line.to_string()),
            Sec::Stem => {
                // 选项行：行内可含多个（A. x   B. y），也可一行一个
                if let Some((new_opts, tail)) = split_options(line) {
                    options.extend(new_opts);
                    if !tail.is_empty() {
                        stem_lines.push(tail);
                    }
                } else if !options.is_empty() {
                    // 选项后的续行 → 并入最后一个选项
                    let last = options.last_mut().expect("checked non-empty");
                    last.push(' ');
                    last.push_str(line);
                } else {
                    stem_lines.push(line.to_string());
                }
            }
        }
    }

    if stem_lines.is_empty() {
        return Err(format!("块 {idx}：题干为空"));
    }
    if answer.is_empty() {
        return Err(format!("块 {}：缺「答案：」行", idx));
    }
    // 选择题必须有选项
    let is_choice = matches!(qtype, QType::Single | QType::Multi | QType::Judge);
    if is_choice && options.is_empty() {
        return Err(format!("块 {idx}：选择题缺选项"));
    }

    Ok(ItemDraft {
        label,
        subject: subject.to_string(),
        qtype,
        stem: stem_lines.join("\n"),
        options,
        answer,
        solution: solution_lines.join("\n"),
        diff_manual,
        knowledge,
        time_sec: 60,
        score: 2.0,
    })
}

/// `答案：`/`解析：` 前缀剥离（全半角冒号都收）。
fn strip_marker<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    for sep in ["：", ":"] {
        if let Some(rest) = line.strip_prefix(&format!("{marker}{sep}")) {
            return Some(rest);
        }
    }
    None
}

/// `T1` / `Q16` / `第3题` 这类题号标签 → label。
fn is_label_tag(tag: &str) -> bool {
    let t = tag.trim();
    let bytes = t.as_bytes();
    (bytes.len() >= 2
        && (bytes[0] == b'T' || bytes[0] == b't' || bytes[0] == b'Q' || bytes[0] == b'q')
        && bytes[1..].iter().all(|b| b.is_ascii_digit()))
        || (t.starts_with("第") && t.ends_with('题'))
}

/// 从一行里拆选项。返回 (选项列表, 行内选项前的题干残留)。
fn split_options(line: &str) -> Option<(Vec<String>, String)> {
    let chars: Vec<char> = line.chars().collect();
    // 找第一个 `X.` / `X．` / `X、` 模式（X = A-H）
    let mut marks: Vec<(usize, char)> = Vec::new(); // (选项字母在 chars 的下标位置，字母)
    let mut i = 0;
    while i + 1 < chars.len() {
        let c = chars[i];
        if c.is_ascii_uppercase() && matches!(c, 'A'..='H') {
            let sep = chars[i + 1];
            if matches!(sep, '.' | '．' | '、') {
                // 前一个字符必须是行首或空白（避免 "1A." 这类误判）
                if i == 0 || chars[i - 1].is_whitespace() {
                    marks.push((i, c));
                    i += 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    if marks.is_empty() {
        return None;
    }
    let tail: String = chars[..marks[0].0].iter().collect();
    let mut opts = Vec::new();
    for (k, (pos, _)) in marks.iter().enumerate() {
        let start = pos + 2;
        let end = marks.get(k + 1).map(|(p, _)| *p).unwrap_or(chars.len());
        let text: String = chars[start..end].iter().collect();
        opts.push(text.trim().to_string());
    }
    Some((opts, tail.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
【单选】【二次函数】【难度3】【T1】
函数 $f(x) = x^2 - 4x + 3$ 的最小值是？
A. -1   B. 0   C. 1   D. 3
答案：A
解析：配方得 $f(x) = (x-2)^2 - 1$，故最小值为 -1。

【填空】【二次函数】【难度2】【T2】
函数 $f(x) = x^2$ 在 $x=3$ 处的导数是＿＿。
答案：6
解析：$f'(x) = 2x$，代入得 6。

【解答】【函数综合】【难度5】
证明：对任意实数 x，$x^2 + 1 > 0$。
答案：$x^2 \\ge 0$，故 $x^2 + 1 \\ge 1 > 0$。
解析：显然。"#;

    #[test]
    fn parses_three_blocks() {
        let r = parse_items(SAMPLE, "数学").unwrap();
        assert!(r.warnings.is_empty(), "告警：{:?}", r.warnings);
        assert_eq!(r.items.len(), 3);

        let t1 = &r.items[0];
        assert_eq!(t1.label, "T1");
        assert_eq!(t1.qtype, QType::Single);
        assert_eq!(t1.diff_manual, Some(3));
        assert_eq!(t1.knowledge, vec!["二次函数".to_string()]);
        assert_eq!(t1.options, vec!["-1", "0", "1", "3"]);
        assert_eq!(t1.answer, "A");
        assert!(t1.stem.contains("最小值"));
        assert!(t1.solution.contains("配方"));

        let t2 = &r.items[1];
        assert_eq!(t2.qtype, QType::Blank);
        assert_eq!(t2.answer, "6");
        assert!(t2.options.is_empty());

        let t3 = &r.items[2];
        assert_eq!(t3.qtype, QType::Calc);
        assert_eq!(t3.label, "", "无题号标签 → label 空");
        assert_eq!(t3.knowledge, vec!["函数综合".to_string()]);
    }

    #[test]
    fn inline_multi_options_and_errors() {
        // 一行多选项拆开；缺答案/缺题型分别告警（无标签文本会粘进上一块，不另起块）
        let text = "【单选】【A】\n以下正确的是？\nA. 对   B. 错\n答案：A\n\n【单选】【B】\n没有答案的题\nA. 1  B. 2\n\n【碎知识点】\n有标签但没题型的块\n答案：A";
        let r = parse_items(text, "语文").unwrap();
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0].options, vec!["对", "错"]);
        assert_eq!(r.warnings.len(), 2, "实际：{:?}", r.warnings);
        assert!(r.warnings[0].contains("答案"));
        assert!(r.warnings[1].contains("题型"));
    }

    #[test]
    fn options_per_line() {
        let text = "【单选】【几何】\n三角形内角和是？\nA. 90 度\nB. 180 度\nC. 270 度\nD. 360 度\n答案：B";
        let r = parse_items(text, "数学").unwrap();
        assert_eq!(r.items[0].options, vec!["90 度", "180 度", "270 度", "360 度"]);
    }
}
