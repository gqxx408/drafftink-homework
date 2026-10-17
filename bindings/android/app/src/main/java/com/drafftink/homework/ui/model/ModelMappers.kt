package com.drafftink.homework.ui.model

import uniffi.homework_android_uniffi.AlertDto
import uniffi.homework_android_uniffi.AssignmentSummary
import uniffi.homework_android_uniffi.ClassOverview
import uniffi.homework_android_uniffi.StudentHistory
import uniffi.homework_android_uniffi.StudentRecord
import uniffi.homework_android_uniffi.SubmissionDetail

/**
 * FFI DTO（[uniffi.homework_android_uniffi] 生成）↔ Compose UiModel 的桥梁。
 *
 * ## 为什么放这里而不是在 [HomeworkCore] 里
 *
 * `HomeworkCore` 只负责「把阻塞 FFI 调用包进 `Dispatchers.IO` + 错误脱敏」，
 * 它是**传输层**；而「库里的字面量（已交/未交/High…）转成 UI 枚举」
 * 是**展示层**的活。两者分离后，改一处枚举标签不必动 FFI 门面。
 *
 * ## 字面量映射口径（必须与 `local_warnings` / `submissions` 的落库值逐字一致）
 *
 * - `submissions.status` ∈ {已交/未交/补交/免做}
 * - `submissions.correction_status` ∈ {无需订正/待订正/已订正/二次订正}
 * - `local_warnings.severity` ∈ {High/Medium/Low}
 * - `assignments.exam_type` ∈ {regular/homework/quiz/mock/midterm/final/competition}
 *
 * 未知值**不崩溃**（回落到安全默认），但会静默——所以每条映射都注释了
 * 它对应哪个库字面量，方便对拍。真要「未知即报错」，留给后续的契约测试。
 */

// ───────────────────────────── 字面量 → 枚举 ─────────────────────────────

/** `submissions.status` 中文字面量 → [SubmissionStatus]。未知回落 MISSING。 */
private fun String.toSubmissionStatus(): SubmissionStatus = when (this) {
    "已交" -> SubmissionStatus.SUBMITTED
    "未交" -> SubmissionStatus.MISSING
    "补交" -> SubmissionStatus.LATE
    "免做" -> SubmissionStatus.EXEMPT
    else -> SubmissionStatus.MISSING
}

/** `submissions.correction_status` 中文字面量 → [CorrectionStatus]。未知回落 NONE。 */
private fun String.toCorrectionStatus(): CorrectionStatus = when (this) {
    "无需订正" -> CorrectionStatus.NONE
    "待订正" -> CorrectionStatus.PENDING
    "已订正" -> CorrectionStatus.DONE
    "二次订正" -> CorrectionStatus.RE_CORRECT
    else -> CorrectionStatus.NONE
}

/** `local_warnings.severity` 英文字面量 → [AlertSeverity]（非空，供预警卡片用）。未知回落 LOW。 */
private fun String.toAlertSeverity(): AlertSeverity = when (this) {
    "High" -> AlertSeverity.HIGH
    "Medium" -> AlertSeverity.MEDIUM
    "Low" -> AlertSeverity.LOW
    else -> AlertSeverity.LOW
}

/** 同上，但接收 `null`（[StudentHistory.topSeverity] 等可空档）→ `null`。 */
fun String?.toAlertSeverityOrNull(): AlertSeverity? = when (this) {
    "High" -> AlertSeverity.HIGH
    "Medium" -> AlertSeverity.MEDIUM
    "Low" -> AlertSeverity.LOW
    else -> null
}

/** `assignments.exam_type` 英文字面量 → [ExamType]。未知回落 REGULAR（常规）。 */
private fun String.toExamType(): ExamType = when (this) {
    "regular" -> ExamType.REGULAR
    "homework" -> ExamType.HOMEWORK
    "quiz" -> ExamType.QUIZ
    "mock" -> ExamType.MOCK
    "midterm" -> ExamType.MIDTERM
    "final" -> ExamType.FINAL
    "competition" -> ExamType.COMPETITION
    else -> ExamType.REGULAR
}

// ───────────────────────────── FFI DTO → UiModel ─────────────────────────────

fun ClassOverview.toUiModel(): DashboardStats = DashboardStats(
    className = className,
    totalStudents = totalStudents,
    todayAssignments = todayAssignments,
    todaySubmitted = todaySubmitted,
    todayMissing = todayMissing,
    pendingCorrection = pendingCorrection,
    reCorrection = reCorrection,
    urgentAlerts = urgentAlerts,
    warnAlerts = warnAlerts,
    watchAlerts = watchAlerts,
)

// ⚠️ 接收者必须写成 FFI 全限定名：本文件与 UiModels 同在 `ui.model` 包，
// 同包类优先于 import，若只写 `AssignmentSummary` 扩展会绑到 UiModel 自己，
// 而调用点 `ffiAssignmentSummary.toUiModel()`（FFI 实例）就找不到这个扩展 → 编译失败。
// 返回类型必须写 app model 全限定名：本文件 import 了 `uniffi...AssignmentSummary`，
// 若只写 `AssignmentSummary`，返回类型会绑到被 import 遮蔽的 FFI 类型 →
// 调用点 `it.toUiModel()` 推断成 FFI 类型，与 `List<model.AssignmentSummary>` 不符。
fun uniffi.homework_android_uniffi.AssignmentSummary.toUiModel(): com.drafftink.homework.ui.model.AssignmentSummary = AssignmentSummary(
    id = id,
    date = date,
    title = title,
    subject = subject,
    examType = examType.toExamType(),
    totalStudents = totalStudents,
    submittedCount = submittedCount,
    missingCount = missingCount,
    correctionDone = correctionDone,
    correctionPending = correctionPending,
    correctionRe = correctionRe,
    needsCorrection = needsCorrection,
)

fun SubmissionDetail.toUiModel(): SubmissionRecord = SubmissionRecord(
    studentId = studentId,
    studentNumber = studentNumber,
    studentName = studentName,
    status = status.toSubmissionStatus(),
    score = score,
    correctionStatus = correctionStatus.toCorrectionStatus(),
    topSeverity = topSeverity.toAlertSeverityOrNull(),
)

fun StudentRecord.toUiModel(): StudentAssignmentRecord = StudentAssignmentRecord(
    assignmentId = assignmentId,
    date = date,
    title = title,
    subject = subject,
    status = status.toSubmissionStatus(),
    score = score,
    correctionStatus = correctionStatus.toCorrectionStatus(),
)

fun AlertDto.toUiModel(): AlertItem = AlertItem(
    warningId = warningId,
    studentId = studentId,
    studentName = studentName,
    studentNumber = studentNumber,
    reason = reason,
    severity = severity.toAlertSeverity(),
    subject = subject,
    examType = examType,
    createdAt = createdAt,
    acknowledged = status == "Acknowledged",
)
