//! # 写路径的共享模型（两端共用）
//!
//! ## 为什么要提上来
//!
//! 改造前「写」与「判定」混在 `homework-core` 的 sqlx 代码里，形状是：
//! ```text
//!   save_submissions_bulk(pool, …)
//!     ├─ ① 归并 delta 到 (student, assignment)  ← 纯逻辑，driver 无关
//!     ├─ ② 事务内读现有行                ← SQL
//!     ├─ ③ 逐字段覆盖 + upsert            ← SQL
//!     └─ ④ 触发全科重算                   ← 判定
//! ```
//! 移动端要写同样的数据，就得把 ①②③ 抄一遍——**抄的那份从此与桌面端漂移**。
//! 比如桌面端后来给 upsert 加了 `hub_synced` 置位，移动端那份忘了加，
//! 于是「老师改了成绩但没同步出去」，两端表现不一致且极难定位。
//!
//! 现在：**归并与幂等口径在端口层**（`merge_deltas` / `apply_delta`），
//! SQL 由各 driver 提供（`upsert_submission` 等），
//! 判定复用同一份 `decide_class`。两端拼装流程的方式完全一致。
//!
//! ## 幂等口径（两端必须一致）
//! - 同一 `(student_id, assignment_id)` 的多个 delta 先归并再写一次，
//!   避免同格多次 delta 各写一遍（后者会让「读-改-写」丢字段）。
//! - upsert 用 `ON CONFLICT (…) DO UPDATE SET` 覆盖**全部**字段，
//!   不做「只更新非空字段」——那会让「把分数清空」这种操作失效。

use serde::{Deserialize, Serialize};

/// 一次字段级改动。
///
/// 与桌面端 `homework_core::db::models::SubmissionDelta` **逐字同义**：
/// `field` 取 `status` / `score` / `grade` / `correction` / `wrong`，
/// 未知字段**忽略而不报错**（前端的旧版本可能带新字段名，不该因此整批失败）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionDelta {
    pub student_id: i32,
    pub assignment_id: i32,
    pub field: String,
    pub value: Option<String>,
}

/// 提交行的既有状态（读出来供 delta 覆盖）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExistingSubmission {
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
    pub wrong_questions: Option<String>,
    pub grade_level: Option<String>,
}

/// 新建提交行时的默认值。
///
/// ⚠️「未交」而非「已交」：一行submissions 存在就表示**老师录入了这一格**，
/// 而录了缺交本身就是有效信息（要参与缺交率计算）。默认「已交」会让
/// 「只登缺交」的场景把缺交率算低。
pub fn default_submission() -> ExistingSubmission {
    ExistingSubmission {
        status: "未交".into(),
        score: None,
        correction_status: "无需订正".into(),
        wrong_questions: None,
        grade_level: None,
    }
}

impl ExistingSubmission {
    /// 叠加一个 delta，返回新的状态（不修改自身）。
    ///
    /// 与桌面端 `save_submissions_bulk` 里的 `match d.field.as_str()`
    /// **逐字对应**——改这里必须同步改那里，否则两端覆盖口径不同
    /// （症状：桌面端改了「订正状态」，移动端没改）。
    pub fn apply_delta(&self, d: &SubmissionDelta) -> Self {
        let mut next = self.clone();
        match d.field.as_str() {
            "status" => next.status = d.value.clone().unwrap_or_else(|| "未交".into()),
            "score" => next.score = d.value.clone(),
            "grade" => next.grade_level = d.value.clone(),
            "correction" => {
                next.correction_status = d.value.clone().unwrap_or_else(|| "无需订正".into())
            }
            "wrong" => next.wrong_questions = d.value.clone(),
            // 未知字段忽略：见 SubmissionDelta 的文档
            _ => {}
        }
        next
    }
}

/// 把一批 delta 归并到 `(student_id, assignment_id)` 桶。
///
/// **为什么必须先归并**：同一格可能被前端下发多个 delta
/// （例如同时改 status 与 score）。若逐条「读-改-写」，
/// 第二条会读到第一条的结果——看似没问题，但并发写下会丢字段。
/// 归并后一次写完，语义确定。
///
/// 返回顺序按 `(student_id, assignment_id)` 升序 —— **保证两端写库顺序一致**，
/// 否则事务日志/触发器顺序不同，SQLite 里最终状态可能不同。
pub fn merge_deltas(deltas: &[SubmissionDelta]) -> Vec<(i32, i32, Vec<SubmissionDelta>)> {
    let mut grouped: std::collections::BTreeMap<(i32, i32), Vec<SubmissionDelta>> =
        std::collections::BTreeMap::new();
    for d in deltas {
        grouped
            .entry((d.student_id, d.assignment_id))
            .or_default()
            .push(d.clone());
    }
    grouped
        .into_iter()
        .map(|((sid, aid), ds)| (sid, aid, ds))
        .collect()
}

/// 字段名白名单：不在其中的直接拒绝，避免前端传任意字段名写坏列。
///
/// ⚠️ 用白名单而非黑名单：黑名单在新增字段时会**静默丢弃**新字段的值，
/// 而用户以为写进去了。
pub fn is_known_delta_field(field: &str) -> bool {
    matches!(field, "status" | "score" | "grade" | "correction" | "wrong")
}

/// 幂等补列：若 `submissions` 表尚无 `grade_level`，加一列。
///
/// ## 为什么它不在 migration SQL 里
///
/// 桌面端的历史包袱：这一列是**后来**加的，而 SQLite 不支持
/// `ALTER TABLE ... ADD COLUMN IF NOT EXISTS`，所以桌面端用了
/// 「先 `PRAGMA table_info` 判断、再 ALTER」的 Rust 代码
/// （见 `homework-core/src/db/mod.rs::ensure_grade_level_column`）。
///
/// ## 为什么必须提到共享层
///
/// 移动端只跑 `./migrations/*.sql`，**没有**这段 Rust 逻辑，
/// 于是移动端建的库**永远缺 `grade_level` 列**，
/// 而写路径的 `SELECT ... grade_level` 直接报
/// `no such column: grade_level`（2026-10-05 实测）。
///
/// 这正是「把口径提到共享层」的价值：桌面端的隐式约定
/// 不再是「只有桌面端知道的事实」。
///
/// `exists_column` 由各 driver 用自己的方式查（sqlx 的 `SqlitePool`
/// 与 rusqlite 的 `Connection` 不通用，但 PRAGMA 语句相同）。
pub const ENSURE_COLUMNS: &[(&str, &str, &str)] = &[
    // (表名, 列名, 列类型)
    ("submissions", "grade_level", "TEXT"),
];

/// 幂等补列的 SQL 片段（供 driver 在事务内逐条执行）。
pub fn ensure_columns_sql() -> Vec<String> {
    let mut out = Vec::new();
    for (table, column, ty) in ENSURE_COLUMNS {
        out.push(format!("ALTER TABLE {table} ADD COLUMN {column} {ty}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(sid: i32, aid: i32, field: &str, value: Option<&str>) -> SubmissionDelta {
        SubmissionDelta {
            student_id: sid,
            assignment_id: aid,
            field: field.into(),
            value: value.map(String::from),
        }
    }

    #[test]
    fn merge_groups_by_cell_and_sorts() {
        let deltas = vec![
            d(2, 20, "status", Some("已交")),
            d(1, 10, "score", Some("90")),
            d(2, 20, "score", Some("85")),
        ];
        let merged = merge_deltas(&deltas);
        assert_eq!(merged.len(), 2, "同格两个 delta 应归并成一桶");
        // BTreeMap 保证 (1,10) 在 (2,20) 之前
        assert_eq!(merged[0].0, 1);
        assert_eq!(merged[1].0, 2);
        assert_eq!(merged[1].2.len(), 2);
    }

    #[test]
    fn apply_delta_covers_each_field() {
        let base = default_submission();
        let next = base
            .apply_delta(&d(1, 10, "status", Some("已交")))
            .apply_delta(&d(1, 10, "score", Some("92")))
            .apply_delta(&d(1, 10, "correction", Some("需订正")))
            .apply_delta(&d(1, 10, "wrong", Some("第3题")))
            .apply_delta(&d(1, 10, "grade", Some("A")));
        assert_eq!(next.status, "已交");
        assert_eq!(next.score.as_deref(), Some("92"));
        assert_eq!(next.correction_status, "需订正");
        assert_eq!(next.wrong_questions.as_deref(), Some("第3题"));
        assert_eq!(next.grade_level.as_deref(), Some("A"));
    }

    #[test]
    fn delta_can_clear_a_field() {
        // 「把分数清空」必须真的清空，不能被"只更新非空"吞掉
        let base = ExistingSubmission {
            score: Some("90".into()),
            ..default_submission()
        };
        let next = base.apply_delta(&d(1, 10, "score", None));
        assert_eq!(next.score, None, "score 传 None 应清空而非保留旧值");
    }

    #[test]
    fn unknown_field_is_ignored_not_panicking() {
        let base = default_submission();
        let next = base.apply_delta(&d(1, 10, "future_field", Some("x")));
        assert_eq!(next, base, "未知字段应被忽略，且不改变任何现有字段");
        assert!(!is_known_delta_field("future_field"));
    }

    #[test]
    fn default_is_missing_not_submitted() {
        // 登缺交也要落库（要参与缺交率），故默认「未交」
        assert_eq!(default_submission().status, "未交");
    }
}

