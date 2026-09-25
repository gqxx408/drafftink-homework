//! # warning_model 属性测试（proptest）
//!
//! 对纯计算的预警模型做随机输入性质验证：
//! - **不 panic**：任意输入的分数序列/班级统计/缺交数都不会崩溃；
//! - **一致性不变式**：只要触发 Consistency，`severity` 恒为 `Medium`（伦理红线）；
//! - **冷启动不变式**：学段起始年级（1/6/10）只有首条成绩时不触发警戒。
//!
//! 任意输入由 proptest 自动生成，失败时会打印最小反例以便复现。

use chrono::Utc;
use proptest::prelude::*;

use hub_core::models::Subject;
use hub_core::warning_model::{
    ScoreRecord, WorkType, class_stats_from_percentages, evaluate_warning,
};

fn any_work_type() -> impl Strategy<Value = WorkType> {
    prop_oneof![
        Just(WorkType::Homework),
        Just(WorkType::Quiz),
        Just(WorkType::Regular),
        Just(WorkType::Mock),
        Just(WorkType::Final),
        Just(WorkType::Competition),
    ]
}

fn any_record(index: usize) -> impl Strategy<Value = ScoreRecord> {
    (any_work_type(), 0.0f32..=200.0, 1.0f32..=100.0).prop_map(move |(wt, raw, max)| {
        ScoreRecord {
            student_id: format!("s{index}"),
            subject: Subject::Math,
            raw_score: raw,
            max_score: max,
            work_type: wt,
            sequence: index + 1,
            date: Utc::now(),
        }
    })
}

fn any_records() -> impl Strategy<Value = Vec<ScoreRecord>> {
    prop::collection::vec(any_record(0), 0..=24).prop_map(|mut v| {
        // 修复 sequence：按顺序 1..，避免生成器产生乱序 sequence 干扰冷启动语义。
        for (i, r) in v.iter_mut().enumerate() {
            r.sequence = i + 1;
        }
        v
    })
}

/// 学段起始年级集合 {1, 6, 10}（小学/初中/高中起点）。
fn entry_grade() -> impl Strategy<Value = u8> {
    (0u8..3).prop_map(|i| [1u8, 6u8, 10u8][i as usize])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// 任意输入都不 panic。
    #[test]
    fn never_panics_on_arbitrary_input(
        records in any_records(),
        missing in 0usize..1000usize,
        total in 0usize..1000usize,
        grade in 0u8..=13u8,
    ) {
        let stats = class_stats_from_percentages(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        let results = evaluate_warning(&records, &stats, missing, total, grade, Subject::Math);
        // 至少会返回 Performance 判定（should_warn 可为 false）。
        assert!(!results.is_empty());
        // 任意输入都不得引发未定义/重复两类之外的预警。
        for r in &results {
            assert!(
                matches!(r.kind, hub_core::warning_model::WarningKind::Performance
                    | hub_core::warning_model::WarningKind::Consistency),
                "出现未知预警类型"
            );
        }
    }

    /// 即使 total_assignments 为 0（总作业数为 0）也不 panic。
    #[test]
    fn no_panic_when_no_assignments(records in any_records()) {
        let stats = class_stats_from_percentages(&[]);
        let _ = evaluate_warning(&records, &stats, 0, 0, 7, Subject::Math);
    }

    /// 一致性预警的 severity 恒为 Medium（绝不升级到 High）。
    #[test]
    fn consistency_severity_is_always_medium(
        records in any_records()
            .prop_filter("需要有作业与考试样本才能触发一致性", |v| {
                v.iter().any(|r| r.work_type == WorkType::Homework)
                    && v.iter().any(|r| r.work_type != WorkType::Homework)
            })
    ) {
        let stats = class_stats_from_percentages(&[70.0, 60.0, 80.0, 90.0]);
        let results = evaluate_warning(&records, &stats, 0, 0, 7, Subject::Math);
        for r in results.iter().filter(|r| {
            r.kind == hub_core::warning_model::WarningKind::Consistency && r.should_warn
        }) {
            prop_assert_eq!(r.severity, hub_core::models::Severity::Medium);
        }
    }

    /// 冷启动：学段起始年级（1/6/10）只有首条成绩时，绝不在「成绩表现」上警戒。
    #[test]
    fn cold_start_entry_grade_single_record_never_warns(
        grade in entry_grade(),
        wt in any_work_type(),
        raw in 0.0f32..=200.0,
    ) {
        let record = ScoreRecord {
            student_id: "s".into(),
            subject: Subject::Math,
            raw_score: raw,
            max_score: 100.0,
            work_type: wt,
            sequence: 1, // 首条
            date: Utc::now(),
        };
        let stats = class_stats_from_percentages(&[50.0]);
        let results = evaluate_warning(&[record], &stats, 0, 0, grade, Subject::Math);
        // 性能判定绝不预警；一致性需作业+考试两类样本，单条不可能触发。
        let perf = results
            .iter()
            .find(|r| r.kind == hub_core::warning_model::WarningKind::Performance)
            .expect("必有性能判定");
        prop_assert!(!perf.should_warn, "冷启动首条成绩不得触发性能预警");
    }
}