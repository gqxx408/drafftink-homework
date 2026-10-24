//! # 本地题库 · 命令行（设计方案 §八：先做 CLI 验证算法）
//!
//! ```text
//! ib add   <录入.md> --db <库> --subject 数学    批量入库（SimHash 判重告警）
//! ib search <关键词> --db <库>                  搜题（题干/答案/解析/题号）
//! ib list  --db <库> [--subject 数学]            列题
//! ib compose --db <库> --spec 组卷.json --seed 42 [--title 标题]
//! ib paper <纸卷id> --db <库>                    打印试卷（题面 + 参考答案）
//! ib sync-ctt <itemstat.json> --db <库> [--subject 数学]
//! ib template                                    录入格式与组卷 spec 示例
//! ```
//!
//! 全部计算在本机完成（数据不出本地）；组卷同 seed 可复现，换 seed 出 A/B 卷。

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use itembank_core::{compose, Spec};

mod pdf;

fn main() {
    if let Err(e) = run() {
        eprintln!("错误：{e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    match args.first().map(String::as_str) {
        Some("add") => cmd_add(&rt, &args[1..]),
        Some("search") => cmd_search(&rt, &args[1..]),
        Some("list") => cmd_list(&rt, &args[1..]),
        Some("kp") => cmd_kp(&rt, &args[1..]),
        Some("compose") => cmd_compose(&rt, &args[1..]),
        Some("paper") => cmd_paper(&rt, &args[1..]),
        Some("render") => cmd_render(&rt, &args[1..]),
        Some("compile") => cmd_compile(&args[1..]),
        Some("sync-ctt") => cmd_sync_ctt(&rt, &args[1..]),
        Some("template") => {
            println!("{}", TEMPLATE);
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
        "本地题库 + 自动组卷（数据不出本地）\n\
         \n\
         ib add   <录入.md> --db <库> --subject 数学   批量入库（SimHash 判重告警）\n\
         ib search <关键词> --db <库>                  搜题\n\
         ib list  --db <库> [--subject 数学] [--kp 代数/函数 [--kp-exact]]\n\
                                                 列题（--kp 默认含子树）\n\
         ib kp    --db <库> [--subject 数学]     知识树（题数/均区分度）\n\
         ib compose --db <库> --spec 组卷.json --seed 42 [--title 标题]\n\
         ib paper <纸卷id> --db <库>                   打印试卷\n\
         ib render <纸卷id> --db <库> [--pdf]          排版出 .typ / PDF（S2）\n\
         ib compile <file.typ> [--out <pdf>]          编译手改过的 .typ\n\
         ib sync-ctt <itemstat.json> --db <库> [--subject 数学]   CTT 回写（G8 闭环）\n\
         ib template                                   录入格式与组卷 spec 示例\n\
         \n\
         组卷同 seed 出同卷；换 seed 即 A/B 平行卷。"
    );
}

/// 通用 `--db` 解析。
fn need_db(args: &[String]) -> Result<String> {
    let mut it = args.iter();
    while let Some(f) = it.next() {
        if f == "--db" {
            return it.next().cloned().context("--db 缺参数");
        }
    }
    bail!("必须提供 --db <题库>")
}

/// 取下一个选项值（泛型迭代器：`.iter()` / `.iter().skip(n)` 都能用）。
fn next_arg<'a, I: Iterator<Item = &'a String>>(it: &mut I) -> Result<String> {
    it.next().cloned().context("选项缺参数")
}

// ───────────────────────────── add ─────────────────────────────

fn cmd_add(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let file = args
        .first()
        .context("用法：ib add <录入.md> --db <库> --subject 数学")?;
    let db = need_db(args)?;
    let mut subject = String::from("未命名学科");
    let mut it = args.iter().skip(1);
    while let Some(f) = it.next() {
        if f == "--subject" {
            subject = it.next().context("--subject 缺参数")?.clone();
        }
    }
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("读 {file} 失败"))?;
    let report = itembank_core::parse_items(&text, &subject)?;
    if report.items.is_empty() {
        bail!("没有解析出任何题（格式见 ib template）");
    }

    let out = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        let mut ids = Vec::new();
        let mut dups = Vec::new();
        for draft in &report.items {
            let (id, d) = itembank_core::add_item(&pool, draft).await?;
            ids.push((id, draft.label.clone()));
            dups.extend(d.into_iter().map(|w| (draft.label.clone(), w)));
        }
        Ok::<_, itembank_core::IbError>((ids, dups))
    })?;
    let (ids, dups) = out;

    for w in &report.warnings {
        println!("⚠ 告警：{w}");
    }
    println!("已入库 {} 题：", ids.len());
    for (id, label) in &ids {
        println!("  #{id} {}", if label.is_empty() { "—".to_string() } else { label.clone() });
    }
    if !dups.is_empty() {
        println!("\n⚠ 疑似重复（SimHash 距离 ≤ 3，由你裁决）：");
        for (new_label, w) in &dups {
            println!(
                "  新 {new_label} ↔ 既有 #{} {}（距离 {}）『{}…』",
                w.id, w.label, w.hamming, w.stem_head
            );
        }
    }
    Ok(())
}

// ───────────────────────────── search / list ─────────────────────────────

fn cmd_search(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let kw = args.first().context("用法：ib search <关键词> --db <库>")?;
    let db = need_db(args)?;
    let items = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        itembank_core::search_items(&pool, kw).await
    })?;
    print_items(&items);
    Ok(())
}

fn cmd_list(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let db = need_db(args)?;
    let mut subject: Option<String> = None;
    let mut kp: Option<String> = None;
    let mut kp_exact = false;
    let mut it = args.iter();
    while let Some(f) = it.next() {
        if f == "--subject" {
            subject = Some(it.next().context("--subject 缺参数")?.clone());
        } else if f == "--kp" {
            kp = Some(it.next().context("--kp 缺参数")?.clone());
        } else if f == "--kp-exact" {
            kp_exact = true;
        }
    }
    let filter = kp.clone().map(|path| itembank_core::KpFilter {
        path,
        recursive: !kp_exact,
        subject: subject.clone().unwrap_or_default(),
    });
    let items = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        let subj = match subject {
            Some(s) => Some(s),
            None => itembank_core::first_subject(&pool).await.ok().flatten(),
        };
        itembank_core::list_items(&pool, subj.as_deref(), filter.as_ref()).await
    })?;
    if let Some(p) = kp.as_ref() {
        let scope = if kp_exact { "仅本级" } else { "含子树" };
        println!("知识点 {p}（{scope}）：{} 题", items.len());
    }
    print_items(&items);
    Ok(())
}

/// 打印知识树：缩进 + 子树题数（直接挂靠数）+ 均区分度。
fn cmd_kp(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let db = need_db(args)?;
    let mut subject = String::new();
    let mut it = args.iter();
    while let Some(f) = it.next() {
        if f == "--subject" {
            subject = it.next().context("--subject 缺参数")?.clone();
        }
    }
    let tree = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        let subj = if subject.is_empty() {
            itembank_core::first_subject(&pool).await.ok().flatten()
        } else {
            Some(subject)
        };
        itembank_core::knowledge_tree(&pool, subj.as_deref()).await
    })?;
    if tree.is_empty() {
        println!("（还没有知识点——录入时加【代数/函数/二次函数】这样的层级标签即可自动建树）");
        return Ok(());
    }
    fn walk(node: &itembank_core::KpNode, depth: usize) {
        let indent = "  ".repeat(depth);
        let disc = match node.mean_disc {
            Some(d) => format!(" 均D {d:+.2}"),
            None => String::new(),
        };
        println!(
            "{indent}{} — {} 题（本级 {}）{disc}  [{}]",
            node.name, node.total_count, node.own_count, node.path
        );
        for c in &node.children {
            walk(c, depth + 1);
        }
    }
    for n in &tree {
        walk(n, 0);
    }
    Ok(())
}

fn print_items(items: &[itembank_core::DbItem]) {
    if items.is_empty() {
        println!("（空）");
        return;
    }
    for it in items {
        let head: String = it.stem.chars().take(30).collect();
        let quality = if it.quality == "deprecated" { " ⚠弃用" } else { "" };
        let ctt = match (it.p_value, it.disc_ctt) {
            (Some(p), Some(d)) => format!(" P={p:.2} D={d:+.2}"),
            _ => String::new(),
        };
        println!(
            "#{} [{}] {} {}{}{} 『{}…』",
            it.id, it.qtype, it.label, it.knowledge.join("/"), ctt, quality, head
        );
    }
}

// ───────────────────────────── compose ─────────────────────────────

fn cmd_compose(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let db = need_db(args)?;
    let mut spec_path: Option<PathBuf> = None;
    let mut seed = 42u64;
    let mut title = String::from("组卷");
    let mut it = args.iter();
    while let Some(f) = it.next() {
        match f.as_str() {
            "--spec" => spec_path = Some(PathBuf::from(it.next().context("--spec 缺参数")?)),
            "--seed" => seed = it.next().context("--seed 缺参数")?.parse()?,
            "--title" => title = it.next().context("--title 缺参数")?.clone(),
            "--db" => {
                it.next().context("--db 缺参数")?; // 值在 need_db 已取，这里只吞掉
            }
            other => bail!("未知选项 {other}"),
        }
    }
    let spec_path = spec_path.context("必须提供 --spec <组卷.json>")?;
    let spec: Spec = serde_json::from_str(
        &std::fs::read_to_string(&spec_path).with_context(|| format!("读 {} 失败", spec_path.display()))?,
    )
    .context("组卷 spec 解析失败（结构见 ib template）")?;

    let (outcome, paper_id) = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        let candidates = itembank_core::list_items(&pool, Some(&spec.subject), None).await?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let outcome = compose(&candidates, &spec, seed, now)?;
        // 落库 paper + 曝光记账
        let rows: Vec<(i64, f32, String)> = outcome
            .picks
            .iter()
            .map(|p| (p.id, p.score, p.section.clone()))
            .collect();
        let ids: Vec<i64> = outcome.picks.iter().map(|p| p.id).collect();
        let spec_json = serde_json::to_string(&spec).map_err(|e| itembank_core::IbError::Db(e.to_string()))?;
        let paper_id = itembank_core::save_paper(
            &pool,
            &itembank_core::NewPaper {
                title: &title,
                subject: &spec.subject,
                spec_json: &spec_json,
                seed: seed as i64,
                total_score: outcome.total_score,
                pred_difficulty: Some(outcome.pred_difficulty),
            },
            &rows,
        )
        .await?;
        itembank_core::mark_used(&pool, &ids).await?;
        Ok::<_, itembank_core::IbError>((outcome, paper_id))
    })?;

    println!(
        "✓ 组卷完成：paper_id={paper_id}  题数 {}  总分 {:.1}  预估难度 {:.2}  预估时长 {} 秒  代价 {:.3}",
        outcome.picks.len(),
        outcome.total_score,
        outcome.pred_difficulty,
        outcome.total_time,
        outcome.cost
    );
    for (i, p) in outcome.picks.iter().enumerate() {
        println!(
            "  {}. [{}] {}（{}分 难度{:.2} {}）",
            i + 1,
            p.qtype,
            if p.label.is_empty() { "—".into() } else { p.label.clone() },
            p.score,
            p.difficulty,
            p.knowledge.join("/")
        );
    }
    println!("\n（换 --seed {} 可出 B 平行卷；同 seed 可复现）", seed + 1);
    Ok(())
}

// ───────────────────────────── paper ─────────────────────────────

fn cmd_paper(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let id: i64 = args.first().context("用法：ib paper <纸卷id> --db <库>")?.parse()?;
    let db = need_db(args)?;
    let (paper, items) = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        itembank_core::get_paper(&pool, id).await
    })?;
    println!("═══ {}（{} · 总分 {:.1} · seed {}）═══\n", paper.title, paper.subject, paper.total_score, paper.seed);
    for (i, (it, score, _sec)) in items.iter().enumerate() {
        println!("{}.（{:.0} 分）{}", i + 1, score, it.stem);
        for (k, opt) in it.options.iter().enumerate() {
            println!("   {}. {}", (b'A' + k as u8) as char, opt);
        }
        println!();
    }
    println!("—— 参考答案 ——");
    for (i, (it, _, _)) in items.iter().enumerate() {
        println!("{}. {}  {}", i + 1, it.answer, it.solution.replace('\n', " "));
    }
    Ok(())
}

// ───────────────────────────── render（S2 排版） ─────────────────────────────

/// `ib render <纸卷id> --db <库> [--out-dir 目录] [--pdf] [--docx] [--no-answers]`
/// `           [--school 校名] [--title 考试名] [--subject 科目] [--duration "90 分钟"]`
///
/// 生成 `paper-<id>.typ`（密封线/选项对齐/答题区/页眉页脚全在模板函数里）；
/// `--pdf` 时两段式编译：先 `typst` CLI 子进程，缺席则内置 typst 库回退；
/// `--docx` 时同构输出 Word（学校教务/印刷厂只收 docx——方案 §六「务必额外做」）。
fn cmd_render(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let id: i64 = args.first().context("用法：ib render <纸卷id> --db <库> [--pdf]")?.parse()?;
    let db = need_db(args)?;
    let mut out_dir = PathBuf::from(".");
    let mut want_pdf = false;
    let mut want_docx = false;
    let mut opts = itembank_core::PaperOptions::default();
    let mut it = args.iter().skip(1);
    while let Some(f) = it.next() {
        match f.as_str() {
            "--db" => {
                it.next().context("--db 缺参数")?;
            }
            "--out-dir" => out_dir = PathBuf::from(next_arg(&mut it)?),
            "--pdf" => want_pdf = true,
            "--docx" => want_docx = true,
            "--no-answers" => opts.with_answers = false,
            "--school" => opts.school = next_arg(&mut it)?,
            "--title" => opts.exam_title = next_arg(&mut it)?,
            "--subject" => opts.subject = next_arg(&mut it)?,
            "--duration" => opts.duration_text = next_arg(&mut it)?,
            other => bail!("未知选项 {other}"),
        }
    }

    let (paper, items) = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        itembank_core::get_paper(&pool, id).await
    })?;
    if opts.exam_title == "阶段测试" {
        opts.exam_title = paper.title.clone();
    }
    if opts.subject.is_empty() {
        opts.subject = paper.subject.clone();
    }

    let rows: Vec<(itembank_core::DbItem, f32, String)> = items;
    let src = itembank_core::render_typst(&rows, paper.total_score, &opts);

    std::fs::create_dir_all(&out_dir).ok();
    let typ_path = out_dir.join(format!("paper-{id}.typ"));
    std::fs::write(&typ_path, &src).with_context(|| format!("写 {} 失败", typ_path.display()))?;
    println!("已生成 Typst 源：{}", typ_path.display());

    if want_pdf {
        let pdf_path = out_dir.join(format!("paper-{id}.pdf"));
        let backend = pdf::compile_pdf(&typ_path, &pdf_path)?;
        println!("✓ 已出 PDF：{}（编译后端：{}）", pdf_path.display(), backend.as_str());
    } else if !want_docx {
        println!("（加 --pdf 即出 PDF；或安装 typst CLI 后自行 `typst compile {}`）", typ_path.display());
    }

    if want_docx {
        let (paper, items) = rt.block_on(async {
            let pool = itembank_core::open_db(&db).await?;
            itembank_core::get_paper(&pool, id).await
        })?;
        let docx_bytes = itembank_core::render_docx(&items, paper.total_score, &opts)?;
        let docx_path = out_dir.join(format!("paper-{id}.docx"));
        std::fs::write(&docx_path, docx_bytes)
            .with_context(|| format!("写 {} 失败", docx_path.display()))?;
        println!("✓ 已出 Word：{}（数学为 LaTeX 原文，排版数学见 PDF 版）", docx_path.display());
    }
    Ok(())
}

// ───────────────────────────── compile（手改 .typ 后再编译） ─────────────────────────────

/// `ib compile <file.typ> [--out <pdf>]`——直接编译一个 .typ 源。
///
/// 方案 §六：出错时能直接看 .typ 源文件排查。这个命令让「改源 → 重编译」
/// 不必重跑组卷，也不用重建二进制。
fn cmd_compile(args: &[String]) -> Result<()> {
    let typ_path = PathBuf::from(
        args.first()
            .context("用法：ib compile <file.typ> [--out <pdf>]")?,
    );
    let mut out = typ_path.with_extension("pdf");
    let mut it = args.iter().skip(1);
    while let Some(f) = it.next() {
        match f.as_str() {
            "--out" => out = PathBuf::from(next_arg(&mut it)?),
            other => bail!("未知选项 {other}"),
        }
    }
    let backend = pdf::compile_pdf(&typ_path, &out)?;
    println!("✓ 已出 PDF：{}（编译后端：{}）", out.display(), backend.as_str());
    Ok(())
}

// ───────────────────────────── sync-ctt ─────────────────────────────

fn cmd_sync_ctt(rt: &tokio::runtime::Runtime, args: &[String]) -> Result<()> {
    let file = args.first().context("用法：ib sync-ctt <itemstat.json> --db <库> [--subject 数学]")?;
    let db = need_db(args)?;
    let mut subject: Option<String> = None;
    let mut it = args.iter().skip(1);
    while let Some(f) = it.next() {
        if f == "--subject" {
            subject = Some(it.next().context("--subject 缺参数")?.clone());
        }
    }
    let payload = itembank_core::parse_payload(
        &std::fs::read_to_string(file).with_context(|| format!("读 {file} 失败"))?,
    )?;
    let out = rt.block_on(async {
        let pool = itembank_core::open_db(&db).await?;
        itembank_core::apply_itemstat(&pool, &payload, subject.as_deref()).await
    })?;

    println!("✓ CTT 回写完成：更新 {} 题", out.updated);
    if !out.deprecated.is_empty() {
        println!("⚠⚠ 负区分度已冻结（quality=deprecated）：{}", out.deprecated.join("、"));
    }
    if !out.rewrite_hints.is_empty() {
        println!("改写提示：");
        for h in &out.rewrite_hints {
            println!("  · {h}");
        }
    }
    if !out.skipped_small_n.is_empty() {
        println!("小样本（n<30）未回写：{}", out.skipped_small_n.join("、"));
    }
    if !out.ambiguous.is_empty() {
        println!("⚠ 一对多匹配（请人工核对）：{}", out.ambiguous.join("；"));
    }
    if !out.unmatched.is_empty() {
        println!("未匹配到题：{}", out.unmatched.join("、"));
    }
    Ok(())
}

// ───────────────────────────── template ─────────────────────────────

const TEMPLATE: &str = r#"
━━━ 录入格式（一段题一块，ib add 你的.md --db itembank.db --subject 数学）━━━

【单选】【二次函数】【难度3】【T1】
函数 $f(x) = x^2 - 4x + 3$ 的最小值是？
A. -1   B. 0   C. 1   D. 3
答案：A
解析：配方得 $f(x) = (x-2)^2 - 1$，故最小值为 -1。

【填空】【二次函数】【难度2】【T2】
函数 $f(x) = x^2$ 在 $x=3$ 处的导数是＿＿。
答案：6
解析：$f'(x) = 2x$，代入得 6。

  标签说明：【单选】题型（单选/多选/填空/解答/计算/阅读/判断）
            【难度N】主观难度 1..5（冷启动标定）
            【T1】题号（G8 闭环按它对齐分析仪的 item_stat）
            其余【】都是知识点；知识点支持 A/B/C 层级路径：
            【代数/函数/二次函数】会自动建三级树（未建档自动补建）
  SimHash 自动判重：换数字的同题会告警，由你裁决。

━━━ 组卷 spec（ib compose --db itembank.db --spec spec.json --seed 42）━━━

{
  "subject": "数学",
  "total_score": 12.0,
  "type_quota": [
    { "qtype": "single", "count": 4, "score_per": 2.0 },
    { "qtype": "calc",   "count": 2, "score_per": 2.0 }
  ],
  "knowledge_weights": [["二次函数", 4.0]],
  "target_difficulty": 0.5,
  "target_time": 240,
  "exclude_recent_days": 30,
  "must_include": ["T1"],
  "max_per_knowledge": 3
}

  同 seed 出同卷（可复现）；换 seed = A/B 平行卷。
  曝光控制：用得越多、越近期用过代价越高，好题不会被用烂。

━━━ S4 知识树与筛选 ━━━

  ib kp --db itembank.db                         知识树（子树题数/均区分度）
  ib list --kp 代数/函数 --db itembank.db        按知识点选题（默认含子树）
  ib list --kp 代数/函数 --kp-exact --db …       仅本级

  组卷 spec 的 knowledge_weights 支持路径前缀：["代数/函数", 4.0] 会统计
  「代数/函数」整棵子树的分值（也兼容旧扁平裸名）。

━━━ G8 闭环（成绩分析仪 → 题库）━━━

  ga export-itemstat --db 分析库.db --out itemstat.json
  ib sync-ctt itemstat.json --db itembank.db --subject 数学

  负区分度题自动 quality=deprecated（复核答案前先冻结）；
  无效干扰项自动生成改写提示清单；n<30 的指标不回写（可信度门槛）。

━━━ S2 排版出卷（ib render）━━━

  ib render 1 --db itembank.db --pdf --school "实验中学" --title "阶段测" --subject 数学

  产出 paper-1.typ（可手工改）与 paper-1.pdf（密封线/选项对齐/答题框/页眉页码）。
  编译优先用 typst CLI 子进程；没装 CLI 时自动用内置 typst 库。
  手改完 .typ 再编译：ib compile paper-1.typ
  注意：Typst 不支持网络图片——题目配图必须先落到本地再引用。
"#;
