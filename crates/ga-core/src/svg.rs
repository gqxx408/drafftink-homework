//! # 手写 SVG 图（设计方案 §六）
//!
//! 图表全部是**内联 SVG 字符串**，无任何图表库依赖、无 CDN——这正是将来
//! 单文件 HTML 报告（G6）自包含的前提。直方图这类简单图形手写反而更可控。
//!
//! 清单里最值钱的两张：
//! 1. **分数段直方图（叠加正态曲线）**——看分布形态；
//! 2. **难度-区分度散点图**——一眼看出哪些题「太难且无区分」该淘汰、
//!    「太易且无区分」该加难度。

use crate::descriptive::{DescriptiveStats, ScoreBand};
use crate::ctt::CttItem;

const W: f32 = 640.0;
const H: f32 = 360.0;
const PAD_L: f32 = 44.0;
const PAD_B: f32 = 30.0;
const PAD_T: f32 = 16.0;

/// 颜色（内联，不依赖外部 CSS）。
const AXIS: &str = "#9aa3b2";
const BAR: &str = "#4c8dff";
const CURVE: &str = "#ff5c5c";
const TEXT: &str = "#e6e8ee";

/// 分数段直方图（叠加同均值方差的正态曲线，按段宽缩放到频数）。
pub fn histogram_svg(d: &DescriptiveStats, full_score: f32) -> String {
    let bands: &[ScoreBand] = &d.bands;
    let max_count = bands.iter().map(|b| b.count).max().unwrap_or(1).max(1) as f32;
    let plot_w = W - PAD_L - 16.0;
    let plot_h = H - PAD_B - PAD_T;
    let band_w = plot_w / bands.len() as f32;

    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {W:.0} {H:.0}\" font-family=\"sans-serif\" font-size=\"11\">"
    ));
    s.push_str(&format!("<rect width=\"{W:.0}\" height=\"{H:.0}\" fill=\"#14161a\"/>"));

    // y 轴刻度（5 格）
    for g in 0..=4u32 {
        let y = PAD_T + plot_h * g as f32 / 4.0;
        let count = max_count * (4 - g) as f32 / 4.0;
        s.push_str(&format!(
            "<line x1=\"{PAD_L}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"#2c3140\" stroke-width=\"1\"/>",
            W - 16.0
        ));
        s.push_str(&format!(
            "<text x=\"{:.0}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"end\">{:.0}</text>",
            PAD_L - 4.0, y + 3.5, count
        ));
    }

    // 柱
    for (i, b) in bands.iter().enumerate() {
        let h = plot_h * b.count as f32 / max_count;
        let x = PAD_L + i as f32 * band_w;
        let y = PAD_T + plot_h - h;
        s.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{:.1}\" height=\"{h:.1}\" fill=\"{BAR}\" opacity=\"0.85\" rx=\"2\"/>",
            band_w - 4.0
        ));
        if b.count > 0 {
            s.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{TEXT}\" text-anchor=\"middle\">{}</text>",
                x + band_w / 2.0, y - 3.0, b.count
            ));
        }
        // x 轴标签（隔一个标，防重叠）
        if i % 2 == 0 || i == bands.len() - 1 {
            let lx = x + band_w / 2.0;
            s.push_str(&format!(
                "<text x=\"{lx:.1}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"middle\">{}</text>",
                H - 10.0, b.label
            ));
        }
    }

    // 正态曲线：按段中心取 pdf，缩放到「期望频数」
    if d.std_dev > 0.0 {
        let mut pts = String::new();
        let steps = 120;
        for k in 0..=steps {
            let x_val = full_score * k as f32 / steps as f32;
            let z = (x_val - d.mean) / d.std_dev;
            let pdf = (-0.5 * z * z).exp() / (d.std_dev * (2.0 * std::f32::consts::PI).sqrt());
            // 期望频数 = N·段宽·pdf；与柱同一坐标
            let expected = d.n as f32 * (full_score / bands.len() as f32) * pdf;
            let y = PAD_T + plot_h - plot_h * expected / max_count;
            let px = PAD_L + plot_w * k as f32 / steps as f32;
            pts.push_str(&format!("{:.1},{:.1} ", px, y.min(PAD_T + plot_h)));
        }
        s.push_str(&format!(
            "<polyline points=\"{pts}\" fill=\"none\" stroke=\"{CURVE}\" stroke-width=\"1.6\"/>"
        ));
    }

    // 轴
    s.push_str(&format!(
        "<line x1=\"{PAD_L}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{AXIS}\"/>",
        PAD_T + plot_h, W - 16.0, PAD_T + plot_h
    ));
    s.push_str("</svg>");
    s
}

/// 难度-区分度散点图。
///
/// x = 难度 P（0 太难 ←→ 1 太易），y = 区分度 D。参考线：P∈[0.3,0.85] 适宜带、
/// D≥0.3 优良、D<0.2 需修订；**负区分度点红色**（最强警报）。
pub fn scatter_svg(items: &[CttItem]) -> String {
    let plot_w = W - PAD_L - 16.0;
    let plot_h = H - PAD_B - PAD_T;
    let x_of = |p: f32| PAD_L + p.clamp(0.0, 1.0) * plot_w;
    // y 轴：D ∈ [-0.2, 0.8]
    const Y_LO: f32 = -0.2;
    const Y_HI: f32 = 0.8;
    let y_of = |d: f32| PAD_T + plot_h * (1.0 - (d - Y_LO) / (Y_HI - Y_LO));

    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {W:.0} {H:.0}\" font-family=\"sans-serif\" font-size=\"11\">"
    ));
    s.push_str(&format!("<rect width=\"{W:.0}\" height=\"{H:.0}\" fill=\"#14161a\"/>"));

    // 适宜带 P∈[0.3,0.85]
    let bx0 = x_of(0.3);
    let bx1 = x_of(0.85);
    s.push_str(&format!(
        "<rect x=\"{bx0:.1}\" y=\"{PAD_T}\" width=\"{:.1}\" height=\"{plot_h:.1}\" fill=\"#8ce99a\" opacity=\"0.07\"/>",
        bx1 - bx0
    ));

    // 网格与 y 刻度（D = -0.2..0.8 每 0.2）
    let mut g = Y_LO;
    while g <= Y_HI + 1e-6 {
        let y = y_of(g);
        s.push_str(&format!(
            "<line x1=\"{PAD_L}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"#2c3140\"/>",
            W - 16.0
        ));
        s.push_str(&format!(
            "<text x=\"{:.0}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"end\">{g:+.1}</text>",
            PAD_L - 4.0, y + 3.5
        ));
        g += 0.2;
    }
    // D=0 基线加粗（负区分度在其下）
    s.push_str(&format!(
        "<line x1=\"{PAD_L}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#ff5c5c\" stroke-dasharray=\"4 3\" opacity=\"0.6\"/>",
        y_of(0.0), W - 16.0, y_of(0.0)
    ));
    // x 刻度
    for p in [0.0f32, 0.2, 0.3, 0.5, 0.7, 0.85, 1.0] {
        let x = x_of(p);
        s.push_str(&format!(
            "<text x=\"{x:.1}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"middle\">{p:.2}</text>",
            H - 10.0
        ));
    }

    // 点 + 标签
    for it in items {
        let d = it.disc_d.unwrap_or(0.0);
        let cx = x_of(it.p_value);
        let cy = y_of(d);
        let (color, r) = if it.negative_disc {
            ("#ff5c5c", 5.0)
        } else if !it.reliable {
            ("#9aa3b2", 3.0) // 不可靠题灰色小点
        } else if it.advice == crate::ctt::Advice::Keep {
            ("#8ce99a", 4.0)
        } else {
            ("#ffd166", 4.0)
        };
        s.push_str(&format!(
            "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r}\" fill=\"{color}\" opacity=\"0.9\"/>"
        ));
        s.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{TEXT}\" font-size=\"9\" text-anchor=\"middle\">{}</text>",
            cx, cy - 7.0, it.label
        ));
    }

    // 图例
    s.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"#8ce99a\">● 保留</text>",
        W - 150.0, PAD_T + 10.0
    ));
    s.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"#ffd166\">● 待修订</text>",
        W - 150.0, PAD_T + 26.0
    ));
    s.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"#ff5c5c\">● 负区分度</text>",
        W - 150.0, PAD_T + 42.0
    ));
    s.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{AXIS}\">● n&lt;30 仅参考</text>",
        W - 150.0, PAD_T + 58.0
    ));

    // 轴
    s.push_str(&format!(
        "<line x1=\"{PAD_L}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{AXIS}\"/>",
        PAD_T + plot_h, W - 16.0, PAD_T + plot_h
    ));
    s.push_str(&format!(
        "<line x1=\"{PAD_L}\" y1=\"{PAD_T}\" x2=\"{PAD_L}\" y2=\"{:.1}\" stroke=\"{AXIS}\"/>",
        PAD_T + plot_h
    ));
    s.push_str("</svg>");
    s
}

/// T 分数成长曲线（G7）：多考次折线，点标 T 值；横轴按考试日期升序。
pub fn growth_curve_svg(points: &[crate::store::GrowthPoint]) -> String {
    if points.is_empty() {
        return "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 640 360\"><text x=\"320\" y=\"180\" fill=\"#9aa3b2\" text-anchor=\"middle\">暂无考次数据</text></svg>".into();
    }
    let plot_w = W - PAD_L - 16.0;
    let plot_h = H - PAD_B - PAD_T;
    // T 分数量程：数据范围外扩 5 分，并夹到合理区间 [20, 90]
    let ts: Vec<f32> = points.iter().map(|p| p.t_score.unwrap_or(50.0)).collect();
    let t_min = (ts.iter().cloned().fold(f32::MAX, f32::min) - 5.0).max(20.0);
    let t_max = (ts.iter().cloned().fold(f32::MIN, f32::max) + 5.0).min(90.0);
    let x_of = |i: usize| -> f32 {
        if points.len() == 1 {
            PAD_L + plot_w / 2.0
        } else {
            PAD_L + plot_w * i as f32 / (points.len() - 1) as f32
        }
    };
    let y_of = |t: f32| PAD_T + plot_h * (1.0 - (t.clamp(t_min, t_max) - t_min) / (t_max - t_min));

    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {W:.0} {H:.0}\" font-family=\"sans-serif\" font-size=\"11\">"
    ));
    s.push_str(&format!("<rect width=\"{W:.0}\" height=\"{H:.0}\" fill=\"#14161a\"/>"));
    // 网格（T = 20..90 每 10）
    let mut g = (t_min / 10.0).floor() * 10.0;
    while g <= t_max {
        let y = y_of(g);
        s.push_str(&format!(
            "<line x1=\"{PAD_L}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"#2c3140\"/>",
            W - 16.0
        ));
        s.push_str(&format!(
            "<text x=\"{:.0}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"end\">T {:.0}</text>",
            PAD_L - 4.0, y + 3.5, g
        ));
        g += 10.0;
    }
    // 折线
    let pts: String = ts
        .iter()
        .enumerate()
        .map(|(i, &t)| format!("{:.1},{:.1} ", x_of(i), y_of(t)))
        .collect();
    s.push_str(&format!(
        "<polyline points=\"{pts}\" fill=\"none\" stroke=\"{BAR}\" stroke-width=\"2\"/>"
    ));
    for (i, p) in points.iter().enumerate() {
        let t = ts[i];
        let (cx, cy) = (x_of(i), y_of(t));
        s.push_str(&format!(
            "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"4\" fill=\"{CURVE}\"/>"
        ));
        s.push_str(&format!(
            "<text x=\"{cx:.1}\" y=\"{:.1}\" fill=\"{TEXT}\" text-anchor=\"middle\">{t:.1}</text>",
            cy - 8.0
        ));
        // 横轴标签：日期（MM-DD）+ 考试短名
        let short: String = p.exam_name.chars().take(6).collect();
        s.push_str(&format!(
            "<text x=\"{cx:.1}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"middle\">{}</text>",
            H - 24.0,
            esc_svg_text(&p.date[5..])
        ));
        s.push_str(&format!(
            "<text x=\"{cx:.1}\" y=\"{:.1}\" fill=\"{AXIS}\" text-anchor=\"middle\">{}</text>",
            H - 10.0,
            esc_svg_text(&short)
        ));
    }
    s.push_str("</svg>");
    s
}

/// SVG 文本转义（考试名可能含 <>&）。
fn esc_svg_text(x: &str) -> String {
    x.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_strings_are_wellformed_enough() {
        let d = crate::descriptive::describe(
            &[30.0, 45.0, 55.0, 60.0, 65.0, 70.0, 75.0, 85.0, 95.0],
            100.0,
            &Default::default(),
        )
        .unwrap();
        let h = histogram_svg(&d, 100.0);
        assert!(h.starts_with("<svg"));
        assert!(h.ends_with("</svg>"));
        assert!(h.contains("<rect"));
        assert!(h.contains("polyline"), "应有正态曲线");

        let ctt = crate::ctt::CttItem {
            label: "T1".into(),
            kind: "objective".into(),
            n_valid: 40,
            reliable: true,
            preliminary: false,
            p_value: 0.7,
            disc_d: Some(0.35),
            point_biserial: Some(0.5),
            negative_disc: false,
            omit_rate: Some(0.02),
            mean_score: 1.4,
            max_score: 2.0,
            advice: crate::ctt::Advice::Keep,
        };
        let sc = scatter_svg(&[ctt]);
        assert!(sc.starts_with("<svg"));
        assert!(sc.ends_with("</svg>"));
        assert!(sc.contains("circle"));
        assert!(sc.contains("T1"));
    }
}
