//! # S2：试卷排版 —— 生成 Typst 源（设计方案 §六）
//!
//! 程序只负责**生成 `.typ` 文件**，编译交给 typst（两段式：出错可直接看源文件排查）。
//! 试卷特有的排版需求全部做成模板函数：
//!
//! - **密封线 / 装订线**（左侧竖排，班级/姓名/学号沿线填写）；
//! - 页眉「科目 · 第 X 页 共 Y 页」；
//! - 选择题选项 2 列对齐（长选项自动降 1 列）；
//! - 填空答题空格**按答案字数留空**；
//! - 解答题答题框（虚线框，按分值给空间）；
//! - 可选参考答案页。
//!
//! 数学公式：录入存的是 `$LaTeX$`，Typst 数学方言与 LaTeX 不同——
//! [`latex_math_to_typst`] 覆盖 K12 常用构造（`\frac`/`\sqrt`/`\ge`/`^\circ`…），
//! 未识别的 `\cmd` 原样保留（编译报错会点名，便于补规则）。

use crate::db::DbItem;

/// 排版选项。
#[derive(Debug, Clone)]
pub struct PaperOptions {
    /// 学校名（页眉/密封线头）。
    pub school: String,
    /// 考试名（标题）。
    pub exam_title: String,
    /// 科目。
    pub subject: String,
    /// 考试时长说明（如 "90 分钟"）。
    pub duration_text: String,
    /// 卷末附参考答案。
    pub with_answers: bool,
}

impl Default for PaperOptions {
    fn default() -> Self {
        Self {
            school: String::new(),
            exam_title: "阶段测试".into(),
            subject: String::new(),
            duration_text: "90 分钟".into(),
            with_answers: true,
        }
    }
}

/// 生成完整 `.typ` 源。`items` = (题目, 分值, 分区)。
pub fn render_typst(items: &[(DbItem, f32, String)], total_score: f32, opts: &PaperOptions) -> String {
    let mut s = String::with_capacity(16 * 1024);

    // ── 文档头：字体/页面/页眉 ──
    s.push_str("// 由 ib render 生成——单文件 Typst 源；typst compile 即出 PDF\n");
    s.push_str("#set text(font: (\"Microsoft YaHei\", \"SimSun\", \"Libertinus Serif\", \"Segoe UI\"), size: 11pt)\n");
    s.push_str("#set page(\n  paper: \"a4\",\n  margin: (left: 2.6cm, right: 1.8cm, top: 2.2cm, bottom: 1.8cm),\n  header: context [\n    #set text(size: 9pt, fill: luma(80))\n    #align(right)[");
    s.push_str(&format!(
        "{} · 第 #counter(page).display() 页 共 #counter(page).final().at(0) 页",
        escape_text(&opts.subject)
    ));
    s.push_str("\n    ]\n    #v(-0.6em)#line(length: 100%, stroke: 0.4pt + luma(160))\n  ],\n)\n\n");

    // ── 模板函数：密封线 / 选项网格 / 答题框 ──
    s.push_str(TYPST_FUNCS);

    // ── 密封线（左侧竖排） ──
    s.push_str("#seal-line(\n  [");
    s.push_str(&escape_text(&opts.school));
    s.push_str("],\n)\n\n");

    // ── 标题块 ──
    s.push_str("#align(center)[\n  #text(size: 16pt, weight: \"bold\")[");
    s.push_str(&escape_text(&opts.exam_title));
    s.push_str("]\n  #v(0.1em)\n  #text(size: 13pt, weight: \"bold\")[");
    s.push_str(&escape_text(&opts.subject));
    s.push_str(&format!(
        "试卷]\n  #v(0.2em)\n  #text(size: 9.5pt, fill: luma(60))[满分 {:.0} 分 · 考试时间 {}]\n]\n\n",
        total_score, escape_text(&opts.duration_text)
    ));

    // ── 注意事项 + 考生信息行 ──
    s.push_str("#box(width: 100%, stroke: 0.5pt + luma(120), inset: 6pt)[\n  #text(size: 9.5pt)[\n    *注意事项：*① 答题前将班级、姓名、学号填在密封线内；② 选择题答案填在答题卡或题号前括号内；③ 解答题写出必要过程。\n  ]\n]\n");
    s.push_str("#v(0.6em)#text(size: 10pt)[班级：＿＿＿＿＿＿  姓名：＿＿＿＿＿＿  学号：＿＿＿＿＿＿  得分：＿＿＿＿]\n\n");

    // ── 按题型分节（顺序：选择 → 判断 → 填空 → 解答） ──
    let sections = [
        ("single", "一、选择题", true),
        ("multi", "二、多项选择题", true),
        ("judge", "三、判断题", true),
        ("blank", "四、填空题", false),
        ("calc", "五、解答题", false),
    ];
    let mut sec_no = 0usize;
    for (qtype, title, is_choice) in sections {
        let group: Vec<&(DbItem, f32, String)> =
            items.iter().filter(|(it, _, _)| it.qtype == qtype).collect();
        if group.is_empty() {
            continue;
        }
        sec_no += 1;
        let points: f32 = group.iter().map(|(_, sc, _)| *sc).sum();
        // 标题自动编号（一/二/… 按出现顺序重排，防标题与实际题型错位）
        let title = rewrite_section_title(title, sec_no);
        s.push_str(&format!(
            "== {}\n#text(size: 9.5pt, fill: luma(80))[（共 {} 题，每题 {} 分，合计 {:.0} 分）]\n",
            title,
            group.len(),
            format_float(points / group.len() as f32),
            points
        ));
        if is_choice {
            s.push_str("#v(0.3em)\n");
        }
        for (i, (it, score, _)) in group.iter().enumerate() {
            let n = i + 1;
            let stem = latex_math_to_typst(&it.stem);
            if is_choice {
                s.push_str(&format!(
                    "#question({}, [{}], {:.0})\n",
                    n,
                    stem,
                    score
                ));
                // 选项：短选项 2 列，长选项 1 列
                let long = it.options.iter().any(|o| o.chars().count() > 12);
                let cols = if long || it.options.len() <= 2 { 1 } else { 2 };
                let opts_text: Vec<String> = it
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| {
                        format!(
                            "[{}. {}]",
                            (b'A' + k as u8) as char,
                            latex_math_to_typst(o)
                        )
                    })
                    .collect();
                s.push_str(&format!("#choice-grid({}, ({}))\n", cols, opts_text.join(", ")));
            } else if qtype == "blank" {
                // 填空：按答案字数留空（方案 §六：答题空格按答案字数自动留空）
                let blanks = it.answer.matches('＿').count().max(1);
                let slots = (it.answer.split(&['；', ';'][..]).count()).max(blanks.min(3)).max(1);
                s.push_str(&format!(
                    "#question({}, [{}], {:.0}) #blank-lines({})\n",
                    n,
                    stem,
                    score,
                    slots.min(4)
                ));
            } else {
                // 解答：题干 + 答题框（按分值给空间）
                let height = (2.0 + 0.45 * score).clamp(2.5, 10.0);
                s.push_str(&format!(
                    "#question({}, [{}], {:.0})\n#answer-box({})\n",
                    n,
                    stem,
                    score,
                    format_float(height)
                ));
            }
        }
        s.push('\n');
    }

    // ── 参考答案页 ──
    if opts.with_answers {
        s.push_str("#pagebreak()\n== 参考答案\n#set text(size: 10pt)\n");
        for (i, (it, score, _)) in items.iter().enumerate() {
            let ans = latex_math_to_typst(&it.answer);
            let sol = if it.solution.is_empty() {
                String::new()
            } else {
                format!("  #text(fill: luma(80))[（解析：{}）]", latex_math_to_typst(&it.solution))
            };
            s.push_str(&format!(
                "#text(weight: \"bold\")[{}.]（{:.0} 分）{}{}\n",
                i + 1,
                score,
                ans,
                sol
            ));
        }
    }

    s
}

/// 模板函数（一次写好反复用，方案 §六）。
const TYPST_FUNCS: &str = r##"
// ── 密封线 / 装订线 ──
#let seal-line(school) = {
  place(left + top, dx: -2.05cm, dy: 0cm, box(
    width: 1.9cm,
    height: 24cm,
    stroke: (right: 1pt + black, left: 0.5pt + black),
  )[
    #set text(size: 8.5pt)
    #rotate(-90deg, reflow: true)[
      #align(center + horizon)[
        #school　密封线内请勿答题　班级＿＿＿＿ 姓名＿＿＿＿ 学号＿＿＿＿
      ]
    ]
  ])
}

// ── 题号 + 题干 + 分值角标 ──
#let question(n, body, points) = {
  block(width: 100%, breakable: true, above: 0.8em, below: 0.35em)[
    #text(weight: "bold")[#n.]#h(0.35em)#body#h(0.5em)#text(size: 8.5pt, fill: luma(100))[（#points 分）]
  ]
}

// ── 选项网格：cols=2 时两列对齐（方案 §六：选择题选项对齐） ──
#let choice-grid(cols, opts) = {
  set text(size: 10.5pt)
  let cells = opts.map(o => box(inset: (x: 2pt, y: 0.5pt), o))
  if cols <= 1 {
    for c in cells { block(c) }
  } else {
    columns(cols, gutter: 1.2em, align(left)[
      #for c in cells { c; v(0.25em) }
    ])
  }
}

// ── 填空答题线（每个空一条，长度 3.2cm） ──
#let blank-lines(n) = {
  for _ in range(n) {
    box(width: 3.2cm, height: 1.5em, stroke: (bottom: 0.6pt + black))
    h(0.8em)
  }
  v(0.2em)
}

// ── 解答题答题框（虚线，按分值给空间） ──
#let answer-box(height) = {
  v(0.3em)
  block(
    width: 100%,
    height: height * 1cm,
    stroke: (paint: luma(140), thickness: 0.5pt, dash: "dashed"),
    inset: 4pt,
  )[]
  v(0.4em)
}
"##;

/// 一/二/… 标题按实际节序重排（防标题与题型错位）。
fn rewrite_section_title(original: &str, no: usize) -> String {
    let names = ["一", "二", "三", "四", "五", "六", "七"];
    let name = names.get(no - 1).copied().unwrap_or("附");
    let body = original.split('、').nth(1).unwrap_or(original);
    format!("{name}、{body}")
}

/// 浮点格式化（去尾零：4.0 → "4"）；docx 模块复用。
pub fn format_float(x: f32) -> String {
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}
 

/// Typst 文本转义（`#`/`[`/`]`/`$`/`_`/`\` 会破坏结构）。
pub fn escape_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('#', "\\#")
        .replace('$', "\\$")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace('_', "\\_")
        .replace('<', "\\<")
        .replace('>', "\\>")
}

/// `$...$` 块原样进 Typst 数学，块外文本转义；数学内的 LaTeX 命令做方言转换。
pub fn latex_math_to_typst(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_math = false;
    let mut buf = String::new();
    let mut chars = s.chars();
    for c in chars.by_ref() {
        if c == '$' {
            if in_math {
                out.push_str(&convert_math(&buf));
                out.push('$');
                buf.clear();
                in_math = false;
            } else {
                out.push('$');
                in_math = true;
            }
            continue;
        }
        if in_math {
            buf.push(c);
        } else {
            // 文本段逐字符转义（escape_text 会吞掉后续 math 标记，故手动逐段）
            match c {
                '#' | '[' | ']' | '_' | '<' | '>' => {
                    out.push('\\');
                    out.push(c);
                }
                '\\' => {
                    out.push_str("\\\\");
                }
                '$' => unreachable!("handled above"),
                other => out.push(other),
            }
        }
    }
    if in_math {
        // 未闭合的 $：按文本处理
        out.push_str("\\$");
        out.push_str(&escape_text(&buf));
    }
    out
}

/// 数学段内的 LaTeX → Typst 方言（K12 常用构造）。
fn convert_math(m: &str) -> String {
    let mut s = m.to_string();
    // 结构类命令
    s = replace_braced_cmd(&s, "\\frac", 2, |a, b| format!("({a})/({b})"));
    s = replace_braced_cmd(&s, "\\sqrt", 1, |a, _| format!("sqrt({a})"));
    s = replace_braced_cmd(&s, "\\text", 1, |a, _| format!("\"{a}\""));
    // 函数：Typst 写作 sin(30)（LaTeX 的 \sin 30 需补括号）
    s = convert_math_funcs(&s);
    // 符号类
    let table: &[(&str, &str)] = &[
        ("\\ge", ">="),
        ("\\le", "<="),
        ("\\ne", "!="),
        ("\\neq", "!="),
        ("\\pm", "plus.minus"),
        ("\\mp", "minus.plus"),
        ("\\times", "times"),
        ("\\cdot", "dot"),
        ("\\to", "arrow"),
        ("\\rightarrow", "arrow"),
        ("\\infty", "infinity"),
        ("\\circ", "\"°\""),
        ("\\pi", "pi"),
        ("\\alpha", "alpha"),
        ("\\beta", "beta"),
        ("\\theta", "theta"),
        ("\\angle", "angle"),
        ("\\parallel", "parallel"),
        ("\\perp", "perp"),
        ("\\%", "%"),
        ("\\{", "{"),
        ("\\}", "}"),
        ("\\ ", " "),
        ("\\quad", "quad"),
        ("\\qquad", "wide"),
    ];
    for (from, to) in table {
        s = s.replace(from, to);
    }
    s
}

/// `\sin 30` → `sin(30)`（Typst 的函数必须带括号）。
fn convert_math_funcs(s: &str) -> String {
    const FUNCS: [&str; 8] = ["sin", "cos", "tan", "cot", "log", "ln", "exp", "arc"];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    'outer: while !rest.is_empty() {
        for f in FUNCS {
            let pat = format!("\\{f}");
            if let Some(pos) = rest.find(&pat) {
                // 必须单词边界（\sin 不应命中 \sinx）
                let after = &rest[pos + pat.len()..];
                if let Some(next) = after.chars().next() {
                    if next.is_ascii_alphabetic() {
                        continue;
                    }
                }
                out.push_str(&rest[..pos]);
                let mut tail = &rest[pos + pat.len()..];
                // 跳过空白后取一个数字/简单参数
                let trimmed = tail.trim_start();
                tail = trimmed;
                let arg_len = tail
                    .char_indices()
                    .take_while(|(i, c)| c.is_ascii_digit() || *c == '.' || (*c == '-' && *i == 0))
                    .map(|(i, c)| i + c.len_utf8())
                    .last()
                    .unwrap_or(0);
                if arg_len > 0 {
                    out.push_str(f);
                    out.push('(');
                    out.push_str(&tail[..arg_len]);
                    out.push(')');
                    rest = &tail[arg_len..];
                } else {
                    out.push_str(f);
                    rest = tail;
                }
                continue 'outer;
            }
        }
        // 无函数命令：推进一个字符
        let ch = rest.chars().next().expect("non-empty");
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// `\cmd{a}{b}` → 用 a/b 构造（`\frac{x+1}{2}` → `(x+1)/(2)`）。
fn replace_braced_cmd(
    s: &str,
    cmd: &str,
    n_args: usize,
    build: impl Fn(&str, &str) -> String,
) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(cmd) {
        out.push_str(&rest[..pos]);
        let mut cur = &rest[pos + cmd.len()..];
        let mut args: Vec<String> = Vec::new();
        let mut ok = true;
        for _ in 0..n_args {
            // 允许吃掉空白
            let trimmed = cur.trim_start();
            if !trimmed.starts_with('{') {
                ok = false;
                break;
            }
            let mut depth = 0usize;
            let mut arg = String::new();
            let mut consumed = 0usize;
            for ch in trimmed.chars() {
                consumed += ch.len_utf8();
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                if depth >= 1 && ch != '{' {
                    arg.push(ch);
                }
            }
            if depth != 0 {
                ok = false;
                break;
            }
            args.push(arg);
            cur = &trimmed[consumed..];
        }
        if !ok {
            out.push_str(cmd);
            rest = cur;
            continue;
        }
        out.push_str(&build(&args[0], args.get(1).map(|s| s.as_str()).unwrap_or("")));
        rest = cur;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latex_math_converted() {
        assert_eq!(latex_math_to_typst("$\\frac{1}{2}$"), "$(1)/(2)$");
        assert_eq!(latex_math_to_typst("$\\sqrt{2}$"), "$sqrt(2)$");
        assert_eq!(latex_math_to_typst("$x \\ge 0$"), "$x >= 0$");
        assert_eq!(latex_math_to_typst("$\\sin 30^\\circ$"), "$sin(30)^\"°\"$");
        // 文本段转义，数学原样
        assert_eq!(latex_math_to_typst("设 $x^2$ 的_min"), "设 $x^2$ 的\\_min");
    }

    #[test]
    fn typst_source_has_all_parts() {
        let item = DbItem {
            id: 1,
            label: "T1".into(),
            subject: "数学".into(),
            qtype: "single".into(),
            stem: "$x^2$ 的最小值是？".into(),
            options: vec!["-1".into(), "0".into(), "1".into(), "3".into()],
            answer: "A".into(),
            solution: "配方".into(),
            diff_manual: Some(3),
            p_value: None,
            disc_ctt: None,
            point_biserial: None,
            time_sec: 60,
            score: 2.0,
            use_count: 0,
            last_used_at: None,
            quality: "ok".into(),
            simhash: 0,
            knowledge: vec![],
        };
        let items = [(item, 2.0, "single".to_string())];
        let src = render_typst(&items, 2.0, &PaperOptions::default());
        assert!(src.contains("seal-line"), "必须有密封线");
        assert!(src.contains("choice-grid"), "选择题走选项网格");
        assert!(src.contains("第 #counter(page).display() 页"), "页眉含页码");
        assert!(src.contains("参考答案"));
        assert!(src.contains("$(x)$") || src.contains("$x^2$"), "数学保留");
    }
}
