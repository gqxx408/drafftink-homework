//! 事件总线：领域事件的发布与异步消费，负责把事件聚合进 SQLite 并驱动规则引擎。
use anyhow::Result as AResult;
use chrono::Utc;
use tokio::sync::mpsc;
use tracing::Instrument;

use crate::models::{
    AlertStatus, DomainEvent, DocId, ScoreRecord, StudentId, StudentProfile, Subject,
    TeacherNote, UserId, Visibility, Warning, WhiteboardRecord,
};
use crate::rules::{eval_rules, gen_id};
use crate::store::{SharedStore, Store, today};
use crate::trace::{CURRENT_TRACE, trace_from_event};
use crate::warning_model::{
    ClassStats, EvalResult, ScoreRecord as ModelScoreRecord, WarningKind, WorkType,
    class_stats_from_percentages, evaluate_warning,
};

/// 总线消息：领域事件 + 溯源元数据。
///
/// 事件总线是独立消费任务，trace span 不会跨任务自动继承；为让预警日志
/// 带上 `trace_id/event_id`，必须在发布侧把溯源信息随事件一起投递，消费端
/// 用 `CURRENT_TRACE`（task-local）+ 溯源 span 恢复上下文，从而"老师点保存
/// → 落库 → 预警"整条链在日志里可串联。
pub struct BusEvent {
    pub event: DomainEvent,
    pub trace_id: String,
    pub event_id: String,
}

/// 事件总线：持有发送端，多个子套件可共享并发布事件。
#[derive(Clone)]
pub struct EventBus {
    tx: mpsc::Sender<BusEvent>,
}

impl EventBus {
    /// 创建事件总线，返回发送端（EventBus）与接收端。
    pub fn new() -> (Self, mpsc::Receiver<BusEvent>) {
        let (tx, rx) = mpsc::channel::<BusEvent>(1024);
        (Self { tx }, rx)
    }

    /// 发布一个事件；未显式提供溯源信息时为它新建一条 trace/event id。
    pub fn publish(&self, event: DomainEvent) -> AResult<()> {
        self.publish_with_trace(event, &current_or_new_trace(), &gen_id("ev"))
    }

    /// 发布一个事件并**显式携带溯源信息**（P2P/HTTP 链路复用来源 trace_id 的关键）。
    ///
    /// `trace_id`：来源事件的溯源链 id；`event_id`：来源事件/请求标识。
    pub fn publish_with_trace(&self, event: DomainEvent, trace_id: &str, event_id: &str) -> AResult<()> {
        self.tx.try_send(BusEvent {
            event,
            trace_id: trace_id.to_string(),
            event_id: event_id.to_string(),
        })?;
        Ok(())
    }

    /// 消费者循环：匹配事件类型，更新 Store 并运行动态预警规则。
    ///
    /// 每条事件都在自己的溯源 span + task-local 作用域内处理，
    /// 使 `record_score`/`check_warning` 里的日志带上 `trace_id` 与 `event_id`。
    pub async fn run(mut rx: mpsc::Receiver<BusEvent>, store: SharedStore) {
        while let Some(be) = rx.recv().await {
            let span = tracing::info_span!(
                "event_bus_consumer",
                trace_id = %be.trace_id,
                event_id = %be.event_id,
            );
            let trace = trace_from_event(Some(&be.trace_id));
            let event = be.event;
            let store = store.clone(); // Arc 不实现 Copy：每条事件克隆一份供闭包独占
            let fut = async move {
                if let Err(e) = process_event(store.as_ref(), event).await {
                    tracing::warn!("event_bus_consumer failed: {e}");
                }
            };
            CURRENT_TRACE.scope(trace, fut.instrument(span)).await;
        }
    }
}

/// 事件处理主分发：同一事件类型 → 持久化 + 审计 + 预警模型。
///
/// 供事件总线与外部事件入口（P1）共用；返回 `Err` 表示关键持久化失败，
/// 调用方可据此释放 event_id 认领并允许投递方重放。
pub async fn process_event(store: &dyn Store, event: DomainEvent) -> crate::error::Result<()> {
    match event {
        DomainEvent::AssignmentGraded {
            student_id,
            assignment_id,
            score,
            subject,
            max_score,
            graded_at,
            work_type,
        } => {
            record_score(
                store,
                &student_id,
                &assignment_id,
                subject,
                score,
                max_score,
                work_type.as_deref(),
                graded_at,
            )
            .await?;
            audit(store, &student_id).await;
            // 年级感知模型预警：成绩变化会同时影响 z-score 与斜率。
            check_warning(store, &student_id, subject).await;
        }
        DomainEvent::AssignmentMissing {
            student_id,
            assignment_id,
            subject,
            work_type: _,
        } => {
            record_missing(store, &student_id, &assignment_id, subject).await;
            audit(store, &student_id).await;
            // 缺交变化会影响缺交率分量，同样触发一次模型评估。
            check_warning(store, &student_id, subject).await;
        }
        DomainEvent::WhiteboardSaved { doc_id, author, content } => {
            record_whiteboard(store, &doc_id, &author, &content).await;
        }
        DomainEvent::VisualizerCaptured {
            student_id,
            image_url,
            note,
        } => {
            tracing::debug!("可视化截图：student={} image={} note={}", student_id.0, image_url, note);
        }
    }
    Ok(())
}

/// 取当前 task-local 的 trace_id；未设置则新建（兜底，保证溯源链不断）。
fn current_or_new_trace() -> String {
    let cur = crate::trace::current_trace_id();
    if cur == "unknown" {
        crate::TraceId::new().as_str().to_string()
    } else {
        cur
    }
}

/// 批改事件：把成绩追加到学生档案的对应学科历史，并记下是哪次作业。
#[allow(clippy::too_many_arguments)]
async fn record_score(
    store: &dyn Store,
    student_id: &StudentId,
    assignment_id: &str,
    subject: Subject,
    score: f32,
    max_score: f32,
    work_type: Option<&str>,
    graded_at: Option<chrono::DateTime<Utc>>,
) -> crate::error::Result<()> {
    do_record_score(
        store, student_id, assignment_id, subject, score, max_score, work_type, graded_at,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn do_record_score(
    store: &dyn Store,
    student_id: &StudentId,
    assignment_id: &str,
    subject: Subject,
    score: f32,
    max_score: f32,
    work_type: Option<&str>,
    graded_at: Option<chrono::DateTime<Utc>>,
) -> crate::error::Result<()> {
    let sid = &student_id.0;
    let mut profile = match store.get_profile(sid).await? {
        Some(p) => p,
        None => StudentProfile {
            student_id: student_id.clone(),
            ..Default::default()
        },
    };
    // 成绩记录日期：优先取批改时间，其次当前日期（与既有 rules 的 YYYY-MM-DD 判定保持一致）。
    let record_date = graded_at
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_else(today);
    profile
        .scores
        .entry(subject)
        .or_default()
        .push(ScoreRecord {
            date: record_date,
            score,
            max_score,
            assignment_id: assignment_id.to_string(),
            work_type: work_type.unwrap_or("regular").to_string(), // "homework" | "regular" | ...
        });
    store.save_profile(&profile).await
}

/// 白板保存事件：把快照正文落库到 whiteboards 表（资源库留存）。
async fn record_whiteboard(store: &dyn Store, doc_id: &DocId, author: &UserId, content: &str) {
    let record = WhiteboardRecord {
        id: gen_id("wb"),
        doc_id: doc_id.0.clone(),
        author: author.clone(),
        content_json: content.to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    if let Err(e) = store.save_whiteboard(&record).await {
        tracing::warn!("save_whiteboard failed: {e}");
    }
}

/// 缺交事件：生成一条标记「缺交」的系统笔记，注明是哪次作业缺交。
async fn record_missing(
    store: &dyn Store,
    student_id: &StudentId,
    assignment_id: &str,
    subject: Subject,
) {
    let note = TeacherNote {
        id: gen_id("note"),
        student_id: student_id.0.clone(),
        author: UserId("system".to_string()),
        subject,
        timestamp: Utc::now().to_rfc3339(),
        content: if assignment_id.is_empty() {
            "[缺交] 未按时提交作业".to_string()
        } else {
            format!("[缺交] 未按时提交作业（作业 {assignment_id}）")
        },
        visibility: Visibility::SubjectGroup,
    };
    if let Err(e) = store.add_note(&note).await {
        tracing::warn!("add_note failed for {student_id:?}: {e}");
    }
}

/// 事件处理后运行全部启用的规则，生成 Warning 并去重落库。
async fn audit(store: &dyn Store, student_id: &StudentId) {
    let rules = match store.get_rules().await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("get_rules failed: {e}");
            return;
        }
    };
    if rules.is_empty() {
        return;
    }

    let fresh = eval_rules(store, &student_id.0, &rules).await;
    if fresh.is_empty() {
        return;
    }

    // 去重：同一学生 + 同一规则已存在 Open 警告则跳过。
    let existing = store.get_warnings(Some("Open")).await.unwrap_or_default();

    // 批量托管：sqlite 池默认串行写，逐个保存。
    for w in fresh {
        let dup = existing.iter().any(|e| {
            e.student_id == w.student_id && e.rule_id.is_some() && e.rule_id == w.rule_id
        });
        if dup {
            continue;
        }
        if let Err(e) = store.save_warning(&w).await {
            tracing::warn!("save_warning failed: {e}");
        }
    }
}

/// 年级感知模型预警入口：汇聚该生该科历史成绩 + 班级统计 + 近 14 天缺交率，
/// 调用 `evaluate_warning`，若触发则由 `check_warning_inner` 落库一条 Warning。
async fn check_warning(store: &dyn Store, student_id: &StudentId, subject: Subject) {
    if let Err(e) = check_warning_inner(store, student_id, subject).await {
        tracing::warn!("check_warning failed for {student_id:?}/{subject}: {e}");
    }
}

async fn check_warning_inner(
    store: &dyn Store,
    student_id: &StudentId,
    subject: Subject,
) -> crate::error::Result<()> {
    let sid = &student_id.0;

    let profile = match store.get_profile(sid).await? {
        Some(p) => p,
        None => return Ok(()), // 尚无档案，无成绩可供评估
    };
    let history = profile.scores.get(&subject).cloned().unwrap_or_default();
    if history.records.len() < 2 {
        return Ok(()); // 样本太少，冷启动窗口会兜底，没必要落库
    }

    // 1) 把持久化的成绩逐条转换为模型输入（补上考核类型与序号）。
    let model_grades: Vec<ModelScoreRecord> = history
        .records
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let wt = r.work_type.parse::<WorkType>().unwrap_or(WorkType::Regular);
            let dt = chrono::NaiveDate::parse_from_str(&r.date, "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc())
                .unwrap_or_else(|_| Utc::now());
            ModelScoreRecord {
                student_id: sid.to_string(),
                subject,
                raw_score: r.score,
                max_score: r.max_score,
                work_type: wt,
                sequence: i + 1,
                date: dt,
            }
        })
        .collect();

    // 2) 班级均分/标准差（同尺度 0-100）。无班级则退化为 0，z 分量不参与。
    let class_stats: ClassStats = match profile.class_id.as_deref() {
        Some(class_id) if !class_id.is_empty() => {
            let classmates = store.get_students_in_class(class_id).await?;
            let samples: Vec<f32> = classmates
                .iter()
                .filter_map(|p| p.scores.get(&subject))
                .filter_map(|h| h.records.last())
                .map(latest_effective_percentage)
                .collect();
            class_stats_from_percentages(&samples)
        }
        _ => ClassStats {
            class_avg: 0.0,
            class_std: 0.0,
        },
    };

    // 3) 近 14 天缺交数与总作业数（缺交 + 已批改，作为作业总量的近似）。
    let since = (Utc::now() - chrono::Duration::days(14)).to_rfc3339();
    let missing = store.count_missing_since(sid, &since).await?;
    let graded_14d = history
        .records
        .iter()
        .filter(|r| {
            chrono::NaiveDate::parse_from_str(&r.date, "%Y-%m-%d")
                .map(|d| {
                    d.and_hms_opt(0, 0, 0)
                        .unwrap_or_default()
                        .and_utc()
                        >= (Utc::now() - chrono::Duration::days(14))
                })
                .unwrap_or(false)
        })
        .count();
    let total = missing + graded_14d;

    // 4) 执行模型判定：返回成绩表现 +（可选）回家作业一致性两类结果。
    let grade = profile.grade.unwrap_or(0);
    let results = evaluate_warning(&model_grades, &class_stats, missing, total, grade, subject);
    let triggered: Vec<&EvalResult> = results.iter().filter(|r| r.should_warn).collect();
    if triggered.is_empty() {
        return Ok(());
    }

    // 5) 去重落库：同一学生同科同类的模型预警（rule_id 为 None）已 Open 则跳过。
    let existing = store.get_warnings(Some("Open")).await?;
    for res in triggered {
        // 信号前缀按类别区分，避免两类预警相互误判去重。
        let marker = match res.kind {
            WarningKind::Consistency => format!("{}：[一致性]", subject),
            WarningKind::Performance => format!("{}：[成绩]", subject),
        };
        let signal = match res.kind {
            WarningKind::Consistency => format!("{}：[一致性]{}", subject, res.reason),
            WarningKind::Performance => format!("{}：[成绩]{}", subject, res.reason),
        };
        let dup = existing.iter().any(|w| {
            w.student_id == sid.as_str()
                && w.rule_id.is_none()
                && w.signals.iter().any(|s| s.starts_with(&marker))
        });
        if dup {
            continue;
        }
        let warning = Warning {
            id: gen_id("warn"),
            student_id: sid.to_string(),
            rule_id: None, // 年级感知模型产生，非规则引擎
            signals: vec![signal],
            // Performance 由模型定级；Consistency 在模型内已强制 Medium。
            severity: res.severity,
            status: AlertStatus::Open,
            created_at: Utc::now().to_rfc3339(),
            acknowledged_by: None,
        };
        if let Err(e) = store.save_warning(&warning).await {
            tracing::warn!("save_warning failed: {e}");
        }
    }
    Ok(())
}

/// 取一条成绩记录的「最新有效百分比」（已按难度系数归一化，0-100）。
fn latest_effective_percentage(r: &ScoreRecord) -> f32 {
    let wt = r.work_type.parse::<WorkType>().unwrap_or(WorkType::Regular);
    let d = wt.difficulty_factor();
    // 仅对实得分打折，满分保持原样，与 evaluate_warning 的 z 计算保持一致。
    (r.score / d) / r.max_score.max(1.0) * 100.0
}