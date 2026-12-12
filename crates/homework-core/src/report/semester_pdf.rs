//! 学期末作业总评 PDF 导出（六边形雷达图）
//!
//! 使用 `printpdf` 纯 Rust 生成 PDF：
//!   - 嵌入思源黑体 / 系统中文 TTF 支持中文
//!   - 用三角函数计算正六边形 6 个顶点
//!   - 蓝色多边形 = 学生个人成绩，橙色虚线多边形 = 班级平均
//!
//! # 坐标系约定（重要）
//! PDF 内部：原点在页面**左下角**，x 向右、y 向上，单位为 pt（磅），A4 = 595.276 × 841.89 pt。
//! 我们**所有元素（雷达图、标签、文本、表格）统一走 `y_from_top(top_offset)`**：
//! 传入"从页面顶部往下量"的距离，函数换算成 PDF 的真实 y。这样整份文档只有一套参照系，
//! 不会再出现"屏幕 y 向下"与"PDF y 向上"混用导致的垂直翻转。
//!
//! printpdf 的 `use_text` / `Point` 只接受 `Mm`，所以我们在**所有布局数学用 pt 算完之后**，
//! 仅在绘制边界用 `mm_of()` 把 pt 换算成 `Mm`。字体大小本身一直就是 pt，直接传即可。

use printpdf::path::{PaintMode, WindingOrder};
use printpdf::*;

use std::fs::File;
use std::io::BufWriter;

/// 1pt（磅）对应的毫米数。布局全部用 pt，仅在交给 printpdf 时换算成 mm。
const PT_PER_MM: f32 = 72.0 / 25.4;
/// A4 页面宽（pt）
const PAGE_W: f32 = 595.276;
/// A4 页面高（pt）
const PAGE_H: f32 = 841.89;
/// 四边留白（pt）
const MARGIN: f32 = 48.0;
/// 雷达图最大半径（pt）
const RADAR_R: f32 = 110.0;

/// 教师寄语区在页面上的纵向预算（pt，均以「页面顶部往下量」计）。
///
/// 寄语不可能无限往下堆：家长签字栏最多让到 `FOOTER_TOP_MAX`（再往下就贴页底了），
/// 所以寄语起点夹在 `COMMENT_TOP_MIN ~ COMMENT_TOP_MAX`，正文最多 4 行。
const COMMENT_TOP_MIN: f32 = 600.0;
const COMMENT_TOP_MAX: f32 = 620.0;
/// 寄语行高（pt）
const COMMENT_LINE_H: f32 = 16.0;
/// 家长签字栏能下的最大位置（pt）
const FOOTER_TOP_MAX: f32 = 720.0;
/// 寄语正文最多画几行（3 行正文 + 1 行省略号，超出截断）
const COMMENT_MAX_LINES: usize = 4;

/// 把"从页面顶部往下量"的距离换算成 PDF 的真实 y（原点在左下，y 向上）。
/// 所有元素统一调用它，避免屏幕/PDF 两种 y 习惯混用造成翻转。
pub fn y_from_top(top_offset: f32) -> f32 {
    PAGE_H - MARGIN - top_offset
}

/// 把 pt 换算成 printpdf 需要的 `Mm`。仅在绘制边界使用。
fn mm_of(pt: f32) -> Mm {
    Mm(pt / PT_PER_MM)
}

/// 一个维度的完整数据：个人得分、班级平均、超越百分位（都按 0 ~ 100 记）
#[derive(Debug, Clone, Default)]
pub struct DimensionData {
    pub name: String,
    pub student_score: f32,
    pub class_avg: f32,
    /// 「超过了班内 xx% 的同学」：同侪中成绩比自己低的占比（0 ~ 100）。
    ///
    /// 口径与命名变更（旧称"领先率"）：旧算法 `(n − rank) × 100 / n` 用全班人数做分母，
    /// 第一名只能得 97，且整数截断。现改为"比自己低的人数 / (同侪人数 − 1)"，
    /// 详见 [`crate::report::percentile_above`]。
    pub lead_rate: f32,
    /// 六维综合得分（按 `DIMENSION_WEIGHTS` 加权，0 ~ 100）。
    pub weighted_score: f32,
    /// 六维综合得分在班内的百分位（0 ~ 100）——报告主打的"超过了 xx% 的同学"。
    pub overall_percentile: f32,
}

/// 一次考试在个人报告里的一行（期中/期末用分数呈现，不用等级）。
#[derive(Debug, Clone, Default)]
pub struct ExamScoreRow {
    /// 类型中文标签（期中考试/ 期末考试 / 模考 …）
    pub label: String,
    pub date: String,
    /// 原始百分制分数（`score_to_percent` 换算后的值）
    pub score: f32,
    /// 全班该次考试的平均分（难度归一化后），用于"与班均比"的表述
    pub class_avg: f32,
    /// 是否是期中 / 期末（决定归入"考试"小节还是"过程"小节）
    pub is_exam: bool,
}

/// 学期总评里“作业明细”表的一行：某次作业的成绩与等第。
#[derive(Debug, Clone)]
pub struct AssignmentScoreRow {
    pub date: String,
    pub title: String,
    pub score: Option<String>,
    /// 等第（优/良/及格/待及格）：可为空——缺交或老师未评时显示占位
    pub grade_level: Option<String>,
    pub correction_status: String,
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
    /// 期中 / 期末 / 模考等考试的分数行（按日期倒序，只含有成绩的考试）。
    /// 用户要求"期中期末用分数"，故这里保留原始百分制分数而不转等级。
    pub exams: Vec<ExamScoreRow>,
    /// 作业明细（每次作业一行：日期/内容/成绩/等第/订正）。为空时整块省略。
    /// 数量多时仅显示能放进版面的前几行，超出部分用"（其余 N 次略）"收尾。
    pub assignments: Vec<AssignmentScoreRow>,
    /// 注意事项（每条一个 "-" 点）。为空时整块省略（连标题都不画）。
    pub warnings: Vec<String>,
    /// 教师寄语：老师手写的那段话，报告里唯一「由人写」的内容。
    /// 为空时整块省略（连「教师寄语」标题都不画）——没写的学生不印空框。
    pub teacher_comment: String,
    /// 成绩趋势数据（日期，百分制分数），供后续扩展使用，本期不强制绘制
    #[allow(dead_code)]
    pub trend_data: Vec<(String, f32)>,
}

impl SemesterReport {
    /// 内部：建 A4 文档、加中文字体，返回文档与首页图层的引用。
    fn prepare(
        font_path: &str,
    ) -> anyhow::Result<(PdfDocumentReference, PdfPageIndex, PdfLayerIndex, IndirectFontRef)> {
        let page_w_mm = PAGE_W / PT_PER_MM;
        let page_h_mm = PAGE_H / PT_PER_MM;
        let (doc, page, layer) =
            PdfDocument::new("学期末作业总评报告", Mm(page_w_mm), Mm(page_h_mm), "总评报告");
        let font_file = File::open(font_path)?;
        let font = doc.add_external_font(font_file)?;
        Ok((doc, page, layer, font))
    }

    /// 导出 PDF 到指定路径。
    ///
    /// `font_path` 指向中文字体文件（如项目根目录的 `SourceHanSans-Regular.ttf`）。
    pub fn generate(&self, font_path: &str, output_path: &str) -> anyhow::Result<()> {
        let (doc, page, layer, font) = Self::prepare(font_path)?;
        let layer = doc.get_page(page).get_layer(layer);
        self.render_into(layer, &font)?;
        let mut out = BufWriter::new(File::create(output_path)?);
        doc.save(&mut out)?;
        Ok(())
    }

    /// 与 [`generate`] 同款排版，但返回 PDF 字节（门面 `export_pdf` 用，不落盘）。
    pub fn generate_bytes(&self, font_path: &str) -> anyhow::Result<Vec<u8>> {
        let (doc, page, layer, font) = Self::prepare(font_path)?;
        let layer = doc.get_page(page).get_layer(layer);
        self.render_into(layer, &font)?;
        let buf = doc.save_to_bytes()?;
        Ok(buf)
    }

    /// 把多份学生报告渲染成一份多页 PDF 并返回字节（班级批量导出用）。
    pub fn render_class_pdf(reports: &[SemesterReport], font_path: &str) -> anyhow::Result<Vec<u8>> {
        let (doc, page1, layer1, font) = Self::prepare(font_path)?;
        for (i, rep) in reports.iter().enumerate() {
            let layer = if i == 0 {
                doc.get_page(page1).get_layer(layer1)
            } else {
                let (p, l) =
                    doc.add_page(Mm(PAGE_W / PT_PER_MM), Mm(PAGE_H / PT_PER_MM), "总评报告");
                doc.get_page(p).get_layer(l)
            };
            rep.render_into(layer, &font)?;
        }
        let buf = doc.save_to_bytes()?;
        Ok(buf)
    }

    /// 把这份报告画到给定图层（不含建文档/存盘，便于多页拼合）。
    fn render_into(&self, layer: PdfLayerReference, font: &IndirectFontRef) -> anyhow::Result<()> {
        let content_right = PAGE_W - MARGIN;

        // ---------- 3. 头部：标题 + 学生与学期信息（一律走 y_from_top）----------
        self.text(&layer, font, "学期末作业总评报告", 20.0, MARGIN, y_from_top(12.0), &dark())?;
        let info1 = format!(
            "姓名：{}    学号：{}    班级：{}",
            self.student_name, self.student_id, self.class_name
        );
        self.text(&layer, font, &info1, 11.0, MARGIN, y_from_top(34.0), &dark())?;
        let info2 = format!("学期：{}    日期：{}", self.semester, self.date);
        self.text(&layer, font, &info2, 11.0, MARGIN, y_from_top(48.0), &dark())?;

        // 分隔线
        self.hline(&layer, MARGIN, content_right, y_from_top(58.0))?;

        // ---------- 4. 总评文字（自动换行）----------
        self.text(&layer, font, "总评", 13.0, MARGIN, y_from_top(70.0), &accent())?;
        // 综合得分摘要行：把"六维加权综合得分 + 超过了班内 xx% 的同学"提到最显眼处。
        // 报告要回答家长最先关心的问题——"我孩子这学期到底怎么样"——所以给一个
        // 明确的总结论，而不是让家长自己在下面六个维度里心算加权平均。
        let summary = self.composite_summary();
        self.text(&layer, font, &summary, 12.0, MARGIN + 40.0, y_from_top(71.0), &dark())?;
        let comment_width = content_right - MARGIN;
        self.draw_wrapped(
            &layer,
            font,
            &self.overall_comment,
            11.0,
            MARGIN,
            y_from_top(86.0),
            comment_width,
            16.0,
            &dark(),
        )?;

        // ---------- 4.5 作业明细（有数据才画，放进总评与雷达之间的留白）----------
        if !self.assignments.is_empty() {
            self.draw_assignments_table(&layer, font, 132.0)?;
        }

        // ---------- 4.6 考试分数（期中/期末用分数呈现）----------
        // 有考试才画，且只在有作业明细时往下顺延，避免与雷达区(cy=470)撞版。
        let mut next_top = 132.0;
        if !self.assignments.is_empty() {
            next_top = 132.0 + 14.0 * (self.assignments.len().min(4) as f32 + 1.0) + 14.0;
        }
        if !self.exams.is_empty() {
            self.draw_exam_table(&layer, font, next_top)?;
        }

        // ---------- 5. 六边形雷达图（中心偏页面正中）----------
        let cx = PAGE_W / 2.0;
        let cy = 470.0; // 雷达中心真实 y（pt）
        self.draw_radar(&layer, font, cx, cy)?;

        // ---------- 6. 明细表（移到雷达图下方，两列各 3 行）----------
        self.draw_detail_table(&layer, font, 480.0)?;

        // ---------- 7. 注意事项（空则整块省略，包括标题）----------
        // 顺带把「下一个块从哪儿开始」算出来：注意事项条数不定，寄语不能钉死在固定位置。
        let warnings = self.effective_warnings();
        let mut next_block_top = COMMENT_TOP_MIN;
        if !warnings.is_empty() {
            self.hline(&layer, MARGIN, content_right, y_from_top(562.0))?;
            self.text(&layer, font, "注意事项", 13.0, MARGIN, y_from_top(570.0), &accent())?;
            let mut warn_y = y_from_top(584.0);
            for w in &warnings {
                let line = format!("• {}", w);
                self.draw_wrapped(
                    &layer,
                    font,
                    &line,
                    10.0,
                    MARGIN + 3.0,
                    warn_y,
                    content_right - MARGIN - 3.0,
                    14.0,
                    &dark(),
                )?;
                warn_y -= 14.0;
            }
            next_block_top = 584.0 + 14.0 * (1.0 + warnings.len() as f32) + 18.0;
        }

        // ---------- 7.5 教师寄语（老师手写；空则整块省略，连标题都不画）----------
        // 位置跟着注意事项往下顺延（上下界夹住），寄语写满 4 行也不会撞到签字栏。
        let comment_lines = self.comment_lines();
        let comment_top = next_block_top.clamp(COMMENT_TOP_MIN, COMMENT_TOP_MAX);
        if !comment_lines.is_empty() {
            self.hline(&layer, MARGIN, content_right, y_from_top(comment_top - 12.0))?;
            self.text(
                &layer,
                font,
                "教师寄语",
                13.0,
                MARGIN,
                y_from_top(comment_top),
                &accent(),
            )?;
            let mut comment_y = y_from_top(comment_top + 20.0);
            for line in &comment_lines {
                self.text(&layer, font, line, 11.0, MARGIN, comment_y, &dark())?;
                comment_y -= COMMENT_LINE_H;
            }
        }

        // ---------- 8. 家长签字栏（寄语占了几行就往下顺延，别撞版）----------
        let mut footer_top = 660.0f32;
        if !comment_lines.is_empty() {
            footer_top = footer_top
                .max(comment_top + 20.0 + comment_lines.len() as f32 * COMMENT_LINE_H + 18.0)
                .min(FOOTER_TOP_MAX);
        }
        self.text(
            &layer,
            font,
            "家长签字：________________    日期：____________",
            11.0,
            MARGIN,
            y_from_top(footer_top),
            &dark(),
        )?;
        self.text(
            &layer,
            font,
            "· 本报告由 作业统计系统 自动生成 ·",
            8.0,
            MARGIN,
            y_from_top(footer_top + 10.0),
            &grey(),
        )?;

        Ok(())
    }

    // ---- 内部工具方法 ----

    /// 教师寄语在 PDF 里实际要画的几行（空评语 → 空 `Vec`，调用方据此整块省略）。
    ///
    /// 版式是固定的，所以寄语有 [`COMMENT_MAX_LINES`] 行预算：超长评语宁可截尾
    /// （末行补一个「…」），也不能把家长签字栏挤出页面范围。
    fn comment_lines(&self) -> Vec<String> {
        if self.teacher_comment.trim().is_empty() {
            return Vec::new();
        }
        let width = PAGE_W - MARGIN * 2.0;
        let all = Self::wrap_lines(&self.teacher_comment, 11.0, width);
        if all.len() <= COMMENT_MAX_LINES {
            return all;
        }
        let mut lines: Vec<String> = all.into_iter().take(COMMENT_MAX_LINES - 1).collect();
        lines.push("…".to_string());
        lines
    }

    /// 写一行文字。`x/y` 为 pt（`y_from_top` 的结果），内部换算成 Mm。
    /// `use_text` 总是左对齐，y 为基线位置。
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
        layer.use_text(s, size, mm_of(x), mm_of(y), font);
        Ok(())
    }

    /// 画一条水平分隔线（y 为 pt）
    fn hline(&self, layer: &PdfLayerReference, x1: f32, x2: f32, y: f32) -> anyhow::Result<()> {
        layer.set_outline_color(grey());
        layer.set_outline_thickness(0.4);
        layer.add_line(Line {
            points: vec![
                (Point::new(mm_of(x1), mm_of(y)), false),
                (Point::new(mm_of(x2), mm_of(y)), false),
            ],
            is_closed: false,
        });
        Ok(())
    }

    /// 按给定宽度切分文本**但不绘制**，返回各行。
    ///
    /// 抽出来是因为「先算要占几行、再决定家长签字栏移哪儿」也需要在不落笔的情况下
    /// 知道行数；两处共用同一个函数，才不会一个按 40 字换行、一个按 45 字换行。
    /// 估算规则：每个全角(CJK)字符宽 ≈ 字号(pt)，半角字符按一半算。
    fn wrap_lines(s: &str, size: f32, width_pt: f32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for ch in s.chars() {
            let w = if ch.is_ascii() { size / 2.0 } else { size };
            let cur_wide = cjk_text_width(&cur, size) + w;
            if ch == '\n' || (cur_wide > width_pt && !cur.is_empty()) {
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
        lines
    }

    /// 按给定宽度对中文/英文混合文本自动换行并逐行写出（pt 单位）。
    #[allow(clippy::too_many_arguments)]
    fn draw_wrapped(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        s: &str,
        size: f32,
        x: f32,
        y: f32,
        width_pt: f32,
        line_h: f32,
        color: &Color,
    ) -> anyhow::Result<()> {
        let lines = Self::wrap_lines(s, size, width_pt);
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

    /// 绘制六边形雷达图（图表中心 cx, cy，单位 pt）。
    ///
    /// 图层顺序（关键，printpdf 没有颜色 alpha，透明感靠"填充后重描网格"实现）：
    /// 1) 灰色同心网格 + 轴线；2) 橙色虚线（班均，只描边）；
    /// 3) 浅蓝填充（个人）；4) 再描一遍网格（透出网格）；
    /// 5) 再描一遍班均虚线（透出均值）；6) 深蓝描边（个人边界，清晰）；
    /// 7) 顶点小圆点；8) 轴标签；9) 图例。
    fn draw_radar(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        cx: f32,
        cy: f32,
    ) -> anyhow::Result<()> {
        let r = RADAR_R;

        // 1) 网格
        self.draw_web(layer, cx, cy, r);

        // 2) 班级均值：橙色虚线（仅描边，不填充）
        let class_pts: Vec<(Point, bool)> = self.data_vertices(cx, cy, r, |d| d.class_avg);
        layer.set_line_dash_pattern(LineDashPattern {
            dash_1: Some(3),
            gap_1: Some(3),
            ..Default::default()
        });
        layer.set_outline_color(class_edge());
        layer.set_outline_thickness(1.2);
        let mut class_line = Line::from_iter(class_pts.clone());
        class_line.is_closed = true;
        layer.add_line(class_line);
        layer.set_line_dash_pattern(LineDashPattern::default());

        // 3) 个人：浅蓝填充
        let student_pts: Vec<(Point, bool)> = self.data_vertices(cx, cy, r, |d| d.student_score);
        layer.set_fill_color(student_fill());
        layer.set_outline_color(student_fill());
        layer.set_outline_thickness(0.0);
        layer.add_polygon(Polygon {
            rings: vec![student_pts.clone()],
            mode: PaintMode::Fill,
            winding_order: WindingOrder::NonZero,
        });

        // 4) 再描网格 → 透过填充仍可见"网"
        self.draw_web(layer, cx, cy, r);

        // 5) 再描班均虚线 → 透过填充仍可见均值
        layer.set_line_dash_pattern(LineDashPattern {
            dash_1: Some(3),
            gap_1: Some(3),
            ..Default::default()
        });
        layer.set_outline_color(class_edge());
        layer.set_outline_thickness(1.2);
        let mut class_line2 = Line::from_iter(class_pts);
        class_line2.is_closed = true;
        layer.add_line(class_line2);
        layer.set_line_dash_pattern(LineDashPattern::default());

        // 6) 个人深蓝描边（清晰边界）
        layer.set_outline_color(student_edge());
        layer.set_outline_thickness(1.4);
        let mut student_line = Line::from_iter(student_pts);
        student_line.is_closed = true;
        layer.add_line(student_line);

        // 7) 顶点小圆点
        for i in 0..6 {
            let frac = self.dimensions[i].student_score.clamp(0.0, 100.0) / 100.0;
            let (x, y) = polar_pt(cx, cy, r * frac, axis_angle(i));
            self.add_dot(layer, x, y, 2.0);
        }

        // 8) 轴标签 + 9) 图例
        self.draw_axis_labels(layer, font, cx, cy, r)?;
        self.draw_legend(layer, font, cx, cy, r)?;
        Ok(())
    }

    /// 画灰色同心网格（3~4 层）+ 中心到各顶点的轴线。
    fn draw_web(&self, layer: &PdfLayerReference, cx: f32, cy: f32, r: f32) {
        layer.set_outline_color(web_color());
        layer.set_outline_thickness(0.4);
        layer.set_line_dash_pattern(LineDashPattern::default());
        for &frac in &[0.25f32, 0.5, 0.75, 1.0] {
            let pts: Vec<(Point, bool)> = (0..6)
                .map(|i| {
                    let (x, y) = polar_pt(cx, cy, r * frac, axis_angle(i));
                    (Point::new(mm_of(x), mm_of(y)), false)
                })
                .collect();
            layer.add_polygon(Polygon {
                rings: vec![pts],
                mode: PaintMode::Stroke,
                winding_order: WindingOrder::NonZero,
            });
        }
        // 轴线
        for i in 0..6 {
            let (x, y) = polar_pt(cx, cy, r, axis_angle(i));
            layer.add_line(Line {
                points: vec![
                    (Point::new(mm_of(cx), mm_of(cy)), false),
                    (Point::new(mm_of(x), mm_of(y)), false),
                ],
                is_closed: false,
            });
        }
    }

    /// 画一个半径 `rad_pt` 的小圆点（用 10 边多边形近似）。
    fn add_dot(&self, layer: &PdfLayerReference, x_pt: f32, y_pt: f32, rad_pt: f32) {
        let n = 10;
        let pts: Vec<(Point, bool)> = (0..n)
            .map(|k| {
                let a = (k as f32) * 2.0 * std::f32::consts::PI / n as f32;
                let dx = rad_pt * a.cos();
                let dy = rad_pt * a.sin();
                (Point::new(mm_of(x_pt + dx), mm_of(y_pt + dy)), false)
            })
            .collect();
        layer.set_fill_color(student_edge());
        layer.add_polygon(Polygon {
            rings: vec![pts],
            mode: PaintMode::Fill,
            winding_order: WindingOrder::NonZero,
        });
    }

    /// 轴标签避让：锚点半径 R+12，按角度决定对齐（不统一左对齐）。
    fn draw_axis_labels(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        cx: f32,
        cy: f32,
        r: f32,
    ) -> anyhow::Result<()> {
        let r_label = r + 12.0;
        let fs = 11.0;
        for i in 0..6 {
            let name = &self.dimensions[i].name;
            let (nx, ny) = polar_pt(cx, cy, r_label, axis_angle(i));
            let w = cjk_text_width(name, fs);
            let (lx, ly) = if (nx - cx).abs() < 1.0 {
                // 正上/正下：水平居中，并垂直错开顶点避免压线
                let ly = if ny > cy {
                    ny + fs * 0.5 // 正上方：再上移
                } else {
                    ny - fs * 1.2 // 正下方：再下移
                };
                (nx - w / 2.0, ly)
            } else if nx > cx {
                // 右侧：左对齐（文字向外、向右生长，不进图）
                (nx, ny - fs * 0.35)
            } else {
                // 左侧：右对齐（文字向外、向左生长）
                (nx - w, ny - fs * 0.35)
            };
            self.text(layer, font, name, fs, lx, ly, &dark())?;
        }
        Ok(())
    }

    /// 图例：放到雷达图正下方独立一行（居中）。
    fn draw_legend(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        cx: f32,
        cy: f32,
        r: f32,
    ) -> anyhow::Result<()> {
        let y = cy - (r + 28.0);
        let fs = 9.0;
        let s = "蓝色 = 个人成绩      橙色虚线 = 班级平均";
        let w = cjk_text_width(s, fs);
        self.text(layer, font, s, fs, cx - w / 2.0, y, &dark())?;
        Ok(())
    }

    /// 明细表：雷达图下方，两列（左 3 行 / 右 3 行）各带表头。
    /// 表头：维度 | 个人 | 班均 | 领先率。
    #[allow(clippy::too_many_arguments)]
    fn draw_detail_table(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        header_top: f32,
    ) -> anyhow::Result<()> {
        let fs = 10.0;
        let head_fs = 9.0;
        let line_h = fs * 1.6; // 16pt，给足行高
        let content_w = PAGE_W - 2.0 * MARGIN;
        let left_x = MARGIN;
        let right_x = MARGIN + content_w / 2.0 + 18.0;

        // 子表内列偏移
        let c_name = 0.0;
        let c_mine = 74.0;
        let c_avg = 118.0;
        let c_lead = 160.0;

        // 表头（小标题）
        let head_y = y_from_top(header_top);
        for& x0 in &[left_x, right_x] {
            self.text(layer, font, "维度", head_fs, x0 + c_name, head_y, &accent())?;
            self.text(layer, font, "个人", head_fs, x0 + c_mine, head_y, &accent())?;
            self.text(layer, font, "班均", head_fs, x0 + c_avg, head_y, &accent())?;
            // 表头写"超越"而非"领先率"：语义是"超过了班内 xx% 的同学"（百分位），
            // "领先率"易被理解成"领先多少个百分点"。
            self.text(layer, font, "超越", head_fs, x0 + c_lead, head_y, &accent())?;
        }
        // 表头下细线
        self.hline(layer, left_x, PAGE_W - MARGIN, head_y - 4.0)?;

        // 每行：左表取 0..3，右表取 3..6
        for row in 0..3 {
            let y = y_from_top(header_top + line_h + row as f32 * line_h);
            for (x0, base) in [(left_x, 0usize), (right_x, 3usize)] {
                let d = &self.dimensions[base + row];
                self.text(layer, font, &d.name, fs, x0 + c_name, y, &dark())?;
                self.text(
                    layer,
                    font,
                    &format!("{}", d.student_score.round() as i32),
                    fs,
                    x0 + c_mine,
                    y,
                    &dark(),
                )?;
                self.text(
                    layer,
                    font,
                    &format!("{}", d.class_avg.round() as i32),
                    fs,
                    x0 + c_avg,
                    y,
                    &dark(),
                )?;
                self.text(
                    layer,
                    font,
                    &format!("超{}%", d.lead_rate.round() as i32),
                    fs,
                    x0 + c_lead,
                    y,
                    &dark(),
                )?;
            }
        }
        Ok(())
    }

    /// 作业明细表：列 = 作业（日期+内容） / 成绩 / 等第 / 订正。
    ///
    /// 放在“总评”与“雷达图”之间的留白处（版心约 80~210pt 这段），最多画
    /// `MAX_ROWS` 行，超出的用一行“（其余 N 次略）”收尾——单页雷达报告装不下
    /// 全部作业，但把等第这一列带到纸上正是本需求点。
    #[allow(clippy::too_many_arguments)]
    fn draw_assignments_table(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        top_offset: f32,
    ) -> anyhow::Result<()> {
        const MAX_ROWS: usize = 4;
        let x_date = MARGIN;
        let x_score = MARGIN + 150.0;
        let x_grade = MARGIN + 212.0;
        let x_corr = MARGIN + 274.0;

        self.text(layer, font, "作业明细", 13.0, x_date, y_from_top(top_offset), &accent())?;
        let head_y = y_from_top(top_offset + 15.0);
        self.text(layer, font, "作业", 9.5, x_date, head_y, &dark())?;
        self.text(layer, font, "成绩", 9.5, x_score, head_y, &dark())?;
        self.text(layer, font, "等第", 9.5, x_grade, head_y, &dark())?;
        self.text(layer, font, "订正", 9.5, x_corr, head_y, &dark())?;
        self.hline(layer, x_date, PAGE_W - MARGIN, head_y - 3.0)?;

        for (i, r) in self.assignments.iter().take(MAX_ROWS).enumerate() {
            let y = head_y - 14.0 - i as f32 * 14.0;
            let mut label = format!("{} {}", r.date, r.title);
            if label.chars().count() > 18 {
                label = format!("{}…", label.chars().take(17).collect::<String>());
            }
            self.text(layer, font, &label, 9.0, x_date, y, &dark())?;
            self.text(
                layer,
                font,
                r.score.as_deref().unwrap_or("—"),
                9.0,
                x_score,
                y,
                &dark(),
            )?;
            self.text(
                layer,
                font,
                r.grade_level.as_deref().unwrap_or("—"),
                9.0,
                x_grade,
                y,
                &dark(),
            )?;
            self.text(layer, font, &r.correction_status, 9.0, x_corr, y, &dark())?;
        }
        if self.assignments.len() > MAX_ROWS {
            let y = head_y - 14.0 - MAX_ROWS as f32 * 14.0;
            self.text(
                layer,
                font,
                &format!("（其余 {} 次略）", self.assignments.len() - MAX_ROWS),
                9.0,
                x_date,
                y,
                &grey(),
            )?;
        }
        Ok(())
    }

    /// 报告顶部的总结论：六维综合得分 + 班内百分位。
    ///
    /// 措辞三档，避免"超过了 0% 的同学"这种反直觉表达：
    /// - 前列（100%）："综合表现位居班级最前列"
    /// - 靠后（0%）："综合表现仍需努力"
    /// - 中间：直说"超过了班内 xx% 的同学"
    ///
    /// **全班无可比同侪**（没人有成绩）时 `overall_percentile` 为 0，
    /// 此时只报绝对分、不报百分位——没依据的对比不如不写。
    fn composite_summary(&self) -> String {
        let score = self.dimensions.first().map(|d| d.weighted_score).unwrap_or(0.0);
        let pct = self
            .dimensions
            .first()
            .map(|d| d.overall_percentile)
            .unwrap_or(0.0);
        if pct <= 0.0 {
            format!("综合得分 {:.0} 分", score)
        } else if pct >= 100.0 {
            format!("综合得分 {:.0} 分 · 综合表现位居班级最前列", score)
        } else {
            format!("综合得分 {:.0} 分 · 超过了班内 {:.0}% 的同学", score, pct)
        }
    }

    /// 考试分数小节：期中 / 期末 / 模考逐次列出**分数**（不转等级）。
    ///
    /// 为什么用分数而不是等级：用户明确要求"期中期末用分数"。分数的信息量对家长
    /// 更高（能看出是 78还是 82，等级会把这个差别抹平），且单次考试分数是
    /// §"报告给单个学生看"场景下的正常呈现。分数旁并排给班均，方便看相对位置。
    ///
    /// 版面约束：单页 A4 要塞总评 + 作业明细 + 考试 + 雷达 + 明细表，
    /// 所以最多`MAX_ROWS` 次考试，超出用"（另有 N 次考试）"收尾。
    fn draw_exam_table(
        &self,
        layer: &PdfLayerReference,
        font: &IndirectFontRef,
        top_offset: f32,
    ) -> anyhow::Result<()> {
        const MAX_ROWS: usize = 4;
        let x_date = MARGIN;
        let x_label = MARGIN + 96.0;
        let x_score = MARGIN + 160.0;
        let x_avg = MARGIN + 232.0;

        self.text(layer, font, "考试分数", 13.0, x_date, y_from_top(top_offset), &accent())?;
        let head_y = y_from_top(top_offset + 15.0);
        self.text(layer, font, "日期", 9.5, x_date, head_y, &dark())?;
        self.text(layer, font, "类型", 9.5, x_label, head_y, &dark())?;
        self.text(layer, font, "我的分数", 9.5, x_score, head_y, &dark())?;
        self.text(layer, font, "班均", 9.5, x_avg, head_y, &dark())?;
        self.hline(layer, x_date, PAGE_W - MARGIN, head_y - 3.0)?;

        for (i, e) in self.exams.iter().take(MAX_ROWS).enumerate() {
            let y = head_y - 14.0 - i as f32 * 14.0;
            self.text(layer, font, &e.date, 9.0, x_date, y, &dark())?;
            self.text(layer, font, &e.label, 9.0, x_label, y, &dark())?;
            // 分数保留一位小数：整数会让人误以为精确到个位，其实原始分可能是 82.5
            self.text(
                layer,
                font,
                &format!("{:.1}", e.score),
                9.0,
                x_score,
                y,
                &dark(),
            )?;
            self.text(
                layer,
                font,
                &format!("{:.1}", e.class_avg),
                9.0,
                x_avg,
                y,
                &grey(),
            )?;
        }
        if self.exams.len() > MAX_ROWS {
            let y = head_y - 14.0 - MAX_ROWS as f32 * 14.0;
            self.text(
                layer,
                font,
                &format!("（另有 {} 次考试）", self.exams.len() - MAX_ROWS),
                9.0,
                x_date,
                y,
                &grey(),
            )?;
        }
        Ok(())
    }

    /// 根据 6 个维度的某种分数（个人分或班级平均）算出多边形顶点坐标（pt → mm）。
    fn data_vertices(
        &self,
        cx: f32,
        cy: f32,
        r: f32,
        pick: impl Fn(&DimensionData) -> f32,
    ) -> Vec<(Point, bool)> {
        self.dimensions
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let score = pick(d).clamp(0.0, 100.0);
                let (x, y) = polar_pt(cx, cy, r * score / 100.0, axis_angle(i));
                (Point::new(mm_of(x), mm_of(y)), false)
            })
            .collect()
    }

    /// 当 `warnings` 为空时，尝试依据维度数据自动生成一两条建议；
    /// 仍为空则返回空（调用方据此整块省略"注意事项"）。
    fn effective_warnings(&self) -> Vec<String> {
        if !self.warnings.is_empty() {
            return self.warnings.clone();
        }
        let mut idxs: Vec<usize> = (0..6).collect();
        idxs.sort_by(|&a, &b| {
            self.dimensions[a]
                .student_score
                .partial_cmp(&self.dimensions[b].student_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut out = Vec::new();
        for &i in idxs.iter().take(2) {
            let d = &self.dimensions[i];
            if d.student_score < 85.0 {
                out.push(format!(
                    "在「{}」方面仍有提升空间（当前 {} 分），建议针对性加强",
                    d.name,
                    d.student_score.round() as i32
                ));
            }
        }
        out
    }
}

// ---------- 顶层自由函数 ----------

/// 极坐标转直角坐标（pt）。`theta_rad` 为弧度，x 向右、y 向上（PDF 习惯）。
/// cos 给水平位移、sin 给垂直位移，乘半径加到圆心上即顶点。
fn polar_pt(cx: f32, cy: f32, radius: f32, theta_rad: f32) -> (f32, f32) {
    (cx + radius * theta_rad.cos(), cy + radius * theta_rad.sin())
}

/// 第 i 个轴的角度（弧度）：从正上方(90°)开始、顺时针每 60° 一个。
/// i=0 正上、i=1 右上、i=2 右下、i=3 正下、i=4 左下、i=5 左上，均匀环绕。
fn axis_angle(i: usize) -> f32 {
    let deg = 90.0 - (i as f32) * 60.0;
    deg * std::f32::consts::PI / 180.0
}

/// 估算一行文本的显示宽度（pt），用于换行与居中对齐。
/// 全角(1em≈字号) + 半角(0.5em)。
fn cjk_text_width(s: &str, font_size_pt: f32) -> f32 {
    s.chars()
        .map(|c| if c.is_ascii() { font_size_pt / 2.0 } else { font_size_pt })
        .sum()
}

/// 返回今天的本地日期字符串 YYYY-MM-DD（按北京时区 UTC+8 换算，不引入 chrono）。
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

/// 把从 1970-01-01 起的天数换算成公历 年/月/日（Howard Hinnant 经典算法）。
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
/// 网格浅灰
fn web_color() -> Color {
    Color::Rgb(Rgb::new(0.75, 0.75, 0.78, None))
}
/// 个人多边形浅蓝填充（无 alpha，靠重描网格透出）
fn student_fill() -> Color {
    Color::Rgb(Rgb::new(0.80, 0.88, 0.98, None))
}
/// 个人深蓝描边
fn student_edge() -> Color {
    Color::Rgb(Rgb::new(0.10, 0.35, 0.78, None))
}
/// 班级均值橙
fn class_edge() -> Color {
    Color::Rgb(Rgb::new(0.93, 0.55, 0.18, None))
}

/// 找出一个可嵌入的 CJK（中文）字体文件路径。
///
/// 优先级：项目根目录 `SourceHanSans-Regular.ttf` → 系统自带中文 TTF。
pub fn resolve_cjk_font_path() -> Option<String> {
    let root_font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("SourceHanSans-Regular.ttf");
    if root_font.exists() {
        return Some(root_font.to_string_lossy().into_owned());
    }
    const SYSTEM_FONTS: &[&str] = &[
        // Windows
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\hpsimplifiedhans-regular.ttf",
        "C:\\Windows\\Fonts\\simsunb.ttf",
        "C:\\Windows\\Fonts\\SimsunExtG.ttf",
        // Linux（fonts-noto-cjk / fonts-wqy-microhei）
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
        // macOS
        "/System/Library/Fonts/PingFang.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
    ];
    SYSTEM_FONTS
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|s| s.to_string())
}

/// 测试：生成样例 PDF 并核对雷达图绘制不报错。
#[cfg(test)]
mod tests {
    use super::*;

    /// 构建一份样本报告。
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
                weighted_score: 86.0,
                overall_percentile: 78.0,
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
            exams: vec![
                ExamScoreRow {
                    label: "期末考".into(),
                    date: "2026-01-15".into(),
                    score: 88.5,
                    class_avg: 79.2,
                    is_exam: true,
                },
                ExamScoreRow {
                    label: "模考".into(),
                    date: "2025-11-08".into(),
                    score: 82.0,
                    class_avg: 75.4,
                    is_exam: true,
                },
            ],
            assignments: vec![
                AssignmentScoreRow {
                    date: "2026-09-01".into(),
                    title: "第一单元练习".into(),
                    score: Some("92".into()),
                    grade_level: Some("优".into()),
                    correction_status: "已订正".into(),
                },
                AssignmentScoreRow {
                    date: "2026-09-08".into(),
                    title: "第二单元练习".into(),
                    score: Some("85".into()),
                    grade_level: Some("良".into()),
                    correction_status: "无需订正".into(),
                },
                AssignmentScoreRow {
                    date: "2026-09-15".into(),
                    title: "随堂测验".into(),
                    score: Some("58".into()),
                    grade_level: Some("待及格".into()),
                    correction_status: "待订正".into(),
                },
                AssignmentScoreRow {
                    date: "2026-09-22".into(),
                    title: "周末作业".into(),
                    score: None,
                    grade_level: None,
                    correction_status: "无需订正".into(),
                },
                AssignmentScoreRow {
                    date: "2026-09-29".into(),
                    title: "月考".into(),
                    score: Some("76".into()),
                    grade_level: Some("及格".into()),
                    correction_status: "已订正".into(),
                },
            ],
            warnings: vec!["第 3 单元错题较多，建议假期重点复习".into(), "有 2 次补交记录，下次注意按时完成".into()],
            // 样本里带上一段真实长度的寄语，好让排版自检看到「带寄语」的样子
            teacher_comment: "这个学期你在背诵和运算上都稳住了，错题本也坚持得很好；"
                .into(),
            trend_data: Vec::new(),
        }
    }

    fn first_available_font() -> Option<String> {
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
        sample_report()
            .generate(&font, out.to_str().unwrap())
            .expect("生成 PDF 失败");
        assert!(out.exists());
        eprintln!("生成的样例 PDF：{}", out.display());
    }

    /// 为人工核对版面，生成 3 份样本（全优生 / 有缺交生 / 中等生）到临时目录。
    /// 用 `pdftotext -layout <文件> -` 即可核对轴标签环绕、明细表位置、班均合理性等。
    #[test]
    fn export_three_samples_for_audit() {
        let Some(font) = first_available_font() else {
            eprintln!("未找到可用于测试的字体，跳过");
            return;
        };
        let names = ["提交率", "订正完成率", "成绩水平", "进步幅度", "作业规范度", "缺交控制"];

        // 1) 全优生：六维全满，班均高，无注意事项（验证整块省略）
        let all_a = build_dims(&names, [100.0; 6], [96.0, 95.0, 94.0, 93.0, 97.0, 96.0], [100.0; 6]);
        // 2) 有缺交生：提交率/缺交控制低，成绩中等，班均合理（非个位数）
        let absent = build_dims(
            &names,
            [60.0, 70.0, 75.0, 65.0, 80.0, 40.0],
            [92.0, 88.0, 82.0, 80.0, 90.0, 85.0],
            [30.0, 40.0, 55.0, 45.0, 70.0, 20.0],
        );
        // 3) 中等生：各项居中
        let mid = build_dims(
            &names,
            [85.0, 80.0, 78.0, 72.0, 88.0, 82.0],
            [90.0, 85.0, 83.0, 80.0, 89.0, 86.0],
            [60.0, 55.0, 65.0, 50.0, 75.0, 70.0],
        );
        // 4) 全优生但无注意事项（验证整块省略）
        let all_a_no_warn = build_dims_no_warn(
            &names,
            [100.0; 6],
            [96.0, 95.0, 94.0, 93.0, 97.0, 96.0],
            [100.0; 6],
        );

        let cases: &[(&str, SemesterReport)] = &[
            ("全优生", all_a),
            ("有缺交生", absent),
            ("中等生", mid),
            ("全优生_无注意", all_a_no_warn),
        ];
        let dir = std::env::temp_dir().join("hw_term_audit");
        let _ = std::fs::create_dir_all(&dir);
        for (tag, rep) in cases {
            let out = dir.join(format!("semester_{}.pdf", tag));
            rep.generate(&font, out.to_str().unwrap())
                .unwrap_or_else(|e| panic!("生成 {} 失败: {e}", tag));
            eprintln!("审计样本（{}）：{}", tag, out.display());
        }
    }

    /// 测试辅助：全优生但**无**注意事项，用于核对"空则整块省略（连标题都不画）"。
    fn build_dims_no_warn(
        names: &[&str; 6],
        student: [f32; 6],
        class_avg: [f32; 6],
        lead: [f32; 6],
    ) -> SemesterReport {
        let mut r = build_dims(names, student, class_avg, lead);
        r.warnings = Vec::new();
        r
    }

    /// 测试辅助：按给定数组组装六维 DimensionData 数组。
    fn build_dims(
        names: &[&str; 6],
        student: [f32; 6],
        class_avg: [f32; 6],
        lead: [f32; 6],
    ) -> SemesterReport {
        let dims: Vec<DimensionData> = names
            .iter()
            .enumerate()
            .map(|(i, n)| DimensionData {
                name: n.to_string(),
                student_score: student[i],
                class_avg: class_avg[i],
                lead_rate: lead[i],
                // 版面核对样本：给一组固定的综合分/百分位，让顶部总结论行有内容可看
                weighted_score: student[i] * 0.9 + 8.0,
                overall_percentile: lead[i],
            })
            .collect();
        SemesterReport {
            student_name: "示例学生".into(),
            student_id: "2026".into(),
            class_name: "示例班级".into(),
            semester: "2026 春季学期".into(),
            date: today_iso(),
            overall_comment: "本样本仅用于版面核对，数据由测试构造。".into(),
            dimensions: dims.try_into().unwrap(),
            exams: vec![
                ExamScoreRow {
                    label: "期末考".into(),
                    date: "2026-01-15".into(),
                    score: student[2],
                    class_avg: class_avg[2],
                    is_exam: true,
                },
                ExamScoreRow {
                    label: "模考".into(),
                    date: "2025-11-08".into(),
                    score: student[2] - 4.0,
                    class_avg: class_avg[2] - 3.0,
                    is_exam: true,
                },
            ],
            assignments: Vec::new(),
            warnings: vec!["示例注意事项：请保持作业节奏。".into()],
            teacher_comment: String::new(),
            trend_data: Vec::new(),
        }
    }
}
