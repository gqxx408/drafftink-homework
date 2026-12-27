//! # S3：docx 导出（设计方案 §六：很多学校教务系统、印刷厂只收 Word）
//!
//! 与 typst 排版同构的试卷结构（标题/考生信息/分节/题号/选项/答题空间/参考答案），
//! 输出 .docx。**一期数学以 LaTeX 原文呈现**（docx-rs 不产 OMML 公式）——
//! Word 版给「能改、能交」用；要排版好的数学走 PDF 版（S2）。
//!
//! 字号单位是**半磅**（`size(28)` = 14pt）。中文字体：宋体（east_asia）+ Times New Roman。

use docx_rs::{AlignmentType, BreakType, Docx, Paragraph, Run, RunFonts};

use crate::db::DbItem;
use crate::typst::{format_float, PaperOptions};
use crate::IbResult;

/// 宋体 + Times New Roman 的字体设置。
fn cn_fonts() -> RunFonts {
    RunFonts::new().ascii("Times New Roman").east_asia("宋体")
}

/// 生成试卷 .docx 字节流。
pub fn render_docx(
    items: &[(DbItem, f32, String)],
    total_score: f32,
    opts: &PaperOptions,
) -> IbResult<Vec<u8>> {
    let fonts = cn_fonts();
    let mut doc = Docx::new();

    // 闭包不捕获环境（Fn），无需 mut
    let para = |runs: Vec<Run>, align: Option<AlignmentType>| {
        let mut p = Paragraph::new();
        if let Some(a) = align {
            p = p.align(a);
        }
        for r in runs {
            p = p.add_run(r);
        }
        p
    };

    // ── 标题块 ──
    doc = doc.add_paragraph(para(
        vec![Run::new()
            .add_text(&opts.exam_title)
            .bold()
            .size(32) // 16pt
            .fonts(fonts.clone())],
        Some(AlignmentType::Center),
    ));
    doc = doc.add_paragraph(para(
        vec![Run::new()
            .add_text(format!(
                "{}试卷（满分 {} 分 · 考试时间 {}）",
                opts.subject,
                format_float(total_score),
                opts.duration_text
            ))
            .bold()
            .size(26) // 13pt
            .fonts(fonts.clone())],
        Some(AlignmentType::Center),
    ));

    // ── 考生信息 ──
    doc = doc.add_paragraph(para(
        vec![Run::new()
            .add_text("班级：__________　姓名：__________　学号：__________　得分：________")
            .size(21) // 10.5pt
            .fonts(fonts.clone())],
        None,
    ));

    // ── 分节（顺序与 typst 版一致） ──
    let sections = [
        ("single", "一、选择题"),
        ("multi", "二、多项选择题"),
        ("judge", "三、判断题"),
        ("blank", "四、填空题"),
        ("calc", "五、解答题"),
    ];
    for (qtype, title) in sections {
        let group: Vec<&(DbItem, f32, String)> =
            items.iter().filter(|(it, _, _)| it.qtype == qtype).collect();
        if group.is_empty() {
            continue;
        }
        let points: f32 = group.iter().map(|(_, sc, _)| *sc).sum();
        doc = doc.add_paragraph(para(
            vec![
                Run::new()
                    .add_text(title)
                    .bold()
                    .size(24) // 12pt
                    .fonts(fonts.clone()),
                Run::new()
                    .add_text(format!(
                        "（共 {} 题，每题 {} 分，合计 {:.0} 分）",
                        group.len(),
                        format_float(points / group.len() as f32),
                        points
                    ))
                    .size(19) // 9.5pt
                    .color("555555")
                    .fonts(fonts.clone()),
            ],
            None,
        ));

        for (i, (it, score, _)) in group.iter().enumerate() {
            let stem = strip_math_delims(&it.stem);
            // 题干行
            doc = doc.add_paragraph(para(
                vec![
                    Run::new()
                        .add_text(format!("{}. ", i + 1))
                        .bold()
                        .fonts(fonts.clone()),
                    Run::new()
                        .add_text(stem)
                        .size(21)
                        .fonts(fonts.clone()),
                    Run::new()
                        .add_text(format!("（{:.0} 分）", score))
                        .size(17) // 8.5pt
                        .color("777777")
                        .fonts(fonts.clone()),
                ],
                None,
            ));

            let is_choice = matches!(qtype, "single" | "multi" | "judge");
            if is_choice {
                // 选项：短选项两个一行（全角空格分隔），长选项一行一个
                let long = it.options.iter().any(|o| o.chars().count() > 12);
                let opt_line = |line: String| {
                    para(
                        vec![Run::new()
                            .add_text(line)
                            .size(21)
                            .fonts(fonts.clone())],
                        None,
                    )
                };
                if long {
                    for (k, o) in it.options.iter().enumerate() {
                        doc = doc.add_paragraph(opt_line(format!(
                            "{}. {}",
                            (b'A' + k as u8) as char,
                            strip_math_delims(o)
                        )));
                    }
                } else {
                    let mut k = 0usize;
                    while k < it.options.len() {
                        let mut line = String::new();
                        for (off, o) in it.options.iter().enumerate().skip(k).take(2) {
                            if !line.is_empty() {
                                line.push_str("　　　　");
                            }
                            line.push_str(&format!(
                                "{}. {}",
                                (b'A' + off as u8) as char,
                                strip_math_delims(o)
                            ));
                        }
                        doc = doc.add_paragraph(opt_line(line));
                        k += 2;
                    }
                }
            } else if qtype == "blank" {
                // 填空：stem 通常已含 ＿＿；没有则补一段
                if !it.stem.contains('＿') && !it.stem.contains("__") {
                    doc = doc.add_paragraph(para(
                        vec![Run::new()
                            .add_text("＿＿＿＿＿＿＿＿")
                            .size(21)
                            .fonts(fonts.clone())],
                        None,
                    ));
                }
            } else {
                // 解答：按分值给空行（每 2 分一行，至少 3 行）
                let lines = ((score / 2.0).ceil() as usize).clamp(3, 12);
                for _ in 0..lines {
                    doc = doc.add_paragraph(Paragraph::new());
                }
            }
        }
    }

    // ── 参考答案页 ──
    if opts.with_answers {
        doc = doc.add_paragraph(para(vec![Run::new().add_break(BreakType::Page)], None));
        doc = doc.add_paragraph(para(
            vec![Run::new()
                .add_text("参考答案")
                .bold()
                .size(28) // 14pt
                .fonts(fonts.clone())],
            Some(AlignmentType::Center),
        ));
        for (i, (it, score, _)) in items.iter().enumerate() {
            let mut runs = vec![
                Run::new()
                    .add_text(format!("{}. ", i + 1))
                    .bold()
                    .fonts(fonts.clone()),
                Run::new()
                    .add_text(format!("（{:.0} 分）", score))
                    .size(18) // 9pt
                    .color("777777")
                    .fonts(fonts.clone()),
                Run::new()
                    .add_text(strip_math_delims(&it.answer))
                    .fonts(fonts.clone()),
            ];
            if !it.solution.is_empty() {
                runs.push(
                    Run::new()
                        .add_text(format!("　（解析：{}）", strip_math_delims(&it.solution)))
                        .size(18)
                        .color("555555")
                        .fonts(fonts.clone()),
                );
            }
            doc = doc.add_paragraph(para(runs, None));
        }
    }

    // ── 打包为字节流 ──
    let mut buf = std::io::Cursor::new(Vec::new());
    doc.build()
        .pack(&mut buf)
        .map_err(|e| crate::IbError::Db(format!("docx 打包失败：{e}")))?;
    Ok(buf.into_inner())
}

/// 去掉 `$...$` 定界符（docx 一期：数学以 LaTeX 原文呈现，不产 OMML 公式）。
fn strip_math_delims(s: &str) -> String {
    s.replace('$', "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DbItem;

    fn item(qtype: &str) -> DbItem {
        DbItem {
            id: 1,
            label: "T1".into(),
            subject: "数学".into(),
            qtype: qtype.into(),
            stem: "函数 $f(x) = x^2 - 4x + 3$ 的最小值是？".into(),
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
            examgen_item_id: None,
            examgen_commit: None,
            knowledge: vec![],
            knowledge_paths: vec![],
        }
    }

    #[test]
    fn docx_is_valid_zip_with_content() {
        let items = [
            (item("single"), 2.0, "single".to_string()),
            (item("calc"), 6.0, "calc".to_string()),
        ];
        let bytes = render_docx(
            &items,
            8.0,
            &PaperOptions {
                school: "实验中学".into(),
                exam_title: "阶段测".into(),
                subject: "数学".into(),
                duration_text: "90 分钟".into(),
                with_answers: true,
            },
        )
        .unwrap();
        assert!(bytes.len() > 1000, "docx 应有实质内容：{} bytes", bytes.len());
        assert_eq!(&bytes[..2], b"PK", "docx 是 zip 容器");
    }
}
