//! 成绩单 ODS（OpenDocument Spreadsheet，ISO/IEC 26300）导出。
//!
//! 为什么要在 xlsx 之外再加一条导出链：成绩单是十年保存周期的 L3 核心档案，
//! xlsx 的长期可读性绑在单一厂商的实现上；ODS 是 OASIS 开放标准，
//! LibreOffice / Excel / Google Sheets 都能原生打开，归档成本近乎为零。
//!
//! 本模块只负责「把已经整理好的表格变成字节」，不碰数据库、不弹对话框：
//! - 权限校验、数据读取、另存为对话框都留在 `main.rs`，与 xlsx 路径同构；
//! - 输入是纯数据结构，因此可以在没有 Tauri 运行时的情况下单测。
//!
//! 包结构（ODF 1.2 的最小可用集合）：
//! ```text
//! mimetype                 首条目、STORED、内容恰好是 ODS 的 MIME 字符串
//! META-INF/manifest.xml    包内各部件的媒体类型声明
//! meta.xml                 导出时间 / 格式版本等归档元信息（故意不写教师身份）
//! styles.xml               极简默认样式
//! content.xml              成绩 sheet + 自描述的「导出说明」sheet
//! ```

use std::fmt::Write as _;
use std::io::Write as _;

use zip::write::{SimpleFileOptions, ZipWriter};
use zip::CompressionMethod;

/// ODS 包的 MIME 字符串。必须是 zip 第一个条目、不压缩、无额外字段。
pub const ODS_MIME: &str = "application/vnd.oasis.opendocument.spreadsheet";

/// 归档元信息。十年后光看数据本身猜不出列含义，所以把说明一并写进文件。
pub struct ArchiveMeta<'a> {
    /// RFC 3339 时间戳（由调用方用本地时间生成）。
    pub exported_at: &'a str,
    /// 班级名，仅用于说明 sheet，不做文件名（文件名清理由调用方负责）。
    pub class_name: &'a str,
    /// 导出格式版本，将来列语义变了可以据此分流解析。
    pub schema: &'a str,
}

/// 一张 sheet。`headers` 恒为字符串；`rows` 中从第 `numeric_from` 列起，
/// 能解析成有限浮点数的文本会写成 ODS 数值单元格（保留原文显示）。
#[derive(Clone, Copy)]
pub struct Sheet<'a> {
    pub name: &'a str,
    pub headers: &'a [String],
    pub rows: &'a [Vec<String>],
    /// `usize::MAX` 表示整表都按字符串写（说明 sheet 用）。
    pub numeric_from: usize,
}

/// XML 1.0 文本/属性转义。
///
/// 除了五个预定义实体，还剔除 XML 1.0 不允许的控制字符：姓名/作业标题来自
/// 用户输入，一个 `\u{0}` 就能让整份十年档案打不开，代价却是静默丢一个不可见字符。
fn push_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\u{00}'..='\u{08}' | '\u{0B}' | '\u{0C}' | '\u{0E}'..='\u{1F}' => {}
            _ => out.push(ch),
        }
    }
}

/// 写一个单元格。空值写成空 cell（与 xlsx 导出的空白格一致，不发明 "—"）。
fn push_cell(out: &mut String, value: &str, try_number: bool) {
    if value.is_empty() {
        out.push_str("<table:table-cell/>");
        return;
    }
    let as_number = try_number
        && value.parse::<f64>().map(|v| v.is_finite()).unwrap_or(false);
    out.push_str("<table:table-cell");
    if as_number {
        // 数值单元格：office:value 给机器读，<text:p> 保留老师看到的原文。
        // 这样「85」既能被 Excel/LibreOffice 直接求和，又不会在转档时丢显示口径。
        out.push_str(" office:value-type=\"float\" office:value=\"");
        push_escaped(out, value);
        out.push('"');
    } else {
        out.push_str(" office:value-type=\"string\"");
    }
    out.push_str("><text:p>");
    push_escaped(out, value);
    out.push_str("</text:p></table:table-cell>");
}

/// 写一行；不足 `col_count` 的尾部用空 cell 补齐，保证各行列数一致。
fn push_row(out: &mut String, cells: &[String], col_count: usize, numeric_from: usize) {
    out.push_str("<table:table-row>");
    for i in 0..col_count {
        let value = cells.get(i).map(String::as_str).unwrap_or("");
        push_cell(out, value, i >= numeric_from);
    }
    out.push_str("</table:table-row>");
}

/// 列宽（cm）：与 xlsx 导出同口径——学号/姓名固定，作业列按表头长度给足。
/// 之前所有列共用一个无样式 `<table:table-column>`（默认宽），
/// 老师打开就是「2026-12-17 期P58-60」被截断、相邻列黏在一起。
fn column_width_cm(header: &str, ci: usize) -> f32 {
    match ci {
        0 | 1 => 1.4,
        _ => {
            let visual: f32 = header
                .chars()
                .map(|c| if c.is_ascii() { 1.0 } else { 2.0 })
                .sum();
            (visual * 0.09 + 0.5).clamp(2.0, 8.0)
        }
    }
}

/// 样式名按宽度去重（同宽复用一个 automatic-style）。
fn col_style_name(width_cm: f32) -> String {
    format!("col{}", (width_cm * 100.0).round() as u32)
}

fn push_sheet(out: &mut String, sheet: &Sheet<'_>, col_count: usize) {
    out.push_str("<table:table table:name=\"");
    push_escaped(out, sheet.name);
    out.push_str("\">");
    // 每列单独写并引用自己的宽度样式；不能用 number-columns-repeated
    // 把不同宽度的列合并成一条——那正是之前内容被截断的根因。
    for ci in 0..col_count {
        let header = sheet.headers.get(ci).map(String::as_str).unwrap_or("");
        let width = column_width_cm(header, ci);
        let style = col_style_name(width);
        let _ = write!(
            out,
            "<table:table-column table:style-name=\"{style}\"/>"
        );
    }
    push_row(out, sheet.headers, col_count, usize::MAX);
    for row in sheet.rows {
        push_row(out, row, col_count, sheet.numeric_from);
    }
    out.push_str("</table:table>");
}

fn sheet_col_count(sheet: &Sheet<'_>) -> usize {
    sheet
        .headers
        .len()
        .max(sheet.rows.iter().map(Vec::len).max().unwrap_or(0))
}

fn build_content(sheets: &[Sheet<'_>]) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<office:document-content");
    out.push_str(" xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"");
    out.push_str(" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\"");
    out.push_str(" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"");
    // 列宽样式要用 style:/fo: 命名空间，之前自动样式是空的所以没声明。
    out.push_str(" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\"");
    out.push_str(" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"");
    out.push_str(" office:version=\"1.2\">");

    // 先收集所有 sheet 用到的列宽（按样式名去重），再写 automatic-styles。
    let mut widths: Vec<(String, f32)> = Vec::new();
    for sheet in sheets {
        let count = sheet_col_count(sheet);
        for ci in 0..count {
            let header = sheet.headers.get(ci).map(String::as_str).unwrap_or("");
            let w = column_width_cm(header, ci);
            let name = col_style_name(w);
            if !widths.iter().any(|(n, _)| n == &name) {
                widths.push((name, w));
            }
        }
    }
    out.push_str("<office:automatic-styles>");
    for (name, w) in &widths {
        let _ = write!(
            out,
            "<style:style style:name=\"{name}\" style:family=\"table-column\">\
             <style:table-column-properties fo:break-before=\"auto\" style:column-width=\"{w:.2}cm\"/>\
             </style:style>"
        );
    }
    out.push_str("</office:automatic-styles>");

    out.push_str("<office:body><office:spreadsheet>");
    for sheet in sheets {
        push_sheet(&mut out, sheet, sheet_col_count(sheet));
    }
    out.push_str("</office:spreadsheet></office:body></office:document-content>");
    out
}

fn build_meta(meta: &ArchiveMeta<'_>) -> String {
    let mut out = String::with_capacity(1024);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<office:document-meta");
    out.push_str(" xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"");
    out.push_str(" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\"");
    out.push_str(" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"");
    out.push_str(" office:version=\"1.2\"><office:meta>");
    out.push_str("<meta:generator>drafftink grades ODS exporter</meta:generator>");
    out.push_str("<dc:date>");
    push_escaped(&mut out, meta.exported_at);
    out.push_str("</dc:date>");
    // 不写 dc:creator：档案里不额外嵌入教师身份，敏感信息只保留学生成绩矩阵本身。
    out.push_str("<meta:user-defined meta:name=\"grades-schema\">");
    push_escaped(&mut out, meta.schema);
    out.push_str("</meta:user-defined>");
    out.push_str("</office:meta></office:document-meta>");
    out
}

const MANIFEST_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">\
<manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.2\" manifest:media-type=\"application/vnd.oasis.opendocument.spreadsheet\"/>\
<manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>\
<manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>\
</manifest:manifest>";

const STYLES_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" office:version=\"1.2\">\
<office:styles><style:default-style style:family=\"table-cell\">\
<style:table-cell-properties fo:wrap-option=\"wrap\"/>\
</style:default-style></office:styles></office:document-styles>";

/// 构造一份自描述的 ODS 归档：成绩 sheet + 「导出说明」sheet。
///
/// 输入约定：`grade.headers[0..2]` 是学号/姓名，`grade.rows` 每行一名学生，
/// 第 3 列起为各次作业；无成绩且状态为「已交」的格子传空串。
pub fn build_grades_ods(grade: &Sheet<'_>, meta: &ArchiveMeta<'_>) -> Result<Vec<u8>, String> {
    let note_headers = vec!["项目".to_string(), "说明".to_string()];
    let note_rows = vec![
        vec!["导出时间".to_string(), meta.exported_at.to_string()],
        vec!["班级".to_string(), meta.class_name.to_string()],
        vec!["格式版本".to_string(), meta.schema.to_string()],
        vec![
            "列含义".to_string(),
            "行=学生；第 1 列学号，第 2 列姓名，其后每列一次作业（列头为「日期 作业标题」）".to_string(),
        ],
        vec![
            "空格子".to_string(),
            "该生该次作业无成绩且状态为「已交」；未交/补交/免做等按数据库状态原文写入".to_string(),
        ],
        vec![
            "数据级别".to_string(),
            "L3 敏感：含学生姓名、学号与成绩，请按校内敏感数据规范保存与销毁".to_string(),
        ],
        vec![
            "开放标准".to_string(),
            "ODF 1.2 / ISO/IEC 26300，可用 LibreOffice、Excel、Google Sheets 打开".to_string(),
        ],
    ];
    let note = Sheet {
        name: "导出说明",
        headers: &note_headers,
        rows: &note_rows,
        numeric_from: usize::MAX,
    };

    let content = build_content(&[*grade, note]);
    let meta_xml = build_meta(meta);

    let mut out = Vec::with_capacity(content.len() + 2048);
    {
        let mut zip = ZipWriter::new(std::io::Cursor::new(&mut out));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        // ODF 规范硬约束：mimetype 必须是第一个条目且不压缩，否则很多阅读器
        // 会拒绝把它当 ODS，只能当普通 zip 处理。
        zip.start_file("mimetype", stored)
            .map_err(|e| format!("生成 ODS 失败（mimetype）：{e}"))?;
        zip.write_all(ODS_MIME.as_bytes())
            .map_err(|e| format!("生成 ODS 失败（mimetype 写入）：{e}"))?;

        for (name, body) in [
            ("META-INF/manifest.xml", MANIFEST_XML),
            ("meta.xml", meta_xml.as_str()),
            ("styles.xml", STYLES_XML),
            ("content.xml", content.as_str()),
        ] {
            zip.start_file(name, deflated)
                .map_err(|e| format!("生成 ODS 失败（{name}）：{e}"))?;
            zip.write_all(body.as_bytes())
                .map_err(|e| format!("生成 ODS 失败（{name} 写入）：{e}"))?;
        }
        zip.finish()
            .map_err(|e| format!("生成 ODS 失败（收尾）：{e}"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn sample() -> (Vec<u8>, Vec<String>, Vec<Vec<String>>) {
        let headers = vec![
            "学号".to_string(),
            "姓名".to_string(),
            "2026-10-01 <第一次&作业>".to_string(),
            "2026-10-08 \"月考\"".to_string(),
        ];
        let rows = vec![
            vec!["20260101".to_string(), "张三".to_string(), "85".to_string(), "优".to_string()],
            vec!["20260102".to_string(), "李\"四'&".to_string(), "未交".to_string(), String::new()],
        ];
        let meta = ArchiveMeta {
            exported_at: "2026-12-09T21:46:53+08:00",
            class_name: "高三(1)班",
            schema: "grades-v1",
        };
        let sheet = Sheet {
            name: "成绩单",
            headers: &headers,
            rows: &rows,
            numeric_from: 2,
        };
        (build_grades_ods(&sheet, &meta).unwrap(), headers, rows)
    }

    #[test]
    fn ods_package_layout_is_valid() {
        let (bytes, _, _) = sample();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), 5);
        // 第一条目必须是 mimetype 且不压缩。
        let first = archive.by_index(0).unwrap();
        assert_eq!(first.name(), "mimetype");
        assert_eq!(first.compression(), CompressionMethod::Stored);
        let mut mime = String::new();
        first.take(128).read_to_string(&mut mime).unwrap();
        assert_eq!(mime, ODS_MIME);
        for name in ["META-INF/manifest.xml", "meta.xml", "styles.xml", "content.xml"] {
            assert!(archive.by_name(name).is_ok(), "缺少包内条目 {name}");
        }
    }

    #[test]
    fn content_escapes_xml_and_types_scores() {
        let (bytes, _, _) = sample();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut content = String::new();
        archive.by_name("content.xml").unwrap().read_to_string(&mut content).unwrap();
        // 用户输入里的 & < > " ' 全部转义，不会出现裸 <第一次&作业>。
        assert!(content.contains("&lt;第一次&amp;作业&gt;"));
        assert!(content.contains("李&quot;四&apos;&amp;"));
        assert!(!content.contains("<第一次&作业>"));
        // 成绩 85 是数值单元格，「优」和「未交」是字符串，空格子不带 value-type。
        assert!(content.contains("office:value-type=\"float\" office:value=\"85\""));
        assert!(content.contains("office:value-type=\"string\"><text:p>优</text:p>"));
        assert!(content.contains("office:value-type=\"string\"><text:p>未交</text:p>"));
        // 自描述 sheet 存在，且包含 L3 提示。
        assert!(content.contains("table:name=\"导出说明\""));
        assert!(content.contains("L3 敏感"));
    }

    #[test]
    fn columns_have_explicit_width_styles() {
        let (bytes, _, _) = sample();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut content = String::new();
        archive.by_name("content.xml").unwrap().read_to_string(&mut content).unwrap();
        // 自动样式里必须有 table-column 宽度定义；每列引用自己的样式，
        // 不能再用 number-columns-repeated 把所有列压成同一默认宽（会截断长表头）。
        assert!(content.contains("style:family=\"table-column\">"), "缺少列宽样式");
        assert!(content.contains("style:column-width="), "缺少列宽值");
        assert!(content.contains("table:style-name=\"col"), "列未引用宽度样式");
        assert!(!content.contains("number-columns-repeated"), "不应再用统一默认宽");
    }

    #[test]
    fn meta_has_timestamp_without_teacher_identity() {
        let (bytes, _, _) = sample();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut meta = String::new();
        archive.by_name("meta.xml").unwrap().read_to_string(&mut meta).unwrap();
        assert!(meta.contains("2026-12-09T21:46:53+08:00"));
        assert!(meta.contains("grades-schema"));
        assert!(!meta.contains("dc:creator"));
    }

    #[test]
    fn invalid_xml_control_chars_are_dropped() {
        let mut out = String::new();
        push_escaped(&mut out, "a\u{0}b\u{1F}c\td");
        // 制表符是 XML 1.0 合法字符，必须保留（名单里可能有对齐用的 tab）。
        assert_eq!(out, "abc\td");
    }
}
