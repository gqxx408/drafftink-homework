//! 学期末作业总评 PDF 导出（六边形雷达图）
//!
//! 使用 `printpdf` 纯 Rust 生成 PDF：
//!   - 嵌入思源黑体（SourceHanSans-Regular.ttf）支持中文
//!   - 用三角函数 `polar_to_cartesian` 计算正六边形 6 个顶点
//!   - 蓝色多边形 = 学生个人成绩，橙色虚线多边形 = 班级平均
//!
//! PDF 坐标系：原点在页面**左下角**，x 向右、y 向上，单位为毫米(mm)。
//! 我们所有坐标都按这个约定书写，只在调用 printpdf 的 Mm() 时保持不变即可。

use printpdf::path::{PaintMode, WindingOrder};
use printpdf::*;

use std::fs::File;
use std::io::BufWriter;

/// 每 1pt（磅）对应的毫米数。printpdf 里字体大小与边长常以 pt 表达，便于换算。
const PT_TO_MM: f32 = 25.4 / 72.0;
/// 参考正六边形顶点到中心的距离（也是边长）。等腰正六边形：边长 = 外接圆半径。
/// 规格里的 60pt ≈ 21mm 在整张页面上偏小，这里放大到 46mm 保证清晰，仍为正六边形。
const HEX_RADIUS_MM: f32 = 46.0;

/// 页面四边留白（毫米）
const MARGIN: f32 = 18.0;

/// 六个维度对应的射线角度（度）。为了让标签两两对称，顶点按均匀分布排列。
/// 0° 指向右边，逆时针依次 +60°。
const ANGLES_DEG: [f32; 6] = [0.0, 60.0, 120.0, 180.0, 240.0, 300.0];

/// 一个维度的完整数据：个人得分、班级平均、领先率（都按 0 ~ 100 记）
#[derive(Debug, Clone)]
pub struct DimensionData {
    pub name: String,
    pub student_score: f32,
    pub class_avg: f32,
    /// 领先率：该生在班级所有学生中的百分位（0 ~ 100）
    pub lead_rate: f32,
}

/// 学期末总评报告所需的所有内容，由上层（UI 模块）收集填充后调用 generate()。
pub struct SemesterReport {
    pub student_name: String,
    pub student_id: String,
    pub class_name: String,
    pub semester: String,
    /// 报告生成日期，如 "2026-09-05"（由调用方提供，避免在库内手写历法换算）
    pub date: String,
    pub overall_comment: String,
    pub dimensions: [DimensionData; 6],
    /// 注意事项（每条一个 "-" 点）
    pub warnings: Vec<String>,
    /// 成绩趋势数据（日期，百分制分数），供后续扩展使用，本期不强制绘制
    #[allow(dead_code)]
    pub trend_data: Vec<(String, f32)>,
}

impl SemesterReport {
    /// 导出 PDF 到指定路径。
    ///
    /// `font_path` 指向中文字体文件（如项目根目录的 `SourceHanSans-Regular.ttf`）。
    pub fn generate(&self, font_path: &str, output_path: &str) -> anyhow::Result<()> {
        // ========== 1. 创建 A4 竖版文档 ==========
        // PdfDocument::new(标题, 页面宽 mm, 页面高 mm, 图层名)
        let page_w = 210.0f32;
        let page_h = 297.0f32;
        let (doc, page, layer) =
            PdfDocument::new("学期末作业总评报告", Mm(page_w), Mm(page_h), "总评报告");
        let layer = doc.get_page(page).get_layer(layer);

        // ========== 2. 加载并嵌入中文字体 ==========
        // add_external_font 的参数是任何实现了 Read 的流，这里从文件读取字体字节。
        let font_file = File::open(font_path)?;
        let font = doc.add_external_font(font_file)?;

        // 预留方便调整的坐标常量（y 从右上往下写出，便于直观对照草稿）
        let top = page_h - 16.0;
        let content_right = page_w - MARGIN;

        // ---------- 3. 头部：标题 + 学生与学期信息 ----------
        self.text(&layer, &font, "学期末作业总评报告", 20.0, MARGIN, top, &dark())?;
        let info1 = format!(
            "姓名：{}    学号：{}    班级：{}",
            self.student_name, self.student_id, self.class_name
        );
        self.text(&layer, &font, &info1, 11.0, MARGIN, top - 10.0, &dark())?;
        let info2 = format!("学期：{}    日期：{}", self.semester, self.date);
        self.text(&layer, &font, &info2, 11.0, MARGIN, top - 18.0, &dark())?;

        // 分隔线
        self.hline(&layer, MARGIN, content_right, top - 26.0)?;

        // ---------- 4. 总评文字（自动换行） ----------
        let comment_top = top - 32.0;
        self.text(&layer, &font, "总评", 13.0, MARGIN, comment_top, &accent())?;
        let comment_width = content_right - MARGIN;
        self.draw_wrapped(&layer, &font, &self.overall_comment, 11.0, MARGIN, comment_top - 6.0, comment_width, 5.2, &dark())?;

        // ---------- 5. 六边形雷达图 + 领先率列表（左右并排） ----------
        // 图表中心略偏右，右列留给领先率文字
        let chart_cx = 82.0;
        // 总评占位约两行后开始图表区域
        let chart_cy = top - 86.0;
        self.draw_radar(&layer, &font, chart_cx, chart_cy)?;
        self.draw_lead_rates(&layer, &font, content_right, chart_cy + 46.0)?;

        // ---------- 6. 注意事项 ----------
        let warn_top = chart_cy - 62.0;
        self.hline(&layer, MARGIN, content_right, warn_top + 8.0)?;
        self.text(&layer, &font, "注意事项", 13.0, MARGIN, warn_top, &accent())?;
        let mut warn_y = warn_top - 6.0;
        for w in &self.warnings {
            let line = format!("• {}", w);
            self.draw_wrapped(&layer, &font, &line, 10.0, MARGIN + 3.0, warn_y, content_right - MARGIN, 4.8, &dark())?;
            warn_y -= 4.8;
        }

        // ---------- 7. 家长签字栏 ----------
        let sign_y = warn_y - 18.0;
        let line1 = "家长签字：________________    日期：____________";
        self.text(&layer, &font, line1, 11.0, MARGIN, sign_y, &dark())?;

        // 备注：本报告由「作业统计系统」自动生成
        self.text(&layer, &font, "· 本报告由 作业统计系统 自动生成 ·", 8.0, MARGIN, sign_y - 8.0, &grey())?;

        // ========== 9. 保存文件 ==========
        let mut out = BufWriter::new(File::create(output_path)?);
        doc.save(&mut out)?;
        Ok(())
    }

    // ---- 内部工具方法 ----

    /// 写一行文字（printpdf 的 use_text 总是左对齐，y 为基线位置）
    ///
    /// 参数多但都是绘图上下文，拆成结构体反而更难读，故允许超参。
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        s: &str,
        size: f32,
        x: f32,
        y: f32,
        color: &Color,
    ) -> anyhow::Result<()> {
        layer.set_fill_color(color.clone());
        layer.use_text(s, size, Mm(x), Mm(y), font);
        Ok(())
    }

    /// 画一条水平分隔线
    fn hline(&self, layer: &PdfLayerReference, x1: f32, x2: f32, y: f32) -> anyhow::Result<()> {
        layer.set_outline_color(grey());
        layer.set_outline_thickness(0.4);
        layer.add_line(Line {
            points: vec![(Point::new(Mm(x1), Mm(y)), false), (Point::new(Mm(x2), Mm(y)), false)],
            is_closed: false,
        });
        Ok(())
    }

    /// 按给定宽度对中文/英文混合文本自动换行并逐行写出。
    /// 估算规则：每个全角(CJK)字符宽约 = 字号(pt) × PT_TO_MM mm；半角字符按一半算。
    ///
    /// 同 `text`：参数是绘图上下文，保持位置参数更好读。
    #[allow(clippy::too_many_arguments)]
    fn draw_wrapped(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        s: &str,
        size: f32,
        x: f32,
        y: f32,
        width_mm: f32,
        line_h: f32,
        color: &Color,
    ) -> anyhow::Result<()> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for ch in s.chars() {
            let w = if ch.is_ascii() { (size * PT_TO_MM) / 2.0 } else { size * PT_TO_MM };
            // 加上当前字符宽度会超宽时：换行；遇到换行符强制换行
            let cur_wide = cjk_text_width(&cur, size) + w;
            if ch == '\n' || (cur_wide > width_mm && !cur.is_empty()) {
                lines.push(std::mem::take(&mut cur));
                if ch == '\n' {
                    continue;
                }
            }
            cur.push(ch);
        }
        if !cur.is_empty() {
            lines.push(cur);
        }

        let mut yy = y;
        for (i, line) in lines.iter().enumerate() {
            self.text(layer, font, line, size, x, yy, color)?;
            yy -= line_h;
            if i > 24 {
                break;
            }
        }
        Ok(())
    }

    /// 绘制六边形雷达图（图表中心 cx, cy，单位 mm）
    fn draw_radar(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        cx: f32,
        cy: f32,
    ) -> anyhow::Result<()> {
        let r = HEX_RADIUS_MM;

        // ---- 参考框：正六边形轮廓（灰色实线）----
        let mut ref_pts = Vec::new();
        for a in ANGLES_DEG {
            let (x, y) = polar_to_cartesian(cx, cy, r, a);
            ref_pts.push((Point::new(Mm(x), Mm(y)), false));
        }
        layer.set_outline_color(grey());
        layer.set_outline_thickness(0.5);
        // Line 的 is_closed=true 会自动画一条回到起点的路径并封口（填充部分由 PaintMode 决定，这里只描边）
        let mut hex = Line::from_iter(ref_pts);
        hex.is_closed = true;
        layer.add_line(hex);

        // ---- 从中心向外画 6 条射线 ----
        for a in ANGLES_DEG {
            let (x, y) = polar_to_cartesian(cx, cy, r, a);
            let seg = Line {
                points: vec![
                    (Point::new(Mm(cx), Mm(cy)), false),
                    (Point::new(Mm(x), Mm(y)), false),
                ],
                is_closed: false,
            };
            layer.add_line(seg);
        }

        // ---- 学生个人数据：蓝色（半透明模拟）+ 实线 ----
        // printpdf 0.7 的 Color 没有 alpha 通道，取较浅的蓝色填充 + 较深蓝描边来模拟半透明。
        let student_fill = Color::Rgb(Rgb::new(0.63, 0.78, 0.96, None));
        let student_edge = Color::Rgb(Rgb::new(0.10, 0.35, 0.78, None));
        let student_pts: Vec<(Point, bool)> =
            self.data_vertices(cx, cy, r, |d| d.student_score)
                .into_iter()
                .collect();
        let poly = Polygon {
            rings: vec![student_pts],
            mode: PaintMode::FillStroke,
            winding_order: WindingOrder::NonZero,
        };
        layer.set_fill_color(student_fill);
        layer.set_outline_color(student_edge.clone());
        layer.set_outline_thickness(1.2);
        // 首先确保是实线，避免残留上次的虚线设置
        layer.set_line_dash_pattern(LineDashPattern::default());
        layer.add_polygon(poly);

        // ---- 班级平均：橙色虚线 ----
        let class_edge = Color::Rgb(Rgb::new(0.93, 0.55, 0.18, None));
        let class_pts: Vec<(Point, bool)> =
            self.data_vertices(cx, cy, r, |d| d.class_avg).into_iter().collect();
        // 虚线：dash_1 = 3 个单位实线，gap_1 = 3 个单位空白
        let dash = LineDashPattern {
            dash_1: Some(3),
            gap_1: Some(3),
            ..Default::default()
        };
        layer.set_line_dash_pattern(dash);
        layer.set_outline_color(class_edge.clone());
        layer.set_outline_thickness(1.2);
        let class_hex = Line::from_iter(class_pts);
        layer.add_line(class_hex);
        // 用完恢复实线
        layer.set_line_dash_pattern(LineDashPattern::default());

        // ---- 顶点标注：维度名称 ----
        for (i, a) in ANGLES_DEG.iter().enumerate() {
            let name = &self.dimensions[i].name;
            let (nx, ny) = polar_to_cartesian(cx, cy, r + 7.0, *a);
            // 文字宽度估算，用于近似居中/靠边摆放标签
            let w = cjk_text_width(name, 9.0);
            // 角度≈0 靠左放、≈180 向右让位，其余居中贴近顶点
            let lx = if *a == 0.0 {
                nx + 1.0
            } else if *a == 180.0 {
                nx - w - 1.0
            } else {
                // 其余角度统一居中贴近顶点（上半圆与下半圆处理一致）。
                nx - w / 2.0
            };
            self.text(layer, font, name, 9.0, lx, ny, &dark())?;
        }

        // ---- 图例 ----
        self.text(layer, font, "蓝色 = 个人成绩", 9.0, cx - r, cy - r - 10.0, &student_edge)?;
        self.text(layer, font, "橙色虚线 = 班级平均", 9.0, cx + 6.0, cy - r - 10.0, &class_edge)?;
        Ok(())
    }

    /// 根据 6 个维度的某种分数（个人分或班级平均）算出多边形顶点坐标。
    /// 规则：分数 f 映射为半径 f/100 × R（满分 100 时正好到参考框顶点）。
    fn data_vertices(
        &self,
        cx: f32,
        cy: f32,
        r: f32,
        pick: impl Fn(&DimensionData) -> f32,
    ) -> Vec<(Point, bool)> {
        ANGLES_DEG
            .iter()
            .zip(self.dimensions.iter())
            .map(|(a, d)| {
                let score = pick(d).clamp(0.0, 100.0);
                let (x, y) = polar_to_cartesian(cx, cy, r * score / 100.0, *a);
                (Point::new(Mm(x), Mm(y)), false)
            })
            .collect()
    }

    /// 画领先率列表（右列）
    fn draw_lead_rates(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        right_x: f32,
        top_y: f32,
    ) -> anyhow::Result<()> {
        self.text(layer, font, "领先率（班级内百分位）", 12.0, right_x - 78.0, top_y, &accent())?;
        let mut y = top_y - 7.0;
        for d in &self.dimensions {
            let lead = d.lead_rate.round().max(0.0) as u32;
            let line = format!(
                "{}  个人{} · 班均{} · 超{}%同学",
                d.name, d.student_score.round() as u32, d.class_avg.round() as u32, lead
            );
            self.text(layer, font, &line, 9.0, right_x - 78.0, y, &dark())?;
            y -= 5.6;
        }
        Ok(())
    }
}

// ---------- 顶层自由函数 ----------

/// 极坐标转直角坐标。
/// `cx/cy` 是圆心；`radius` 是半径；`angle_deg` 是角度（0° 在正右方，逆时针增大）。
/// cos/sin 直接来自 std::f32::consts，这里用 PI/180 把角度度数换算成弧度。
///
/// 通俗解释：cos(θ) 给的是"水平方向该走多远"，sin(θ) 给的是"垂直方向走多远"，
/// 再乘半径就得到从圆心出发的位移，加到圆心上就是顶点坐标。
fn polar_to_cartesian(cx: f32, cy: f32, radius: f32, angle_deg: f32) -> (f32, f32) {
    let angle_rad = angle_deg * std::f32::consts::PI / 180.0;
    (cx + radius * angle_rad.cos(), cy + radius * angle_rad.sin())
}

/// 估算一行文本的显示宽度（毫米），用于换行与居中对齐。
fn cjk_text_width(s: &str, font_size_pt: f32) -> f32 {
    let per_full = font_size_pt * PT_TO_MM;
    s.chars()
        .map(|c| if c.is_ascii() { per_full / 2.0 } else { per_full })
        .sum()
}

/// 返回今天的本地日期字符串 YYYY-MM-DD。
/// 用纯标准库换算（不引入 chrono 重量级依赖）：先按北京时区(UTC+8)把秒换算成日期。
pub fn today_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let local = (secs + 8 * 3600) as i64;
    let days = local / 86400;
    let (year, month, day) = civil_from_days(days);
    format!("{year}-{month:02}-{day:02}")
}

/// 把从 1970-01-01 起的天数换算成公历 年/月/日。
/// 采用 Howard Hinnant 的经典 civil_from_days 算法（仅用整数运算，可处理闰年）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

// ---------- 常用颜色 ----------
fn dark() -> Color {
    Color::Rgb(Rgb::new(0.13, 0.13, 0.15, None))
}
fn grey() -> Color {
    Color::Rgb(Rgb::new(0.5, 0.5, 0.55, None))
}
fn accent() -> Color {
    Color::Rgb(Rgb::new(0.12, 0.40, 0.78, None))
}

/// 找出一个可嵌入的 CJK（中文）字体文件路径。
///
/// 优先级：
///   1. 项目根目录下的 `SourceHanSans-Regular.ttf`（老师按约定放好的思源黑体）
///   2. 系统自带的中文 TrueType 字体（如 Windows 的 黑体 simhei.ttf），
///      这样就算还没放字体文件，界面与 PDF 也能立刻显示中文。
///
/// 注意：只挑单文件 `.ttf`，尽量避开 `.ttc`（字体集合），
/// 因为 egui 依赖的 ab_glyph 一般只支持单个 TTF。
pub fn resolve_cjk_font_path() -> Option<String> {
    // 先看项目根目录：既服务 PDF 导出，也服务 egui 界面
    let root_font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("SourceHanSans-Regular.ttf");
    if root_font.exists() {
        return Some(root_font.to_string_lossy().into_owned());
    }
    // 再退而求其次，找 Windows 自带的中文 TTF
    const SYSTEM_FONTS: &[&str] = &[
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\hpsimplifiedhans-regular.ttf",
        "C:\\Windows\\Fonts\\simsunb.ttf",
        "C:\\Windows\\Fonts\\SimsunExtG.ttf",
    ];
    SYSTEM_FONTS
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|s| s.to_string())
}

/// 简单冒烟测试：只要系统里有一个 .ttf 字体就能生成样例 PDF，验证雷达图绘制不报错。
#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report() -> SemesterReport {
        let names = ["提交率", "订正完成率", "成绩水平", "进步幅度", "作业规范度", "缺交控制"];
        let dims: Vec<DimensionData> = names
            .iter()
            .enumerate()
            .map(|(i, n)| DimensionData {
                name: n.to_string(),
                student_score: [90.0, 80.0, 85.0, 60.0, 95.0, 90.0][i],
                class_avg: [80.0, 70.0, 78.0, 55.0, 88.0, 82.0][i],
                lead_rate: [83.0, 60.0, 75.0, 50.0, 90.0, 95.0][i],
            })
            .collect();
        SemesterReport {
            student_name: "张三".into(),
            student_id: "001".into(),
            class_name: "三年级二班".into(),
            semester: "2026 春季学期".into(),
            date: today_iso(),
            overall_comment: "本学期共完成作业 45 次，提交率 95%，平均等级 B+。订正完成率 80%，有提升空间。整体表现良好。".into(),
            dimensions: dims.try_into().unwrap(),
            warnings: vec!["第 3 单元错题较多，建议假期重点复习".into(), "有 2 次补交记录，下次注意按时完成".into()],
            trend_data: Vec::new(),
        }
    }

    fn first_available_font() -> Option<String> {
        // 项目根目录优先；其次找 Windows 自带的 TrueType 字体
        let candidates = [
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("SourceHanSans-Regular.ttf"),
            std::path::Path::new("C:\\Windows\\Fonts\\simhei.ttf").to_path_buf(),
            std::path::Path::new("C:\\Windows\\Fonts\\simsun.ttc").to_path_buf(),
            std::path::Path::new("C:\\Windows\\Fonts\\arial.ttf").to_path_buf(),
        ];
        candidates
            .iter()
            .find(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
    }

    #[test]
    fn generate_sample_pdf() {
        let Some(font) = first_available_font() else {
            eprintln!("未找到可用于测试的字体，跳过");
            return;
        };
        let out = std::env::temp_dir().join("hw_term_report_sample.pdf");
        let report = sample_report();
        report
            .generate(&font, out.to_str().unwrap())
            .expect("生成 PDF 失败");
        assert!(out.exists());
        eprintln!("生成的样例 PDF：{}", out.display());
    }
}