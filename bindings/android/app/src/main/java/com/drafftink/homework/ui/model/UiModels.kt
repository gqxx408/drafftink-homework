package com.drafftink.homework.ui.model

// ── 提交状态 ──
enum class SubmissionStatus(val label: String) {
    SUBMITTED("已交"),
    MISSING("未交"),
    LATE("补交"),
    EXEMPT("免做"),
}

// ── 订正状态 ──
enum class CorrectionStatus(val label: String) {
    NONE("无需订正"),
    PENDING("待订正"),
    DONE("已订正"),
    RE_CORRECT("二次订正"),
}

// ── 预警严重度 ──
enum class AlertSeverity(val label: String) {
    HIGH("紧急"),
    MEDIUM("预警"),
    LOW("关注"),
}

// ── 作业类型 ──
enum class ExamType(val label: String) {
    REGULAR("常规"),
    HOMEWORK("回家作业"),
    QUIZ("随堂测"),
    MOCK("月考/模拟"),
    MIDTERM("期中考试"),
    FINAL("期末考"),
    COMPETITION("竞赛"),
}

// ── 班级 ──
data class ClassItem(
    val id: Int,
    val name: String,
    val studentCount: Int,
)

// ── 学生 ──
data class StudentItem(
    val id: Int,
    val studentNumber: String,
    val name: String,
    val topSeverity: AlertSeverity? = null,
)

// ── 作业摘要（列表用）──
data class AssignmentSummary(
    val id: Int,
    val date: String,
    val title: String,
    val subject: String,
    val examType: ExamType,
    val totalStudents: Int,
    val submittedCount: Int,     // 已交 + 补交
    val missingCount: Int,       // 未交
    val correctionDone: Int,     // 已订正
    val correctionPending: Int,  // 待订正
    val correctionRe: Int,       // 二次订正
    val needsCorrection: Int,    // 需要订正的总数
) {
    val submissionRate: Float
        get() = if (totalStudents == 0) 0f else submittedCount.toFloat() / totalStudents

    val correctionRate: Float
        get() = if (needsCorrection == 0) 1f else correctionDone.toFloat() / needsCorrection
}

// ── 单条提交记录（作业详情用）──
data class SubmissionRecord(
    val studentId: Int,
    val studentNumber: String,
    val studentName: String,
    val status: SubmissionStatus,
    val score: String?,
    val correctionStatus: CorrectionStatus,
    val topSeverity: AlertSeverity? = null,
)

// ── 预警卡片 ──
data class AlertItem(
    val warningId: String,
    val studentId: Int,
    val studentName: String,
    val studentNumber: String,
    val reason: String,
    val severity: AlertSeverity,
    val subject: String,
    val examType: String,
    val createdAt: String,
    val acknowledged: Boolean,
)

// ── 学生作业记录（学生详情用）──
data class StudentAssignmentRecord(
    val assignmentId: Int,
    val date: String,
    val title: String,
    val subject: String,
    val status: SubmissionStatus,
    val score: String?,
    val correctionStatus: CorrectionStatus,
)

// ── 首页统计 ──
data class DashboardStats(
    val className: String,
    val totalStudents: Int,
    // 今日概览
    val todayAssignments: Int,
    val todaySubmitted: Int,
    val todayMissing: Int,
    // 订正概览
    val pendingCorrection: Int,
    val reCorrection: Int,
    // 预警概览
    val urgentAlerts: Int,
    val warnAlerts: Int,
    val watchAlerts: Int,
)
