//! # 分析报告聚合 + 文本渲染
//!
//! [`AnalysisReport`] 是整场考试的完整分析产物（serde 可序列化——JSON 导出、
//! 将来的单文件 HTML 报告、Tauri 界面都吃这一份结构），[`render_text`] 输出
//! 教师可读的纯文本报告（CLI 主输出）。

use serde::Serialize;

use crate::ctt::{analyze as ctt_analyze, CttItem, Reliability};
use crate::descriptive::{describe, DescriptiveStats, Thresholds};
use crate::distractor::{analyze_all, DistractorReport};
use crate::import::{ExamData, ImportIssue};
use crate::sp::{analyze as sp_analyze, SpAnalysis, SpStudent, Zone};
use crate::standard::{batch as standard_batch, StandardScores};
use crate::MIN_RELIABLE_N;

/// 一名学生的个体报告切片。
#[derive(Debug, Clone, Serialize)]
pub struct StudentReport {
    pub code: String,
    pub name: String,
    pub class: String,
    /// 原始总分（逐题合计）。
    pub total: f32,
    #[serde(flatten)]
    pub scores: StandardScores,
    /// S-P 六区诊断（code）。
    pub sp_zone: String,
    pub sp_caution: f32,
}

/// 整场考试的完整分析。
#[derive(Debug, Clone, Serialize)]
pub struct AnalysisReport {
    pub title: String,
    pub full_score: f32,
    pub thresholds: Thresholds,
    pub n_total: usize,
    pub n_present: usize,
    pub n_absent: usize,
    /// 缺考名单（学号 姓名）。
    pub absentees: Vec<String>,
    /// 数据质量告警（重复学号 / 总分不一致 / 选项异常 …）。
    pub issues: Vec<ImportIssue>,
    pub descriptive: DescriptiveStats,
    pub items: Vec<CttItem>,
    pub reliability: Reliability,
    pub distractors: Vec<DistractorReport>,
    pub students: Vec<StudentReport>,
    #[serde(flatten)]
    pub sp: SpAnalysis,
}

impl AnalysisReport {
    /// 从清洗后的考试数据聚合出完整报告。
    pub fn build(data: &ExamData, title: &str, th: &Thresholds) -> crate::GaResult<Self> {
        let present: Vec<&crate::import::StudentRow> =
            data.students.iter().filter(|s| !s.absent).collect();
        let totals: Vec<f32> = present.iter().map(|s| s.answers.iter().map(|a| a.score).sum()).collect();

        let descriptive = describe(&totals, data.spec.full_score, th)?;
        let (items, reliability) = ctt_analyze(data);

        // 干扰项分析需要按客观题顺序取原始作答（列号与 data.items 对齐）
        let mut raws_by_item: Vec<Vec<Option<String>>> = Vec::new();
        for (col, meta) in data.items.iter().enumerate() {
            if matches!(meta.kind, crate::import::ItemKind::Objective { .. }) {
                raws_by_item.push(
                    present
                        .iter()
                        .map(|s| {
                            let raw = &s.answers[col].raw;
                            if raw.is_empty() { None } else { Some(raw.to_uppercase()) }
                        })
                        .collect(),
                );
            }
        }
        let distractors = analyze_all(data, &raws_by_item);

        let sp = sp_analyze(data)?;
        let standards = standard_batch(&totals);
        let sp_by_code: std::collections::BTreeMap<&str, &SpStudent> =
            sp.students.iter().map(|s| (s.code.as_str(), s)).collect();

        let students = present
            .iter()
            .zip(standards)
            .map(|(s, sc)| {
                let spd = sp_by_code.get(s.code.as_str());
                StudentReport {
                    code: s.code.clone(),
                    name: s.name.clone(),
                    class: s.class.clone(),
                    total: s.answers.iter().map(|a| a.score).sum(),
                    scores: sc,
                    sp_zone: spd.map(|d| d.zone.code().to_string()).unwrap_or_default(),
                    sp_caution: spd.map(|d| d.caution).unwrap_or(0.0),
                }
            })
            .collect();

        Ok(AnalysisReport {
            title: title.to_string(),
            full_score: data.spec.full_score,
            thresholds: *th,
            n_total: data.students.len(),
            n_present: present.len(),
            n_absent: data.n_absent(),
            absentees: data
                .students
                .iter()
                .filter(|s| s.absent)
                .map(|s| format!("{} {}", s.code, s.name))
                .collect(),
            issues: data.issues.clone(),
            descriptive,
            items,
            reliability,
            distractors,
            students,
            sp,
        })
    }

    /// 教师可读的纯文本报告（CLI 主输出）。
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        let d = &self.descriptive;
        let nl = |s: &mut String| s.push('\n');

        out.push_str(&format!("═══ 成绩分析：{}（满分 {:.0}）═══\n", self.title, self.full_score));
        out.push_str(&format!(
            "应考 {} · 实考 {} · 缺考 {}\n",
            self.n_total, self.n_present, self.n_absent
        ));
        if !self.absentees.is_empty() {
            out.push_str(&format!("缺考：{}\n", self.absentees.join("；")));
        }
        nl(&mut out);

        // ── 描述统计 ──
        out.push_str("── 描述统计 ──\n");
        out.push_str(&format!(
            "均分 {:.2} · 中位数 {:.2} · 众数 {}\n",
            d.mean,
            d.median,
            d.mode.map(|m| format!("{m:.2}")).unwrap_or_else(|| "—".into())
        ));
        out.push_str(&format!(
            "最高 {:.1} · 最低 {:.1} · 全距 {:.1}\n",
            d.max, d.min, d.range
        ));
        out.push_str(&format!(
            "标准差 {:.2} · 方差 {:.2} · CV {:.1}%\n",
            d.std_dev, d.variance, d.cv
        ));
        out.push_str(&format!(
            "Q1 {:.1} / Q2 {:.1} / Q3 {:.1} · IQR {:.1}\n",
            d.q1, d.q2, d.q3, d.iqr
        ));
        out.push_str(&format!(
            "偏度 {:+.2}（{}）· 峰度 {:+.2}\n",
            d.skewness,
            if d.skewness < -0.5 {
                "高分堆积，卷子偏易"
            } else if d.skewness > 0.5 {
                "低分堆积，卷子偏难"
            } else {
                "分布基本对称"
            },
            d.kurtosis
        ));
        out.push_str(&format!(
            "及格率 {:.1}%（线 {:.0}）· 良好率 {:.1}%（线 {:.0}）· 优秀率 {:.1}%（线 {:.0}）\n",
            d.pass_rate, self.thresholds.pass, d.good_rate, self.thresholds.good, d.excellent_rate, self.thresholds.excellent
        ));
        let band_line: Vec<String> = d.bands.iter().map(|b| format!("{}:{}", b.label, b.count)).collect();
        out.push_str(&format!("分数段：{}\n", band_line.join("  ")));
        nl(&mut out);

        // ── 信度 ──
        out.push_str("── 信度 ──\n");
        match self.reliability.cronbach_alpha {
            Some(a) => {
                let kr = self.reliability.kr20.map(|k| format!(" · KR-20 {k:.3}")).unwrap_or_default();
                out.push_str(&format!(
                    "Cronbach α = {a:.3}{kr}（{}）\n",
                    self.reliability.interpretation
                ));
            }
            None => out.push_str(&format!("Cronbach α：{}\n", self.reliability.interpretation)),
        }
        if !self.reliability.note.is_empty() {
            out.push_str(&format!("⚠ {}\n", self.reliability.note));
        }
        nl(&mut out);

        // ── 题目质量（CTT）──
        out.push_str("── 题目质量（P 难度 · D 区分度 · r_pb 修正点二列）──\n");
        out.push_str(&format!(
            "{:<8} {:>6} {:>6} {:>7} {:>6} {:>4}  {}\n",
            "题号", "P", "D", "r_pb", "omit", "n", "建议"
        ));
        for it in &self.items {
            let d_str = it
                .disc_d
                .map(|v| format!("{v:+.2}"))
                .unwrap_or_else(|| "—".into());
            let pb = it.point_biserial.map(|v| format!("{v:+.2}")).unwrap_or_else(|| "—".into());
            let omit = it.omit_rate.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into());
            let flag = if it.negative_disc { " ⚠负区分" } else { "" };
            let mut line = format!(
                "{:<8} {:>6.2} {:>6} {:>7} {:>6} {:>4}  {}{}",
                it.label, it.p_value, d_str, pb, omit, it.n_valid, it.advice.as_str(), flag
            );
            if !it.reliable {
                line.push_str(&format!("（n<{MIN_RELIABLE_N}，仅供参考）"));
            } else if it.preliminary {
                line.push_str("（初步结果）");
            }
            out.push_str(&line);
            out.push('\n');
        }
        let negatives: Vec<&CttItem> = self.items.iter().filter(|i| i.negative_disc).collect();
        if !negatives.is_empty() {
            out.push('\n');
            out.push_str("⚠⚠ 负区分度警报（低分组答对比高分组还多——先查答案与题面！）\n");
            for it in negatives {
                out.push_str(&format!(
                    "  {}：D={:+.2}，P={:.2}，n={}\n",
                    it.label,
                    it.disc_d.unwrap_or(0.0),
                    it.p_value,
                    it.n_valid
                ));
            }
        }
        nl(&mut out);

        // ── 干扰项分析 ──
        let with_findings: Vec<&DistractorReport> =
            self.distractors.iter().filter(|r| !r.findings.is_empty()).collect();
        if !with_findings.is_empty() {
            out.push_str("── 干扰项分析 ──\n");
            for r in with_findings {
                out.push_str(&format!("{}（n={}，omit {}）\n", r.label, r.n_valid, r.omit_count));
                for f in &r.findings {
                    out.push_str(&format!("  · {f}\n"));
                }
            }
            nl(&mut out);
        }

        // ── S-P 表 ──
        out.push_str("── S-P 表 ──\n");
        out.push_str(&format!("{}\n", self.sp.disparity_note));
        let starred: Vec<&crate::sp::SpStudent> =
            self.sp.students.iter().filter(|s| s.starred).collect();
        if !starred.is_empty() {
            let names: Vec<String> = starred
                .iter()
                .map(|s| format!("{}（{:.2}）", s.code, s.caution))
                .collect();
            out.push_str(&format!("⚠ 需特别关注（MCI > 0.5）：{}\n", names.join("；")));
        }
        let special: Vec<&crate::sp::SpStudent> = self
            .sp
            .students
            .iter()
            .filter(|s| matches!(s.zone, Zone::APrime | Zone::CPrime))
            .collect();
        if !special.is_empty() {
            out.push('\n');
            out.push_str("最有价值的两类发现（只看总分看不出来的）：\n");
            for s in &special {
                out.push_str(&format!(
                    "  {} {}：{:.0} 分（答对率 {:.0}%）——{}\n",
                    s.code,
                    s.name,
                    s.score,
                    s.rate * 100.0,
                    s.zone.as_str()
                ));
            }
        }
        nl(&mut out);

        // ── 个体分数（原始分 + T 分数）──
        out.push_str("── 个体分数（原始 / T / PR / 标准九 / S-P 区）──\n");
        for s in &self.students {
            out.push_str(&format!(
                "{:<10} {:<6} 总分 {:>6.1}  T {:>5.1}  PR {:>5.1}  九分 {}  {}\n",
                s.code, if s.name.is_empty() { "—" } else { &s.name }, s.total,
                s.scores.t, s.scores.percentile, s.scores.stanine, s.sp_zone
            ));
        }
        nl(&mut out);

        // ── 数据质量 ──
        if !self.issues.is_empty() {
            out.push_str("── 数据质量告警 ──\n");
            for i in &self.issues {
                out.push_str(&format!("· [{}] {}\n", i.kind, i.detail));
            }
        }
        out
    }
}
