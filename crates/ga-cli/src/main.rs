//! # 本地成绩分析仪 · 命令行（设计方案 §六~§八）
//!
//! ```text
//! ga sample  <输出.xlsx> [--shift 分数漂移]     生成演示成绩簿
//! ga analyze <成绩.xlsx> [选项]                分析（文本报告 + 可选 HTML/JSON/SVG/存档）
//! ga curve   <学号> --db <库> [--svg <文件>]    跨考次 T 分数成长曲线
//! ga export-itemstat --db <库> --out <json>    G8 接缝：题目指标导出（题库 ingest）
//! ga template                                  打印列映射模板 JSON
//! ```
//!
//! analyze 选项：
//! - `--spec <模板.json>` 列映射；缺省自动识别写草稿（答案 `?` 占位 → 补齐后 `--spec` 重跑）；
//! - `--html <路径>` **单文件 HTML 报告**（自包含 SVG，零外链，可直接分发）；
//! - `--show-ranking` 输出全班排名（设计方案 §七：必须显式勾选，自动加注记）；
//! - `--mask-ids` 学号脱敏（`2026****17`）；
//! - `--db <库> --date <YYYY-MM-DD>` 存入本地分析库（成长曲线的数据源）；
//! - `--json <路径>` / `--svg <目录>` / `--title` / `--pass/--good/--excellent`。

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use ga_core::descriptive::Thresholds;
use ga_core::spec::ImportSpec;
use ga_core::{AnalysisReport, ObjectiveCol, SubjectiveCol, MIN_RELIABLE_N, PRELIMINARY_N};

fn main() {
    if let Err(e) = run() {
        eprintln!("错误：{e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("sample") => cmd_sample(&args[1..]),
        Some("analyze") => cmd_analyze(&args[1..]),
        Some("curve") => cmd_curve(&args[1..]),
        Some("export-itemstat") => cmd_export_itemstat(&args[1..]),
        Some("template") => {
            println!("{}", template_spec().to_json().map_err(anyhow::Error::msg)?);
            Ok(())
        }
        Some("help") | None => {
            print_usage();
            Ok(())
        }
        Some(other) => {
            print_usage();
            bail!("未知子命令：{other}")
        }
    }
}

fn print_usage() {
    println!(
        "本地成绩分析仪（数据不出本地）\n\
         \n\
         用法：\n\
         ga sample  <输出.xlsx> [--shift 0.05]      生成演示成绩簿（shift=难度漂移，造第二次考试）\n\
         ga analyze <成绩.xlsx> [--spec 模板.json] [--title 标题]\n\
         \x20           [--html 报告.html] [--show-ranking] [--mask-ids]\n\
         \x20           [--db 分析库.db] [--date YYYY-MM-DD]\n\
         \x20           [--json 报告.json] [--svg 目录]\n\
         \x20           [--pass 60] [--good 75] [--excellent 85]\n\
         ga curve   <学号> --db 分析库.db [--svg 曲线.svg]\n\
         ga export-itemstat --db 分析库.db --out itemstat.json\n\
         ga template                                打印列映射模板 JSON\n\
         \n\
         可信度规则：n<{MIN_RELIABLE_N} 的题不给淘汰建议；n<{PRELIMINARY_N} 的区分度标注「初步结果」。"
    );
}

// ───────────────────────────── sample ─────────────────────────────

fn cmd_sample(args: &[String]) -> Result<()> {
    let mut it = args.iter();
    let out = it
        .next()
        .map(PathBuf::from)
        .context("用法：ga sample <输出.xlsx> [--shift 0.05]")?;
    let mut shift = 0.0f32;
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--shift" => {
                shift = it.next().context("--shift 缺参数")?.parse()?;
                if !(-0.5..=0.5).contains(&shift) {
                    bail!("--shift 取值范围 [-0.5, 0.5]");
                }
            }
            other => bail!("未知选项 {other}"),
        }
    }

    let mut book = rust_xlsxwriter::Workbook::new();
    let sheet = book.add_worksheet();
    sheet.set_name("初三(2)班")?;
    sheet.write_string(0, 0, "考号")?;
    sheet.write_string(0, 1, "姓名")?;
    sheet.write_string(0, 2, "班级")?;
    sheet.write_string(0, 3, "总分")?;
    for i in 0..8u16 {
        sheet.write_string(0, 4 + i, format!("T{}", i + 1))?;
    }
    for i in 0..4u16 {
        sheet.write_string(0, 12 + i, format!("Q{}", 9 + i))?;
    }

    let answer_key = ["B", "C", "A", "D", "B", "A", "C", "D"];
    let wrong_opts = ["A", "B", "C", "D"];
    let sub_max = [10.0f32, 8.0, 12.0, 10.0];

    let mut row: u32 = 1;
    for i in 0..40u32 {
        let ability = (1.0 - i as f32 / 40.0 + shift).clamp(0.02, 0.98);
        let wobble = ((i as f32 * 7919.0).sin() * 0.5 + 0.5) * 0.3;
        if i == 37 {
            sheet.write_string(row, 0, "20260041")?;
            sheet.write_string(row, 1, "缺考生甲")?;
            for c in 4..16u16 {
                sheet.write_string(row, c, "缺考")?;
            }
            row += 1;
            continue;
        }
        let code = if i == 5 { "20260004".to_string() } else { format!("2026{:04}", i + 1) };
        sheet.write_string(row, 0, &code)?;
        sheet.write_string(row, 1, format!("学生{:02}", i + 1))?;
        sheet.write_string(row, 2, "初三(2)班")?;

        let mut total = 0.0f32;
        for (c, &key) in answer_key.iter().enumerate() {
            let pick_wrong =
                ((i as f32 * 31.0 + c as f32 * 17.0).sin() * 0.5 + 0.5) < (1.0 - ability) * 0.6;
            if c == 7 && i % 11 == 0 {
                continue; // 演示客观空答（omit）
            }
            let cell = if pick_wrong {
                wrong_opts.iter().copied().find(|o| *o != key).unwrap_or("A")
            } else {
                key
            };
            sheet.write_string(row, 4 + c as u16, cell)?;
            if !pick_wrong {
                total += 1.0;
            }
        }
        for (k, &m) in sub_max.iter().enumerate() {
            let frac = (ability * 0.9 + wobble * 0.2).clamp(0.0, 1.0);
            let v = (m * frac * 10.0).round() / 10.0;
            sheet.write_number(row, 12 + k as u16, v as f64)?;
            total += v;
        }
        sheet.write_number(row, 3, total as f64)?;
        row += 1;
    }
    book.save(&out).with_context(|| format!("写 {} 失败", out.display()))?;
    println!("演示成绩簿已生成：{}", out.display());
    println!("下一步：ga analyze \"{}\"", out.display());
    Ok(())
}

// ───────────────────────────── analyze ─────────────────────────────

struct AnalyzeArgs {
    xlsx: PathBuf,
    spec_path: Option<PathBuf>,
    title: Option<String>,
    th: Thresholds,
    json: Option<PathBuf>,
    svg_dir: Option<PathBuf>,
    html: Option<PathBuf>,
    show_ranking: bool,
    mask_ids: bool,
    db: Option<PathBuf>,
    date: Option<String>,
}

fn parse_analyze_args(args: &[String]) -> Result<AnalyzeArgs> {
    let mut it = args.iter();
    let xlsx = it
        .next()
        .map(PathBuf::from)
        .context("用法：ga analyze <成绩.xlsx> [选项]")?;
    let mut out = AnalyzeArgs {
        xlsx,
        spec_path: None,
        title: None,
        th: Thresholds::default(),
        json: None,
        svg_dir: None,
        html: None,
        show_ranking: false,
        mask_ids: false,
        db: None,
        date: None,
    };
    while let Some(flag) = it.next() {
        let need = |it: &mut std::slice::Iter<String>| it.next().context("选项缺参数").cloned();
        match flag.as_str() {
            "--spec" => out.spec_path = Some(PathBuf::from(need(&mut it)?)),
            "--title" => out.title = Some(need(&mut it)?),
            "--pass" => out.th.pass = need(&mut it)?.parse()?,
            "--good" => out.th.good = need(&mut it)?.parse()?,
            "--excellent" => out.th.excellent = need(&mut it)?.parse()?,
            "--json" => out.json = Some(PathBuf::from(need(&mut it)?)),
            "--svg" => out.svg_dir = Some(PathBuf::from(need(&mut it)?)),
            "--html" => out.html = Some(PathBuf::from(need(&mut it)?)),
            "--show-ranking" => out.show_ranking = true,
            "--mask-ids" => out.mask_ids = true,
            "--db" => out.db = Some(PathBuf::from(need(&mut it)?)),
            "--date" => out.date = Some(need(&mut it)?),
            other => bail!("未知选项 {other}"),
        }
    }
    Ok(out)
}

fn cmd_analyze(args: &[String]) -> Result<()> {
    let a = parse_analyze_args(args)?;
    let title = a
        .title
        .clone()
        .unwrap_or_else(|| a.xlsx.file_stem().unwrap_or_default().to_string_lossy().to_string());

    // ── 列映射：优先 --spec；否则自动识别（草稿落盘，答案补齐后重跑）──
    let (spec, spec_origin) = match &a.spec_path {
        Some(p) => {
            let json = std::fs::read_to_string(p)
                .with_context(|| format!("读列映射 {} 失败", p.display()))?;
            (ImportSpec::from_json(&json).map_err(anyhow::Error::msg)?, p.clone())
        }
        None => {
            let grid = ga_core::import::read_grid_first_sheet(&a.xlsx)?;
            let draft = ga_core::spec::autodetect(&grid).spec;
            let draft_path = a.xlsx.with_extension("grade.json");
            std::fs::write(&draft_path, draft.to_json().map_err(anyhow::Error::msg)?)
                .with_context(|| format!("写草稿 {} 失败", draft_path.display()))?;
            (draft, draft_path)
        }
    };

    if let Err(e) = spec.validate() {
        if a.spec_path.is_none() {
            bail!(
                "自动识别草稿尚未补齐（写在 {}）。\n{e}\n\
                 用文本编辑器打开草稿：把每道客观题的 answer 从 \"?\" 改成正确选项、\
                 核对各题分值与 full_score，然后重跑：\n  \
                 ga analyze \"{}\" --spec \"{}\"",
                spec_origin.display(),
                a.xlsx.display(),
                spec_origin.display()
            );
        }
        bail!("列映射校验失败（{}）：{e}", spec_origin.display());
    }

    let data = ga_core::import::read_exam(&a.xlsx, &spec)?;
    let report = AnalysisReport::build(&data, &title, &a.th)?;

    print!("{}", report.render_text());

    // ── G6：单文件 HTML 报告（隐私选项生效）──
    if let Some(html_path) = &a.html {
        let privacy = ga_core::PrivacyOptions {
            show_ranking: a.show_ranking,
            mask_student_ids: a.mask_ids,
        };
        let html = ga_core::html::render_html(&report, &privacy);
        std::fs::write(html_path, html)
            .with_context(|| format!("写 {} 失败", html_path.display()))?;
        println!(
            "已导出 HTML：{}{}",
            html_path.display(),
            if a.show_ranking { "（含排名，注意分发范围）" } else { "" }
        );
    }

    if let Some(json_path) = &a.json {
        let json = serde_json::to_string_pretty(&report)?;
        std::fs::write(json_path, json)
            .with_context(|| format!("写 {} 失败", json_path.display()))?;
        println!("已导出 JSON：{}", json_path.display());
    }
    if let Some(dir) = &a.svg_dir {
        std::fs::create_dir_all(dir)?;
        let hist = ga_core::svg::histogram_svg(&report.descriptive, report.full_score);
        let scatter = ga_core::svg::scatter_svg(&report.items);
        let p1 = dir.join("histogram.svg");
        let p2 = dir.join("difficulty_discrimination.svg");
        std::fs::write(&p1, hist)?;
        std::fs::write(&p2, scatter)?;
        println!("已导出 SVG：{}、{}", p1.display(), p2.display());
    }

    // ── G7：存入本地分析库（成长曲线的数据源）──
    if let Some(db_path) = &a.db {
        let date = a.date.clone().unwrap_or_else(ga_core::store::today_iso);
        let db_str = db_path.to_string_lossy().to_string();
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        let id = rt.block_on(async {
            let pool = ga_core::store::open_db(&db_str).await?;
            ga_core::store::save_exam(&pool, &report, &data, &date).await
        })?;
        println!("已存入分析库：{}（exam_id={id}，date={date}）", db_path.display());
    }
    Ok(())
}

// ───────────────────────────── curve ─────────────────────────────

/// `ga curve <学号> --db 分析库.db [--svg 曲线.svg]`
fn cmd_curve(args: &[String]) -> Result<()> {
    let mut it = args.iter();
    let code = it.next().context("用法：ga curve <学号> --db <库> [--svg 文件]")?.clone();
    let mut db: Option<PathBuf> = None;
    let mut svg: Option<PathBuf> = None;
    while let Some(flag) = it.next() {
        let need = |it: &mut std::slice::Iter<String>| it.next().context("选项缺参数").cloned();
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(need(&mut it)?)),
            "--svg" => svg = Some(PathBuf::from(need(&mut it)?)),
            other => bail!("未知选项 {other}"),
        }
    }
    let db_path = db.context("必须提供 --db <分析库>")?;
    let db_str = db_path.to_string_lossy().to_string();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let points = rt.block_on(async {
        let pool = ga_core::store::open_db(&db_str).await?;
        ga_core::store::growth_curve(&pool, &code).await
    })?;
    if points.is_empty() {
        println!("学号 {code} 没有任何考次记录");
        return Ok(());
    }
    println!("── {code} 成长曲线（按考试日期）──");
    for p in &points {
        println!(
            "{:<12} {:<12} 总分 {:>6.1}  T {:>6}  PR {:>6}",
            p.exam_name,
            p.date,
            p.total,
            p.t_score.map(|t| format!("{t:.1}")).unwrap_or_else(|| "—".into()),
            p.percentile.map(|t| format!("{t:.1}")).unwrap_or_else(|| "—".into()),
        );
    }
    if let Some(svg_path) = svg {
        let svg = ga_core::svg::growth_curve_svg(&points);
        std::fs::write(&svg_path, svg)
            .with_context(|| format!("写 {} 失败", svg_path.display()))?;
        println!("已导出成长曲线 SVG：{}", svg_path.display());
    }
    Ok(())
}

// ───────────────────────── G8 接缝：itemstat 导出 ─────────────────────────

/// `ga export-itemstat --db 分析库.db --out itemstat.json`
fn cmd_export_itemstat(args: &[String]) -> Result<()> {
    let mut db: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let need = |it: &mut std::slice::Iter<String>| it.next().context("选项缺参数").cloned();
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(need(&mut it)?)),
            "--out" => out = Some(PathBuf::from(need(&mut it)?)),
            other => bail!("未知选项 {other}"),
        }
    }
    let db_path = db.context("必须提供 --db <分析库>")?;
    let out_path = out.unwrap_or_else(|| PathBuf::from("itemstat.json"));
    let db_str = db_path.to_string_lossy().to_string();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let json = rt.block_on(async {
        let pool = ga_core::store::open_db(&db_str).await?;
        ga_core::store::export_itemstat_json(&pool).await
    })?;
    std::fs::write(&out_path, &json)
        .with_context(|| format!("写 {} 失败", out_path.display()))?;
    println!("已导出题目指标（题库 ingest 载荷）：{}", out_path.display());
    Ok(())
}

// ───────────────────────────── template ─────────────────────────────

/// 手写示例模板（8 客观 + 2 主观，分值合计 = full_score）。
fn template_spec() -> ImportSpec {
    ImportSpec {
        header_row: 0,
        col_student_id: 0,
        col_name: Some(1),
        col_class: Some(2),
        col_total: Some(3),
        objective: (0..8)
            .map(|i| ObjectiveCol {
                col: 4 + i,
                label: format!("T{}", i + 1),
                answer: ["B", "C", "A", "D", "B", "A", "C", "D"][i].to_string(),
                score: 1.0,
                options: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            })
            .collect(),
        subjective: vec![
            SubjectiveCol { col: 12, label: "Q9".into(), max_score: 10.0 },
            SubjectiveCol { col: 13, label: "Q10".into(), max_score: 8.0 },
        ],
        missing_tokens: ["-1", "缺考", "缺", "/", "-"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        full_score: 26.0,
    }
}
