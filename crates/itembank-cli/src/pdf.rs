//! # PDF 编译（设计方案 §六 落地方式）
//!
//! **两段式**：本程序只产 `.typ`，编译交给 typst。编译入口按方案的优先序：
//!
//! 1. **子进程调用 `typst` CLI**（方案首选：CLI 接口稳定、出错可看 .typ 源排查）；
//! 2. CLI 缺席时**内置库回退**（typst 0.15 库直编，隔离在本模块——架构不依赖它，
//!    装上 CLI 后自动切回子进程）。字体：内嵌 Libertinus（拉丁/数学）+
//!    系统中文字体（fontdb 扫 Windows 字体目录，雅黑/宋体/黑体）。
//!
//! 注意（方案关键坑）：Typst **不支持网络图片**——题目录入的配图必须先落本地。

use std::path::Path;

use anyhow::{Context, Result};

/// 用哪个后端出的 PDF（报告给用户）。
pub enum Backend {
    Cli,
    Library,
}

impl Backend {
    pub fn as_str(&self) -> &'static str {
        match self {
            Backend::Cli => "typst CLI 子进程",
            Backend::Library => "内置 typst 库（未检测到 typst CLI）",
        }
    }
}

/// 把 `.typ` 编译为 PDF。先试 CLI，失败/缺席则库回退。
pub fn compile_pdf(typ_path: &Path, pdf_path: &Path) -> Result<Backend> {
    // ── 1) typst CLI 子进程（方案首选） ──
    match std::process::Command::new("typst")
        .arg("compile")
        .arg(typ_path)
        .arg(pdf_path)
        .output()
    {
        Ok(out) if out.status.success() => return Ok(Backend::Cli),
        Ok(out) => {
            let msg = String::from_utf8_lossy(&out.stderr);
            // CLI 存在但编译失败——如实报错，不静默换后端（.typ 里真有语法错时要看这条）
            if !msg.trim().is_empty() {
                eprintln!("（typst CLI 报错，转内置库重试）\n{msg}");
            }
        }
        Err(e) => {
            eprintln!("（未检测到 typst CLI（{e}），使用内置 typst 库编译）");
        }
    }

    // ── 2) 内置库回退 ──
    let src = std::fs::read_to_string(typ_path)
        .with_context(|| format!("读 {} 失败", typ_path.display()))?;
    let bytes = compile_with_lib(&src).map_err(|e| {
        anyhow::anyhow!("PDF 编译失败：{e}\n.typ 源文件保留在 {}，可手动排查或安装 typst CLI 后重试", typ_path.display())
    })?;
    std::fs::write(pdf_path, bytes)
        .with_context(|| format!("写 {} 失败", pdf_path.display()))?;
    Ok(Backend::Library)
}

/// 内置库编译（typst 0.15：World → compile::<PagedDocument> → typst_pdf）。
fn compile_with_lib(src: &str) -> std::result::Result<Vec<u8>, String> {
    use typst::foundations::{Bytes, Datetime, Duration};
    use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
    use typst::text::{Font, FontBook};
    use typst::utils::LazyHash;
    use typst::{Library, LibraryExt, World};
    use typst::diag::{FileError, FileResult};
    use typst_layout::PagedDocument;

    // ── 字体：内嵌（拉丁/数学）+ 系统中文字体 ──
    let mut fonts: Vec<Font> = Vec::new();
    for data in typst_assets::fonts() {
        if let Some(f) = Font::new(Bytes::new(data.to_vec()), 0) {
            fonts.push(f);
        }
    }
    // fontdb 扫系统字体（Windows: C:\Windows\Fonts，雅黑/宋体/黑体等）
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut sys_fonts: Vec<Font> = Vec::new();
    for face in db.faces() {
        let _ = db.with_face_data(face.id, |data, index| {
            if let Some(f) = Font::new(Bytes::new(data.to_vec()), index) {
                sys_fonts.push(f);
            }
        });
    }
    // 系统中文字体排在前面（模板 font 列表优先命中的就是它们）
    sys_fonts.append(&mut fonts);
    let fonts = sys_fonts;
    if fonts.is_empty() {
        return Err("系统没有可用字体（中文字体缺失则卷面会缺字）".into());
    }

    let book = FontBook::from_fonts(fonts.iter());
    let font_slots: Vec<Option<Font>> = fonts.iter().cloned().map(Some).collect();

    // ── 单文件 World ──
    let vpath = VirtualPath::new("/paper.typ").map_err(|e| e.to_string())?;
    let id = FileId::new(RootedPath::new(VirtualRoot::Project, vpath));
    let source = Source::new(id, src.to_string());

    struct PaperWorld {
        source: Source,
        library: LazyHash<Library>,
        book: LazyHash<FontBook>,
        fonts: Vec<Option<Font>>,
    }

    impl World for PaperWorld {
        fn library(&self) -> &LazyHash<Library> {
            &self.library
        }
        fn book(&self) -> &LazyHash<FontBook> {
            &self.book
        }
        fn main(&self) -> FileId {
            self.source.id()
        }
        fn source(&self, id: FileId) -> FileResult<Source> {
            if id == self.source.id() {
                Ok(self.source.clone())
            } else {
                Err(FileError::NotFound(
                    Path::new("/").to_path_buf(),
                ))
            }
        }
        fn file(&self, _id: FileId) -> FileResult<Bytes> {
            // 单文件试卷：不提供外部文件（配图后续走本地路径时在此扩展）
            Err(FileError::NotFound(Path::new("/").to_path_buf()))
        }
        fn font(&self, index: usize) -> Option<Font> {
            self.fonts.get(index).cloned().flatten()
        }
        fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
            // 固定返回今天（UTC），避免时区库依赖
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs() as i64;
            let days = secs.div_euclid(86400);
            // Hinnant civil-from-days（与 ga-core/store 同款纯整数算法）
            let z = days + 719468;
            let era = if z >= 0 { z } else { z - 146096 } / 146097;
            let doe = z - era * 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let y = yoe + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = if m <= 2 { y + 1 } else { y };
            Datetime::from_ymd(y as i32, m as u8, d as u8)
        }
    }

    let world = PaperWorld {
        source,
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(book),
        fonts: font_slots,
    };

    let warned = typst::compile::<PagedDocument>(&world);
    for w in &warned.warnings {
        eprintln!("typst 警告：{}", w.message);
    }
    let doc = warned.output.map_err(|errs| {
        errs.iter()
            .map(|e| format_diag(e, src))
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let pdf = typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default())
        .map_err(|errs| errs.iter().map(|e| e.message.to_string()).collect::<Vec<_>>().join("\n"))?;
    Ok(pdf)
}

/// 诊断转成「第 N 行: 消息」——typst 的 SourceDiagnostic 不实现 Display。
fn format_diag(e: &typst::diag::SourceDiagnostic, src: &str) -> String {
    use typst::syntax::DiagSpanKind;
    let line = match e.span.get() {
        DiagSpanKind::Range { range, .. } => src[..range.start.min(src.len())].lines().count().max(1),
        _ => 0,
    };
    if line > 0 {
        format!("第 {line} 行: {}", e.message)
    } else {
        e.message.to_string()
    }
}
