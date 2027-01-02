//! 存储抽象：异步 [`Store`] trait + 纯函数工具。
//!
//! **本文件零 sqlx 依赖**（2026-10-03 拆分）：`Store` trait 是领域契约，
//! 移动端的rusqlite 实现也要实现它，所以它必须在「无数据库 driver」的
//! 依赖树下可用。sqlite 的生产实现挪到 `sqlite_store.rs`（`sqlx` feature 门控）。

use std::sync::Arc;

use async_trait::async_trait;

use crate::error::Result;
use crate::models::{
    AuditRecord, Role, RoleAssignment, SignedEventRecord, StudentProfile, TeacherNote, User, UserId,
    Warning, WhiteboardRecord,
};
use crate::rules::WarningRule;

/// 存储抽象：所有持久化操作都经由该 trait 完成。
#[async_trait]
pub trait Store: Send + Sync {
    async fn get_profile(&self, student_id: &str) -> Result<Option<StudentProfile>>;
    async fn save_profile(&self, profile: &StudentProfile) -> Result<()>;
    async fn add_note(&self, note: &TeacherNote) -> Result<()>;
    async fn get_notes(
        &self,
        student_id: &str,
        viewer: &UserId,
        viewer_role: &Role,
    ) -> Result<Vec<TeacherNote>>;
    async fn get_warnings(&self, status_filter: Option<&str>) -> Result<Vec<Warning>>;
    async fn acknowledge_warning(&self, warning_id: &str, by: &UserId) -> Result<()>;
    async fn save_warning(&self, warning: &Warning) -> Result<()>;

    // ---- 动态预警规则 ----
    async fn get_rules(&self) -> Result<Vec<WarningRule>>;
    async fn add_rule(&self, rule: &WarningRule) -> Result<()>;
    async fn update_rule(&self, rule: &WarningRule) -> Result<()>;
    async fn delete_rule(&self, rule_id: &str) -> Result<()>;

    // ---- 用户（登录 / 初始化管理员） ----
    async fn get_user_by_username(&self, username: &str) -> Result<Option<User>>;
    /// 按用户 id 判断是否仍存在（用于鉴权中间件的吊销检查：token 有效但用户已删除/停用则拒绝）。
    async fn user_exists(&self, user_id: &str) -> Result<bool>;
    async fn create_user(&self, user: &User) -> Result<()>;
    /// 按用户名 upsert（存在则更新密码等，不存在则插入），用于初始化/轮换管理员口令。
    async fn upsert_user(&self, user: &User) -> Result<()>;

    // ---- 白板快照（资源库留存） ----
    async fn save_whiteboard(&self, wb: &WhiteboardRecord) -> Result<()>;
    /// 取最近 `limit` 条白板记录（按创建时间倒序）。
    async fn get_whiteboards(&self, limit: usize) -> Result<Vec<WhiteboardRecord>>;

    // ---- 预警模型（年级感知） ----
    /// 取某班级全部学生档案（用于计算班级均分/标准差）。
    async fn get_students_in_class(&self, class_id: &str) -> Result<Vec<StudentProfile>>;
    /// 统计某生从 `since`（ISO 时间，含）以来「缺交」笔记的条数（notes.content 以 [缺交] 开头）。
    async fn count_missing_since(&self, student_id: &str, since: &str) -> Result<usize>;

    // ---- 同步事件（P2P 层 append-only 事件） ----
    /// 幂等插入一条同步事件；返回 `true` 表示首次写入，`false` 表示 `event_id` 已存在（重复）。
    async fn upsert_signed_event(&self, rec: &SignedEventRecord) -> Result<bool>;
    /// 按 `event_id` 查询同步事件。
    async fn get_signed_event(&self, event_id: &str) -> Result<Option<SignedEventRecord>>;
    /// 列出本节点全部同步事件的 `event_id`（用于交换事件集合摘要 / 补齐判定）。
    async fn all_signed_event_ids(&self) -> Result<Vec<String>>;
    /// 取最近 `limit` 条同步事件（按时间戳倒序），用于周期性重传补齐。
    async fn get_recent_signed_events(&self, limit: usize) -> Result<Vec<SignedEventRecord>>;

    // ---- 跨产品契约事件（P1 事件闭环） ----
    /// 幂等认领外部事件；返回 `true` 表示首次认领，`false` 表示 `event_id` 已处理。
    /// 调用方在认领成功后应用业务效果，失败时用 `release_event` 释放以便重放。
    async fn claim_event(&self, event_id: &str, topic: &str, payload_hash: &str) -> Result<bool>;
    /// 处理失败时释放认领，允许投递方重试。
    async fn release_event(&self, event_id: &str) -> Result<()>;

    // ---- 只追加审计与角色时间窗（学期边界） ----
    /// 追加一条敏感读/导出审计记录（数据库触发器禁止 UPDATE/DELETE）。
    async fn record_audit(&self, record: &AuditRecord) -> Result<()>;
    /// 按操作者/动作/对象筛选审计记录，按时间倒序返回。
    async fn list_audit(
        &self,
        actor: Option<&str>,
        action: Option<&str>,
        target: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditRecord>>;
    /// 存量账号的角色时间窗（users 表的 semester / role_valid_from / role_valid_until）。
    /// 返回 `(semester, valid_from, valid_until)`；均空表示无时间窗（长期有效）。
    async fn role_window(&self, subject_key: &str) -> Result<Option<(String, Option<String>, Option<String>)>>;
    /// 列出某主体的全部角色时间窗（换届历史）。
    async fn list_role_assignments(&self, subject_key: &str) -> Result<Vec<RoleAssignment>>;
    /// 列出全部角色时间窗（管理端溯源）。
    async fn all_role_assignments(&self) -> Result<Vec<RoleAssignment>>;
    /// 幂等写入角色时间窗。
    async fn upsert_role_assignment(&self, assignment: &RoleAssignment) -> Result<()>;
    /// 按 id 删除角色时间窗（仅管理端，操作本身留审计）。
    async fn delete_role_assignment(&self, id: &str) -> Result<bool>;
}

/// 返回今天的日期字符串（YYYY-MM-DD）。
pub fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

/// 共享 store 句柄。
///
/// 定义在这里（而非 `sqlite_store`）是因为它只是 `Arc<dyn Store>`，
/// **不需要 sqlx**——移动端用 rusqlite 实现同一个 trait 时也用得上。
pub type SharedStore = Arc<dyn Store>;

/// SQLite 生产实现。定义在 `sqlite_store`（需 sqlx），从这里 re-export
/// 是为了让既有消费方（hub-api / hub-p2p）的
/// `use hub_core::store::{SharedStore, SqliteStore};` 一行不用改。
#[cfg(feature = "sqlx")]
pub use crate::sqlite_store::SqliteStore;
