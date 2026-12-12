//! # hub-sdk
//!
//! 校本教学套件的 REST 客户端 SDK，封装对 hub-api 的全部调用，供各子套件集成。
pub mod client;
/// `GradeStore` 的 HTTP driver：C/S 架构里客户端读成绩单的实现
pub mod grade_store;

pub use client::{
    AssignmentWire, CauseCountsWire, ClassWire, CorrectionRowWire, HeatmapCellWire,
    HeatmapRowWire, HeatmapWire, HubClient, ImportReportWire, KnowledgePointWire, MasteryViewWire,
    RedoResultWire, ReviewItemWire, StudentWire, SubmissionDeltaWire, SubmissionWire,
    TeacherCommentWire, WarningWire, WrongQuestionWire,
};
pub use grade_store::HttpGradeStore;

use anyhow::Result;
use hub_core::models::{Subject, TeacherNote, UserId, Visibility};

/// 简单 demo：登录 hub-api 后保存一条教师备注。
/// 运行前需先启动 hub-api（cargo run -p hub-api）。
pub async fn demo() -> Result<()> {
    let client = HubClient::new("http://127.0.0.1:8080", "");
    // 使用默认管理员账号登录（main 启动时自动创建 admin / admin123）。
    client.login("admin", "admin123").await?;

    let note = TeacherNote {
        id: "demo-note-1".to_string(),
        student_id: "stu-1001".to_string(),
        author: UserId("admin".to_string()),
        subject: Subject::Math,
        timestamp: "2026-09-05T09:00:00Z".to_string(),
        content: "课堂表现良好，建议加大练习量。".to_string(),
        visibility: Visibility::SubjectGroup,
    };
    client.save_note("stu-1001", note).await?;

    let profile = client.get_profile("stu-1001").await?;
    tracing::debug!("profile: {profile:?}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::demo;

    /// 该测试需在本地先启动 hub-api 才能通过。
    #[tokio::test]
    async fn demo_against_running_server() {
        let _ = demo().await;
    }
}