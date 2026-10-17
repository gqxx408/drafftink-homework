//! 命令：一律**返回 `JobId` 的异步句柄**，两端语义一致。
//!
//! 提示词 §4 的两条硬规则在这里落成类型：
//!
//! 1. **取消不自动传播**。`submit_command` 返回 [`JobId`]，
//!    调用方必须在 `invokeOnCompletion` / `finally` 里显式 `cancel(job_id)`。
//!    没有任何「future 被丢弃 = 任务自动停」的隐式行为。
//! 2. **不传 `teacher_id`**。命令里没有身份字段——认证态由绑定层
//!    从 App 登录态在**执行前**注入。若某个命令需要「 acting on behalf of
//!    某老师」，那必须走绑定层的上下文，不许从 DTO 进来。

use crate::dto::JobId;
use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

/// 可提交的命令。
///
/// ⚠️ 变体只增不改。两端各写 switch，必须带 `unknown` default 分支
/// （Kotlin 的 `else` / ArkTS 的 `default`）——提示词 §5。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Command {
    /// 为一个班重算全部预警。
    EvaluateClass {
        class_id: i32,
        /// `None` = 本班出现的每一科各算一遍；`Some("语文")` = 只算该科。
        subject: Option<String>,
    },
    /// 拉取一页预警。
    QueryAlerts {
        class_id: i32,
        after: crate::dto::AlertCursor,
        limit: u32,
    },
    /// 写/清某个学生的教师寄语。
    ///
    /// 空串 = 清空（删行），不是报错——这是既定语义（见 `facade::upsert_teacher_comment`）。
    SaveTeacherComment {
        class_id: i32,
        student_id: i32,
        text: String,
    },
    /// 触发一次同步往返。
    SyncOnce { class_id: i32 },
    /// 心跳：用于真机矩阵里「30 分钟循环」的资源基线测试。
    Ping,
}

impl Command {
    /// 命令的稳定 tag（不进 `kind` 字段的枚举名，单独给出便于日志聚合）。
    pub fn tag(&self) -> &'static str {
        match self {
            Command::EvaluateClass { .. } => "evaluate_class",
            Command::QueryAlerts { .. } => "query_alerts",
            Command::SaveTeacherComment { .. } => "save_teacher_comment",
            Command::SyncOnce { .. } => "sync_once",
            Command::Ping => "ping",
        }
    }

    /// 结构性校验。**在排队之前**做，能立刻返回错误的命令不该先占一个 job id。
    pub fn validate(&self) -> CoreResult<()> {
        match self {
            Command::EvaluateClass { class_id, .. } | Command::SyncOnce { class_id } => {
                if *class_id <= 0 {
                    return Err(CoreError::InvalidInput(format!(
                        "classId 必须为正，收到 {class_id}"
                    )));
                }
            }
            Command::QueryAlerts { class_id, limit, .. } => {
                if *class_id <= 0 {
                    return Err(CoreError::InvalidInput(format!(
                        "classId 必须为正，收到 {class_id}"
                    )));
                }
                if *limit == 0 {
                    return Err(CoreError::InvalidInput(
                        "limit 不能为 0（跨 driver 语义分叉点）".into(),
                    ));
                }
            }
            Command::SaveTeacherComment {
                class_id,
                student_id,
                text,
            } => {
                if *class_id <= 0 || *student_id <= 0 {
                    return Err(CoreError::InvalidInput(
                        "classId / studentId 必须为正".into(),
                    ));
                }
                // 空串合法（= 清空），但超长必须在排队前拒
                if text.len() > crate::limits::MAX_EVENT_TEXT_LEN {
                    return Err(CoreError::InvalidInput(format!(
                        "教师寄语超长：{} 字节",
                        text.len()
                    )));
                }
                if text.contains('\0') {
                    return Err(CoreError::InvalidInput("教师寄语不得含 NUL".into()));
                }
            }
            Command::Ping => {}
        }
        Ok(())
    }
}

/// 任务终态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[non_exhaustive]
pub enum JobOutcome {
    Finished { result: String },
    Failed { code: String, message: String },
    Cancelled,
}

impl JobOutcome {
    pub fn is_finished(&self) -> bool {
        matches!(self, JobOutcome::Finished { .. })
    }
    /// 终态一律可观测：验收要求「取消后 task / transaction / statement 全部关闭」，
    /// 没有终态事件就无从验证资源是否真的回收了。
    pub fn is_terminal(&self) -> bool {
        true
    }
}

/// 分配 job id 的计数器。
///
/// 单调递增 + `AtomicI64`：跨 FFI 传回的 id 在两端可比，
/// 也便于日志对账。**不回绕**——`i64` 够用 292 亿年。
#[derive(Debug, Default)]
pub struct JobIdAllocator {
    next: std::sync::atomic::AtomicI64,
}

impl JobIdAllocator {
    pub fn new() -> Self {
        Self {
            next: std::sync::atomic::AtomicI64::new(1),
        }
    }
    pub fn next(&self) -> JobId {
        JobId(
            self.next
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        )
    }
    /// 当前已分配的最大 id（测试与排障用）。
    pub fn peek(&self) -> JobId {
        JobId(self.next.load(std::sync::atomic::Ordering::Relaxed) - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::AlertCursor;

    #[test]
    fn job_ids_are_monotonic() {
        let a = JobIdAllocator::new();
        let x = a.next().get();
        let y = a.next().get();
        assert!(y > x, "job id 必须单调递增");
        assert_eq!(a.peek().get(), y);
    }

    #[test]
    fn job_id_is_transparent_string_in_json() {
        // #[serde(transparent)] → JSON 里是裸数字，ArkTS 侧 number 直接收
        let js = serde_json::to_string(&JobId(42)).unwrap();
        assert_eq!(js, "42");
    }

    #[test]
    fn zero_limit_is_rejected_before_queueing() {
        let c = Command::QueryAlerts {
            class_id: 1,
            after: AlertCursor::first(),
            limit: 0,
        };
        assert!(matches!(c.validate(), Err(CoreError::InvalidInput(_))));
    }

    #[test]
    fn negative_class_id_is_rejected() {
        let c = Command::EvaluateClass {
            class_id: -1,
            subject: None,
        };
        assert!(c.validate().is_err());
    }

    #[test]
    fn empty_teacher_comment_is_valid_because_it_means_clear() {
        // 既定语义：空串 = 清空评语，不是错误
        let c = Command::SaveTeacherComment {
            class_id: 1,
            student_id: 2,
            text: String::new(),
        };
        assert!(c.validate().is_ok());
    }

    #[test]
    fn oversized_or_nul_comment_is_rejected() {
        let long = Command::SaveTeacherComment {
            class_id: 1,
            student_id: 2,
            text: "x".repeat(crate::limits::MAX_EVENT_TEXT_LEN + 1),
        };
        assert!(long.validate().is_err());

        let nul = Command::SaveTeacherComment {
            class_id: 1,
            student_id: 2,
            text: "a\u{0}b".into(),
        };
        assert!(nul.validate().is_err());
    }

    #[test]
    fn command_has_internally_tagged_stable_shape() {
        // tagged 枚举：两端按 "type" 字段 switch，新增变体走 default 分支
        let c = Command::EvaluateClass {
            class_id: 3,
            subject: Some("语文".into()),
        };
        let js = serde_json::to_string(&c).unwrap();
        assert!(js.contains("\"type\":\"evaluateClass\""), "{js}");
        assert_eq!(serde_json::from_str::<Command>(&js).unwrap(), c);
    }

    #[test]
    fn unknown_command_variant_fails_loudly() {
        // §5：未知变体不能静默变默认
        let r: Result<Command, _> = serde_json::from_str(r#"{"type":"somethingNew"}"#);
        assert!(r.is_err());
    }

    #[test]
    fn outcome_carries_error_code_not_just_message() {
        let o = JobOutcome::Failed {
            code: "STORAGE".into(),
            message: "database is locked".into(),
        };
        let js = serde_json::to_string(&o).unwrap();
        assert!(js.contains("\"code\":\"STORAGE\""), "{js}");
        assert!(!o.is_finished());
        assert!(JobOutcome::Cancelled.is_terminal());
    }
}
