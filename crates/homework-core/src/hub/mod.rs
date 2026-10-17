//! 同步与预警模块。
//!
//! 学校没有集中服务器，所以只有两种活法：
//! - **Standalone**：`local_engine` 直接用本机 hw.db 算预警；
//! - **P2P**（默认）：`p2p` 模块在局域网内和同事互发签名事件，`local_engine`
//!   把本机数据与同事同步来的数据合起来算——判定逻辑与 hub 侧共用
//!   `hub_core::warning_model`，不是两套。
//!
//! 设计原则：**同步通道出问题绝不影响老师干活**。数据落本机、预警本地算，
//! 同事在线就多一份别人的数据，不在线就少一份——界面上只有状态栏一个提示，
//! 不会弹窗、不会卡住。
//!
//! （`server.rs` 那份"本机当 HTTP 中枢"的假中枢已删除：它和 hub-api 协议不兼容，
//!  在没有常开服务器的学校里也用不上，留着只会让同步出现两套事实来源。）
//!
//! # 本模块的"唯一出口"约定
//!
//! - **学生标识**：全项目禁止把裸 `student_number` 当中枢学生 id（学号只在班内唯一，
//!   `UNIQUE(class_id, student_number)`，跨班必串档）。统一从本模块 re-export 的
//!   [`hub_student_id`] / [`wire_student_id`] 取复合键，事件接收端用
//!   [`parse_hub_student_id`] / `parse_wire_student_id` 反解。
//! - **类型映射**：hw.db 的 [`ExamType`] 与 hub-core 的 `WorkType` 之间只有一个
//!   转换点 [`exam_type_to_work_type`]；发事件走它拿标准字符串，收事件走
//!   `WorkType::from_str`，两端字面量由单测锁定一致。

pub mod decision;
pub mod local_engine;
pub mod sqlx_repo;
pub mod worker;

use crate::db::models::ExamType;

pub use crate::p2p::sync::{hub_student_id, parse_hub_student_id, wire_student_id};
pub use decision::{ClassDecision, Thresholds, decide_class};
pub use local_engine::{LocalWarningEngine, RuleThresholds, evaluate_class_warnings, seed_default_rules};
pub use worker::{offline_sync_round, PeerCtx, spawn_hub_worker};

/// hw.db 的作业类型 → hub-core 的考核类型（唯一转换点）。
///
/// 语义就近对齐（以 `hub_core::warning_model::WorkType` 实际变体为准）：
///
/// | ExamType    | WorkType    | 理由 |
/// |-------------|-------------|------|
/// | `Regular`   | `Regular`   | 常规考试，难度基准（×1.0） |
/// | `Homework`  | `Homework`  | 回家作业，与常规同级（×1.0）——单独打折会让"常规↔回家"的类型切换被误报成下滑 |
/// | `Quiz`      | `Quiz`      | 随堂测（×0.9，略低） |
/// | `Mock`      | `Mock`      | 模考（×0.85，分数虚高打折最多） |
/// | `Midterm`   | `Midterm`   | 期中考试（×1.0，与期末同级） |
/// | `Final`     | `Final`     | 期末考试（×1.0） |
/// | `Competition` | `Competition` | 竞赛（×1.2，超纲含金量最高） |
///
/// 为什么映射是**枚举到枚举**而不是直接拼字符串：枚举映射让"加了一个 ExamType
/// 变体但忘了映射"在编译期就报错（match 必须穷尽），字符串拼接只会静默发错值。
pub fn exam_type_to_work_type(et: ExamType) -> hub_core::warning_model::WorkType {
    use hub_core::warning_model::WorkType;
    match et {
        ExamType::Regular => WorkType::Regular,
        ExamType::Homework => WorkType::Homework,
        ExamType::Quiz => WorkType::Quiz,
        ExamType::Mock => WorkType::Mock,
        ExamType::Midterm => WorkType::Midterm,
        ExamType::Final => WorkType::Final,
        ExamType::Competition => WorkType::Competition,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hub_core::warning_model::WorkType;

    /// 发端（exam_type_to_work_type → as_str）与收端（WorkType::from_str）的
    /// 字面量必须互为逆运算，且与 ExamType 自己的落库值一致——任何一头改了
    /// 字符串，这组断言就会抓住。
    #[test]
    fn test_exam_type_to_work_type_roundtrip() {
        for et in ExamType::ALL {
            let wt = exam_type_to_work_type(et);
            // 发出的 wire 值 = ExamType 落库值（保持旧事件兼容）。
            assert_eq!(
                wt.as_str(),
                et.as_str(),
                "{et:?} 的映射字符串必须与落库值一致"
            );
            // 收端能无损还原。
            assert_eq!(
                wt.as_str().parse::<WorkType>(),
                Ok(wt),
                "{et:?} 映射出的 WorkType 必须能从字符串还原"
            );
        }
    }

    /// 关键语义锁定：回家作业与常规同级（都是 ×1.0），模考打折最多——
    /// 这是"模考降 11 分不误报、换作业类型不误报"两条修线的根。
    #[test]
    fn test_mapping_difficulty_semantics() {
        let f = |et: ExamType| exam_type_to_work_type(et).difficulty_factor();
        assert_eq!(f(ExamType::Homework), 1.0, "回家作业必须与常规同级");
        assert_eq!(f(ExamType::Regular), 1.0);
        assert!(
            f(ExamType::Mock) < 1.0 && f(ExamType::Mock) <= f(ExamType::Quiz),
            "模考应是打折最多的类型（分数虚高）"
        );
        assert!(
            f(ExamType::Competition) > 1.0,
            "竞赛超纲，含金量应高于常规"
        );
        // 期中考试（2026-10-02 新增）必须与期末同级，否则均分/趋势线里
        // 期中和期末不能直接排在一起比较。
        assert_eq!(
            f(ExamType::Midterm),
            f(ExamType::Final),
            "期中和期末的难度系数必须一致"
        );
        assert_eq!(f(ExamType::Midterm), 1.0);
        assert!(exam_type_to_work_type(ExamType::Midterm).is_exam());
    }
}
