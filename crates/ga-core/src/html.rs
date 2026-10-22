//! # G6：单文件 HTML 报告（设计方案 §六 / §七）
//!
//! **自包含**：CSS 内联、图表全部内嵌 SVG（复用 [`crate::svg`]）、**不引任何 CDN**——
//! 老师可以把一个 `.html` 发同事、拷 U 盘、离线打开，不依赖网络也不泄露数据。
//!
//! ## 隐私红线（设计方案 §七，写死在默认值里）
//!
//! - **默认不输出全班排名**：[`PrivacyOptions::show_ranking`] 显式开启才出现排名列，
//!   且报告自动带「含排名」水印注记；
//! - **学号脱敏**：[`PrivacyOptions::mask_student_ids`] 开启后按 `2026****17` 掩码；
//! - 报告页脚固定标注「本地计算 · 数据未上传」。

use crate::report::AnalysisReport;
use crate::sp::Zone;

/// 隐私选项（默认 = 最严格：无排名、不脱敏但也不额外扩散——脱敏由导出者决定）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PrivacyOptions {
    /// 输出全班排名列（设计方案 §七：必须显式勾选；开启后自动加注记）。
    pub show_ranking: bool,
    /// 学号中间位掩码（`2026****17`）。
    pub mask_student_ids: bool,
}

/// 学号掩码：`20260101` → `2026****01`；过短学号保留首字符 + `***`。
pub fn mask_code(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() >= 6 {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("{head}****{tail}")
    } else if chars.len() >= 2 {
        format!("{}***", chars[0])
    } else {
        code.to_string()
    }
}

/// 渲染单文件 HTML 报告。
pub fn render_html(report: &AnalysisReport, privacy: &PrivacyOptions) -> String {
    let d = &report.descriptive;
    let mut s = String::with_capacity(64 * 1024);

    s.push_str("<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"UTF-8\">\n");
    s.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n");
    s.push_str(&format!("<title>成绩分析 · {}</title>\n", esc(&report.title)));
    s.push_str("<style>");
    s.push_str(CSS);
    s.push_str("</style>\n</head>\n<body>\n<div class=\"page\">\n");

    // ── 头部 ──
    s.push_str("<header class=\"hd\"><div>");
    s.push_str(&format!(
        "<h1>成绩分析：{}</h1><p class=\"sub\">满分 {:.0} · 及格线 {:.0}% / 良好 {:.0}% / 优秀 {:.0}%（可配置）</p>",
        esc(&report.title),
        report.full_score,
        report.thresholds.pass,
        report.thresholds.good,
        report.thresholds.excellent
    ));
    s.push_str("</div>");
    s.push_str(&format!(
        "<div class=\"hd-kpis\"><span>应考 <b>{}</b></span><span>实考 <b>{}</b></span><span class=\"red\">缺考 <b>{}</b></span></div></header>",
        report.n_total, report.n_present, report.n_absent
    ));
    if report.n_absent > 0 {
        s.push_str(&format!(
            "<p class=\"note\">缺考名单：{}（不计入统计）</p>",
            esc(&report.absentees.join("；"))
        ));
    }
    if privacy.show_ranking {
        s.push_str("<p class=\"watermark\">⚠ 本报告含全班排名（导出时显式勾选）——请注意分发范围</p>");
    }

    // ── 描述统计 + 直方图 ──
    s.push_str("<section class=\"grid2\">");
    s.push_str("<div class=\"card\"><h2>描述统计</h2><table class=\"kv\">");
    kv(&mut s, "均分 / 中位数", &format!("{:.2} / {:.2}", d.mean, d.median));
    kv(&mut s, "众数", &d.mode.map(|m| format!("{m:.2}")).unwrap_or_else(|| "—".into()));
    kv(&mut s, "最高 / 最低 / 全距", &format!("{:.1} / {:.1} / {:.1}", d.max, d.min, d.range));
    kv(&mut s, "标准差 / CV", &format!("{:.2} / {:.1}%", d.std_dev, d.cv));
    kv(&mut s, "Q1 / Q2 / Q3（IQR）", &format!("{:.1} / {:.1} / {:.1}（{:.1}）", d.q1, d.q2, d.q3, d.iqr));
    let skew_txt = if d.skewness < -0.5 { "高分堆积，卷子偏易" } else if d.skewness > 0.5 { "低分堆积，卷子偏难" } else { "基本对称" };
    kv(&mut s, "偏度（形态）", &format!("{:+.2}（{}）", d.skewness, skew_txt));
    kv(&mut s, "峰度", &format!("{:+.2}", d.kurtosis));
    s.push_str("</table></div>");
    s.push_str(&format!(
        "<div class=\"card\"><h2>分数段分布</h2>{}<p class=\"bands\">{}</p></div>",
        crate::svg::histogram_svg(d, report.full_score),
        esc(
            &d.bands
                .iter()
                .map(|b| format!("{}:{}", b.label, b.count))
                .collect::<Vec<_>>()
                .join("  ")
        )
    ));
    s.push_str("</section>");

    s.push_str(&format!(
        "<p class=\"rates\">及格率 <b class=\"ok\">{:.1}%</b> · 良好率 <b class=\"warn\">{:.1}%</b> · 优秀率 <b class=\"ok\">{:.1}%</b></p>",
        d.pass_rate, d.good_rate, d.excellent_rate
    ));

    // ── 信度 ──
    s.push_str("<section class=\"card\"><h2>信度</h2>");
    match report.reliability.cronbach_alpha {
        Some(a) => {
            let kr = report
                .reliability
                .kr20
                .map(|k| format!(" · KR-20 {k:.3}"))
                .unwrap_or_default();
            s.push_str(&format!(
                "<p>Cronbach α = <b>{a:.3}</b>{kr}（{}）</p>",
                esc(&report.reliability.interpretation)
            ));
        }
        None => s.push_str(&format!(
            "<p>Cronbach α：{}</p>",
            esc(&report.reliability.interpretation)
        )),
    }
    if !report.reliability.note.is_empty() {
        s.push_str(&format!("<p class=\"warn-text\">⚠ {}</p>", esc(&report.reliability.note)));
    }
    s.push_str("</section>");

    // ── 题目质量 ──
    s.push_str("<section class=\"card\"><h2>题目质量（CTT）</h2>");
    s.push_str("<table class=\"tbl\"><thead><tr><th>题号</th><th>P 难度</th><th>D 区分度</th><th>r_pb</th><th>omit</th><th title=\"样本量决定指标可信度\">n</th><th>建议</th></tr></thead><tbody>");
    for it in &report.items {
        let d_str = it.disc_d.map(|v| format!("{v:+.2}")).unwrap_or_else(|| "—".into());
        let pb = it.point_biserial.map(|v| format!("{v:+.2}")).unwrap_or_else(|| "—".into());
        let omit = it.omit_rate.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into());
        let row_cls = if it.negative_disc { " class=\"neg\"" } else { "" };
        let mut advice_txt = it.advice.as_str().to_string();
        if !it.reliable {
            advice_txt.push_str(&format!("（n&lt;{}，仅供参考）", crate::MIN_RELIABLE_N));
        } else if it.preliminary {
            advice_txt.push_str("（初步结果）");
        }
        s.push_str(&format!(
            "<tr{row_cls} title=\"基于 {} 人计算\"><td>{}</td><td>{:.2}</td><td>{d_str}</td><td>{pb}</td><td>{omit}</td><td>{}</td><td>{}</td></tr>",
            it.n_valid, esc(&it.label), it.p_value, it.n_valid, esc(&advice_txt)
        ));
    }
    s.push_str("</tbody></table>");
    let negatives: Vec<&crate::ctt::CttItem> = report.items.iter().filter(|i| i.negative_disc).collect();
    if !negatives.is_empty() {
        s.push_str("<p class=\"warn-text\">⚠⚠ 负区分度（低分组答对比高分组还多）——先查标准答案与题面！：");
        s.push_str(&negatives
            .iter()
            .map(|i| format!("{}（D={:+.2}）", esc(&i.label), i.disc_d.unwrap_or(0.0)))
            .collect::<Vec<_>>()
            .join("、"));
        s.push_str("</p>");
    }
    s.push_str("</section>");

    // ── 难度-区分度散点 ──
    s.push_str("<section class=\"card\"><h2>难度-区分度散点</h2>");
    s.push_str(&crate::svg::scatter_svg(&report.items));
    s.push_str("</section>");

    // ── 干扰项 ──
    let with_findings: Vec<_> = report.distractors.iter().filter(|r| !r.findings.is_empty()).collect();
    if !with_findings.is_empty() {
        s.push_str("<section class=\"card\"><h2>干扰项分析</h2>");
        for r in with_findings {
            s.push_str(&format!("<p><b>{}</b>（n={}，omit {}）</p><ul>", esc(&r.label), r.n_valid, r.omit_count));
            for f in &r.findings {
                s.push_str(&format!("<li>{}</li>", esc(f)));
            }
            s.push_str("</ul>");
        }
        s.push_str("</section>");
    }

    // ── S-P 表 ──
    s.push_str("<section class=\"card\"><h2>S-P 表</h2>");
    s.push_str(&format!("<p>{}</p>", esc(&report.sp.disparity_note)));
    let starred: Vec<&crate::sp::SpStudent> = report.sp.students.iter().filter(|x| x.starred).collect();
    if !starred.is_empty() {
        let names: Vec<String> = starred.iter().map(|x| format!("{}（{:.2}）", esc(&x.code), x.caution)).collect();
        s.push_str(&format!(
            "<p class=\"warn-text\">⚠ 需特别关注（MCI &gt; 0.5）：{}</p>",
            names.join("；")
        ));
    }
    let special: Vec<&crate::sp::SpStudent> = report
        .sp
        .students
        .iter()
        .filter(|x| matches!(x.zone, Zone::APrime | Zone::CPrime))
        .collect();
    if !special.is_empty() {
        s.push_str("<p>最有价值的两类发现（只看总分看不出来的）：</p><ul>");
        for x in &special {
            s.push_str(&format!(
                "<li>{} {}：{:.0} 分（答对率 {:.0}%）——<b>{}</b></li>",
                esc(&x.code), esc(&x.name), x.score, x.rate * 100.0, x.zone.as_str()
            ));
        }
        s.push_str("</ul>");
    }
    s.push_str("</section>");

    // ── 个体分数 ──
    s.push_str("<section class=\"card\"><h2>个体分数</h2>");
    s.push_str("<table class=\"tbl\"><thead><tr><th>学号</th><th>姓名</th><th>原始分</th><th>T 分数</th><th>百分等级 PR</th><th>标准九</th><th>S-P 区</th>");
    if privacy.show_ranking {
        s.push_str("<th>排名</th>");
    }
    s.push_str("</tr></thead><tbody>");
    for st in &report.students {
        let code = if privacy.mask_student_ids { mask_code(&st.code) } else { esc(&st.code) };
        let rank_cell = if privacy.show_ranking {
            // 竞赛排名：1 + 严格高于我的人数（与 standard.rs 的 PR 同口径）
            let rank = 1 + report.students.iter().filter(|o| o.total > st.total).count();
            format!("<td>{rank}</td>")
        } else {
            String::new()
        };
        s.push_str(&format!(
            "<tr><td class=\"mono\">{code}</td><td>{}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{}</td><td>{}</td>{rank_cell}</tr>",
            esc(if st.name.is_empty() { "—" } else { &st.name }),
            st.total,
            st.scores.t,
            st.scores.percentile,
            st.scores.stanine,
            esc(&st.sp_zone)
        ));
    }
    s.push_str("</tbody></table></section>");

    // ── 数据质量 ──
    if !report.issues.is_empty() {
        s.push_str("<section class=\"card\"><h2>数据质量告警</h2><ul>");
        for i in &report.issues {
            s.push_str(&format!("<li>[{}] {}</li>", esc(&i.kind), esc(&i.detail)));
        }
        s.push_str("</ul></section>");
    }

    s.push_str("<footer>本地计算 · 数据未上传 · 分析工具：drafftink 本地成绩分析仪</footer>");
    s.push_str("\n</div>\n</body>\n</html>");
    s
}

fn kv(s: &mut String, k: &str, v: &str) {
    s.push_str(&format!("<tr><td>{}</td><td><b>{}</b></td></tr>", esc(k), esc(v)));
}

/// HTML 转义（表格与文本全部过这里，防成绩内容里出现 <> 破坏结构）。
fn esc(x: &str) -> String {
    x.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 暗色主题内联样式（与桌面端 --hw-* 设计令牌同源，压缩为单行规则）。
const CSS: &str = r#"
:root{--bg:#14161a;--panel:#1c1f26;--panel2:#232733;--bd:#2c3140;--tx:#e6e8ee;--mut:#9aa3b2;--acc:#4c8dff;--ok:#8ce99a;--warn:#ffd166;--bad:#ff5c5c}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--tx);font:14px/1.5 -apple-system,"Segoe UI","Microsoft YaHei","PingFang SC",sans-serif}
.page{max-width:1080px;margin:0 auto;padding:24px}
.hd{display:flex;justify-content:space-between;align-items:flex-end;gap:16px;flex-wrap:wrap;border-bottom:1px solid var(--bd);padding-bottom:12px;margin-bottom:16px}
h1{font-size:22px;margin:0 0 4px}
h2{font-size:15px;margin:0 0 10px}
.sub{color:var(--mut);font-size:13px;margin:0}
.hd-kpis{display:flex;gap:14px;font-size:13px;color:var(--mut)}
.hd-kpis b{color:var(--tx);font-size:18px;margin-left:4px}
.red{color:var(--bad)!important}
.note,.watermark{font-size:12px;color:var(--mut);margin:6px 0}
.watermark{color:var(--warn);border:1px dashed var(--warn);border-radius:8px;padding:6px 10px;display:inline-block}
.grid2{display:grid;grid-template-columns:1fr 1.3fr;gap:16px}
@media(max-width:860px){.grid2{grid-template-columns:1fr}}
.card{background:var(--panel);border:1px solid var(--bd);border-radius:12px;padding:16px 18px;margin-bottom:16px}
.card svg{width:100%;height:auto;display:block}
.kv{width:100%;border-collapse:collapse;font-size:13px}
.kv td{padding:5px 4px;border-bottom:1px solid var(--bd)}
.kv td:last-child{text-align:right}
.kv tr:last-child td{border-bottom:none}
.tbl{width:100%;border-collapse:collapse;font-size:13px}
.tbl th{text-align:left;font-weight:500;font-size:12px;color:var(--mut);background:var(--panel2);padding:8px 10px}
.tbl td{padding:8px 10px;border-bottom:1px solid var(--bd)}
.tbl tr:hover td{background:rgba(76,141,255,.05)}
tr.neg td{color:var(--bad)}
.mono{font-variant-numeric:tabular-nums}
.rates{font-size:14px;margin:10px 4px}
.ok{color:var(--ok)}.warn{color:var(--warn)}.bad{color:var(--bad)}
.warn-text{color:var(--bad);font-size:13px}
.bands{color:var(--mut);font-size:12px;margin:8px 0 0}
ul{margin:6px 0;padding-left:20px}
li{margin:3px 0;font-size:13px}
footer{color:var(--mut);font-size:12px;text-align:center;padding:20px 0;border-top:1px solid var(--bd);margin-top:8px}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptive::Thresholds;
    use crate::import::ExamData;

    fn fixture() -> AnalysisReport {
        let spec = ImportSpecFixture::build();
        AnalysisReport::build(&spec, "演示考试", &Thresholds::default()).unwrap()
    }

    /// 最小 ExamData：3 人 × 3 客观题（含一个负区分度模式的雏形）。
    struct ImportSpecFixture;
    impl ImportSpecFixture {
        fn build() -> ExamData {
            use crate::import::{CellAnswer, ItemKind, ItemMeta, StudentRow};
            use crate::spec::{ImportSpec, ObjectiveCol};
            let spec = ImportSpec {
                header_row: 0,
                col_student_id: 0,
                col_name: None,
                col_class: None,
                col_total: None,
                objective: vec![
                    ObjectiveCol { col: 0, label: "T1".into(), answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] },
                    ObjectiveCol { col: 1, label: "T2".into(), answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] },
                    ObjectiveCol { col: 2, label: "T3".into(), answer: "A".into(), score: 2.0, options: vec!["A".into(), "B".into()] },
                ],
                subjective: vec![],
                missing_tokens: vec!["缺考".into()],
                full_score: 6.0,
            };
            // (T1,T2,T3)：T3 刻意反序 → 负区分度
            let rows = [
                ("s1", ["A", "A", "B"]),
                ("s2", ["A", "A", "B"]),
                ("s3", ["A", "A", "B"]),
                ("s4", ["A", "A", "A"]),
                ("s5", ["B", "A", "A"]),
                ("s6", ["B", "B", "A"]),
            ];
            let students = rows
                .into_iter()
                .map(|(code, obj)| StudentRow {
                    code: code.into(),
                    name: format!("学生{code}"),
                    class: "c".into(),
                    absent: false,
                    answers: obj
                        .iter()
                        .map(|&raw| {
                            let ok = raw == "A";
                            CellAnswer {
                                raw: raw.into(),
                                score: if ok { 2.0 } else { 0.0 },
                                is_correct: Some(ok),
                                omitted: false,
                            }
                        })
                        .collect(),
                    sheet_total: None,
                })
                .collect();
            let items = (0..3)
                .map(|i| ItemMeta {
                    label: format!("T{}", i + 1),
                    kind: ItemKind::Objective {
                        answer: "A".into(),
                        score: 2.0,
                        options: vec!["A".into(), "B".into()],
                    },
                })
                .collect();
            ExamData { spec, items, students, issues: vec![crate::import::ImportIssue {
                kind: "重复学号".into(),
                detail: "测试用告警".into(),
            }] }
        }
    }

    #[test]
    fn html_contains_sections_and_is_self_contained() {
        let report = fixture();
        let html = render_html(&report, &PrivacyOptions::default());
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.ends_with("</html>"));
        // 自包含：无 <link>/<script> 外链、无 CDN（SVG 的 xmlns 是命名空间标识，不是网络引用）
        assert!(!html.contains("<link"), "不得有 <link> 外链");
        assert!(!html.contains("<script"), "不得有 <script> 外链");
        assert!(!html.contains("cdn"), "不得引用 CDN");
        // 关键段
        for seg in ["描述统计", "信度", "题目质量", "干扰项分析", "S-P 表", "个体分数", "数据质量告警", "本地计算 · 数据未上传"] {
            assert!(html.contains(seg), "缺少段：{seg}");
        }
        // 内嵌图表
        assert!(html.contains("<svg"));
        // 负区分度高亮
        assert!(html.contains("负区分度"));
    }

    #[test]
    fn ranking_hidden_by_default_and_mask_works() {
        let report = fixture();
        let default_html = render_html(&report, &PrivacyOptions::default());
        assert!(!default_html.contains("<th>排名</th>"), "默认不输出排名");
        assert!(!default_html.contains("含全班排名"));

        let ranked = render_html(&report, &PrivacyOptions { show_ranking: true, mask_student_ids: false });
        assert!(ranked.contains("<th>排名</th>"));
        assert!(ranked.contains("含全班排名"), "开启排名必须带水印注记");

        let masked = render_html(&report, &PrivacyOptions { show_ranking: false, mask_student_ids: true });
        assert!(!masked.contains(">s1<"), "脱敏后不得出现原始学号");
        assert!(masked.contains(mask_code("s1").as_str()));
    }

    #[test]
    fn mask_code_rules() {
        assert_eq!(mask_code("20260101"), "2026****01");
        assert_eq!(mask_code("123456"), "1234****56");
        assert_eq!(mask_code("abc"), "a***");
        assert_eq!(mask_code("x"), "x");
    }
}
