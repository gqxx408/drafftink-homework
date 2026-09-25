//! 动态预警规则引擎：规则以 JSON 形式存于 SQLite（warning_rules 表），可运行时增改。
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::{
    AlertStatus, ScoreRecord, Severity, StudentProfile, Subject, TeacherNote, UserId, Warning,
};
use crate::store::Store;

/// 规则逻辑组合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Logic {
    And,
    Or,
}

/// 单条规则条件（可递归组合）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RuleCondition {
    /// 成绩下滑：某科（subject 为 None 表示任意科）在窗口内存在超过 threshold 的连续下滑。
    ScoreDrop {
        #[serde(default)]
        subject: Option<Subject>,
        threshold: f32,
        consecutive: usize,
    },
    /// 缺交次数：某科的缺交（笔记标记「缺交」）次数。
    MissingCount {
        #[serde(default)]
        subject: Option<Subject>,
        count: usize,
    },
    /// 条件组合。
    Composite {
        conditions: Vec<RuleCondition>,
        logic: Logic,
    },
}

/// 一条可配置的预警规则。
/// id 允许缺省（由服务端生成）；其余字段给出与建表 DDL 一致的默认值，
/// 便于 POST /api/rules 只带最小字段也能创建。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarningRule {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub conditions: Vec<RuleCondition>,
    /// 规则评估的时间窗口（小时），仅统计该窗口内的记录。
    #[serde(default = "default_window")]
    pub time_window_hours: i64,
    #[serde(default)]
    pub severity: Severity,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_window() -> i64 {
    336
}

fn default_enabled() -> bool {
    true
}

/// 评估上下文：一次评估中用到的、按窗口过滤后的数据。
struct Ctx<'a> {
    profile: &'a StudentProfile,
    notes: &'a [TeacherNote],
    window_start: DateTime<Utc>,
}

/// 核心函数：对某学生按给定规则评估，返回生成的 Warning 列表。
pub async fn eval_rules(
    store: &dyn Store,
    student_id: &str,
    rules: &[WarningRule],
) -> Vec<Warning> {
    let mut out = Vec::new();
    let profile = match store.get_profile(student_id).await {
        Ok(Some(p)) => p,
        _ => return out,
    };
    // 规则评估需要看到全部笔记，因此以 Admin 身份读取。
    let notes = store
        .get_notes(student_id, &UserId("system".to_string()), &crate::models::Role::Admin)
        .await
        .unwrap_or_default();

    let now = Utc::now();
    for rule in rules.iter().filter(|r| r.enabled) {
        if rule.conditions.is_empty() {
            continue;
        }
        let ctx = Ctx {
            profile: &profile,
            notes: &notes,
            window_start: now - Duration::hours(rule.time_window_hours.max(0)),
        };
        let (matched, signals) = eval_condition_set(&rule.conditions, &ctx);
        if matched {
            out.push(Warning {
                id: gen_id("warn"),
                student_id: student_id.to_string(),
                rule_id: Some(rule.id.clone()),
                signals,
                severity: rule.severity,
                status: AlertStatus::Open,
                created_at: now.to_rfc3339(),
                acknowledged_by: None,
            });
        }
    }
    out
}

/// 顶层视为对全部 conditions 做 And。
fn eval_condition_set(conditions: &[RuleCondition], ctx: &Ctx) -> (bool, Vec<String>) {
    let mut matched = true;
    let mut signals = Vec::new();
    for cond in conditions {
        let (ok, sig) = eval_condition(cond, ctx);
        if ok {
            signals.extend(sig);
        }
        matched = matched && ok;
    }
    (matched, signals)
}

fn eval_condition(cond: &RuleCondition, ctx: &Ctx) -> (bool, Vec<String>) {
    match cond {
        RuleCondition::ScoreDrop {
            subject,
            threshold,
            consecutive,
        } => eval_score_drop(*subject, *threshold, *consecutive, ctx),
        RuleCondition::MissingCount { subject, count } => eval_missing(*subject, *count, ctx),
        RuleCondition::Composite { conditions, logic } => {
            let results: Vec<(bool, Vec<String>)> =
                conditions.iter().map(|c| eval_condition(c, ctx)).collect();
            match logic {
                Logic::And => {
                    let ok = results.iter().all(|(m, _)| *m);
                    let sig = results.into_iter().flat_map(|(_, s)| s).collect();
                    (ok, sig)
                }
                Logic::Or => {
                    let ok = results.iter().any(|(m, _)| *m);
                    let sig: Vec<String> = results
                        .into_iter()
                        .filter(|(m, _)| *m)
                        .flat_map(|(_, s)| s)
                        .collect();
                    (ok, if ok { sig } else { Vec::new() })
                }
            }
        }
    }
}

/// 成绩下滑：在窗口内、目标学科的历史中，存在 ≥consecutive 段连续下滑且每段都超过 threshold。
/// 命中时信号会点名「最近一次下滑」是哪次作业、得几分、较上次跌了多少。
fn eval_score_drop(
    subject: Option<Subject>,
    threshold: f32,
    consecutive: usize,
    ctx: &Ctx,
) -> (bool, Vec<String>) {
    if consecutive == 0 {
        return (false, Vec::new());
    }
    // 收集要考察的成绩序列（按日期升序，取窗口内，subject 过滤）。
    // 每科记：连续下滑次数 + 最近一次下滑的(上一档, 当前档)两条记录，供 reason 点名。
    // 用局部类型别名让"学科 + 次数 + 两条记录"不因过长的元组类型触发 clippy::type_complexity。
    type SubjectGap<'a> = (Subject, usize, Option<(&'a ScoreRecord, &'a ScoreRecord)>);
    let mut matched_subjects: Vec<SubjectGap<'_>> = Vec::new();
    for (sub, history) in &ctx.profile.scores {
        if let Some(s) = subject {
            if s != *sub {
                continue;
            }
        }
        let in_window: Vec<_> = history
            .records
            .iter()
            .filter(|r| date_in_window(&r.date, ctx.window_start))
            .collect();
        if in_window.len() < consecutive + 1 {
            continue;
        }
        // 统计连续下滑次数（每段即相邻两次比较），并追记最近一次下滑的具体两条记录
        let mut best = 0usize;
        let mut run = 0usize;
        let mut last_decline: Option<(&ScoreRecord, &ScoreRecord)> = None;
        for w in in_window.windows(2) {
            if w[1].score < w[0].score - threshold {
                run += 1;
                best = best.max(run);
                last_decline = Some((w[0], w[1]));
            } else {
                run = 0;
            }
        }
        if best >= consecutive {
            matched_subjects.push((*sub, best, last_decline));
        }
    }

    if matched_subjects.is_empty() {
        (false, Vec::new())
    } else {
        let signals = matched_subjects
            .iter()
            .map(|(sub, best, pair)| match pair {
                // 能认出具体作业就点名（如「作业 hw_05 得分 50，较上次下滑 28 分」）
                Some((prev, later)) if !later.assignment_id.is_empty() => {
                    format!("作业 {} 得分 {}，较上次下滑 {} 分",
                        later.assignment_id, later.score, prev.score - later.score)
                }
                // 兜底：作业标识缺失时退回按学科汇总的说法
                _ => {
                    format!("{sub} 在窗口内连续下滑 {best} 次，每段超过 {threshold} 分")
                }
            })
            .collect();
        (true, signals)
    }
}

/// 缺交次数：窗口内内容标记「缺交」的笔记数量。
fn eval_missing(subject: Option<Subject>, count: usize, ctx: &Ctx) -> (bool, Vec<String>) {
    let missed = ctx
        .notes
        .iter()
        .filter(|n| {
            rfc_in_window(&n.timestamp, ctx.window_start)
                && n.content.contains("缺交")
                && subject.is_none_or(|s| s == n.subject)
        })
        .count();
    if missed >= count {
        let detail = match subject {
            Some(s) => format!("最近窗口内 {s} 缺交作业 {missed} 次（阈值 {count}）"),
            None => format!("最近窗口内缺交作业 {missed} 次（阈值 {count}）"),
        };
        (true, vec![detail])
    } else {
        (false, Vec::new())
    }
}

/// 判断 rfc3339 时间戳是否在窗口内（>= window_start）。
fn rfc_in_window(ts: &str, window_start: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(ts)
        .map(|t| t.with_timezone(&Utc) >= window_start)
        .unwrap_or(true)
}

/// 判断日期（YYYY-MM-DD）是否在窗口内。
fn date_in_window(date: &str, window_start: DateTime<Utc>) -> bool {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default())
        .map(|n| n.and_utc() >= window_start)
        .unwrap_or(true)
}

/// 生成简单时间戳序号 id。
pub(crate) fn gen_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}-{nanos}")
}