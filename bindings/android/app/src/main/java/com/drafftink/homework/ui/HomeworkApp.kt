package com.drafftink.homework.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.drafftink.homework.HomeworkCore
import com.drafftink.homework.ui.model.AlertItem
import com.drafftink.homework.ui.model.AssignmentSummary
import com.drafftink.homework.ui.model.DashboardStats
import com.drafftink.homework.ui.model.MockAlerts
import com.drafftink.homework.ui.model.MockAssignments
import com.drafftink.homework.ui.model.MockDashboardStats
import com.drafftink.homework.ui.model.SubmissionRecord
import com.drafftink.homework.ui.model.toAlertSeverityOrNull
import com.drafftink.homework.ui.model.toUiModel
import com.drafftink.homework.ui.screens.AlertsScreen
import com.drafftink.homework.ui.screens.AssignmentDetailScreen
import com.drafftink.homework.ui.screens.AssignmentListScreen
import com.drafftink.homework.ui.screens.BottomNavBar
import com.drafftink.homework.ui.screens.DashboardScreen
import com.drafftink.homework.ui.screens.StudentDetailScreen
import com.drafftink.homework.ui.theme.Bg
import com.drafftink.homework.ui.theme.HomeworkTheme
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.TextPrimary
import uniffi.homework_android_uniffi.StudentHistory

/**
 * 应用根组件——管理导航状态，并从 Rust Core 拉取真实数据。
 *
 * ## 数据来源
 *
 * 五个页面全部由 `HomeworkCore`（FFI 门面）直连 Rust core：
 * - 首页概览 ← `getClassOverview`
 * - 作业列表 ← `getAssignments`
 * - 作业详情 ← `getAssignmentSubmissions`（逐生提交）
 * - 学生详情 ← `getStudentHistory`（作业历史）
 * - 预警中心 ← `getAlerts`（已有读方法）
 *
 * 全部走 `Dispatchers.IO`（FFI 调用是阻塞的 SQLite IO），且**任一环节抛错**
 * 都会回落到 `MockData`，保证预览态与异常态（如原生库未加载）不白屏。
 *
 * ## 当前班级
 *
 * 单班场景：固定看 `CLASS_ID = 1`。班级切换是后续迭代（app 端加班级选择器 +
 * 把 classId 透传给所有读方法）。
 */
@Composable
fun HomeworkApp() {
    HomeworkTheme {
        val context = LocalContext.current
        var currentRoute by remember { mutableStateOf("dashboard") }
        var selectedAssignmentId by remember { mutableStateOf<Int?>(null) }
        var selectedStudentId by remember { mutableStateOf<Int?>(null) }

        // 真实数据（加载失败回落到 Mock，保证预览/异常态不白屏）
        var core by remember { mutableStateOf<HomeworkCore?>(null) }
        var dashboard by remember { mutableStateOf<DashboardStats?>(null) }
        var assignments by remember { mutableStateOf<List<AssignmentSummary>>(emptyList()) }
        var alerts by remember { mutableStateOf<List<AlertItem>>(emptyList()) }
        var assignmentSubmissions by remember { mutableStateOf<List<SubmissionRecord>>(emptyList()) }
        var studentHistory by remember { mutableStateOf<StudentHistory?>(null) }

        val classId = 1 // 单班场景：当前只看 1 班

        // 初始化 Core + 拉首页 / 作业列表 / 预警（首屏三路并行由 IO 调度）
        LaunchedEffect(Unit) {
            try {
                val c = HomeworkCore.create(context).getOrNull() ?: return@LaunchedEffect
                core = c
                dashboard = c.getClassOverview(classId).toUiModel()
                assignments = c.getAssignments(classId).items.map { it.toUiModel() }
                alerts = c.getAlerts(classId).items.map { it.toUiModel() }
            } catch (_: Throwable) {
                // 预览 / 无原生库 / 库损坏：回落 Mock，界面仍可渲染
                dashboard = MockDashboardStats
                assignments = MockAssignments
                alerts = MockAlerts
            }
        }

        // 作业详情：选中后拉逐生提交快照
        LaunchedEffect(selectedAssignmentId) {
            val aid = selectedAssignmentId ?: return@LaunchedEffect
            val c = core ?: return@LaunchedEffect
            runCatching {
                assignmentSubmissions = c.getAssignmentSubmissions(classId, aid).map { it.toUiModel() }
            }.onFailure { assignmentSubmissions = emptyList() }
        }

        // 学生详情：选中后拉作业历史
        LaunchedEffect(selectedStudentId) {
            val sid = selectedStudentId ?: return@LaunchedEffect
            val c = core ?: return@LaunchedEffect
            runCatching {
                studentHistory = c.getStudentHistory(classId, sid)
            }.onFailure { studentHistory = null }
        }

        // Core 是 Arc，不靠 GC 释放：离开组合时显式 close
        DisposableEffect(Unit) { onDispose { core?.close() } }

        // 判断是否在二级详情页
        val isDetailPage = selectedAssignmentId != null || selectedStudentId != null

        Box(modifier = Modifier.fillMaxSize().background(Bg)) {
            Column(modifier = Modifier.fillMaxSize()) {
                // ── 顶部 App Bar ──
                TopAppBar(
                    title = when {
                        selectedAssignmentId != null -> "作业详情"
                        selectedStudentId != null -> "学生详情"
                        else -> ""
                    },
                    showBack = isDetailPage,
                    onBackClick = {
                        // 返回：优先清除学生选择，再清除作业选择
                        if (selectedStudentId != null) {
                            selectedStudentId = null
                        } else if (selectedAssignmentId != null) {
                            selectedAssignmentId = null
                        }
                    },
                )

                // ── 页面内容区 ──
                Box(modifier = Modifier.weight(1f)) {
                    when {
                        // 学生详情页（最高优先级，可能从作业详情再跳转）
                        selectedStudentId != null -> {
                            val h = studentHistory
                            if (h != null) {
                                StudentDetailScreen(
                                    studentName = h.studentName,
                                    studentNumber = h.studentNumber,
                                    topSeverity = h.topSeverity.toAlertSeverityOrNull(),
                                    totalAssignments = h.totalAssignments,
                                    submittedCount = h.submittedCount,
                                    correctionDone = h.correctionDone,
                                    correctionTotal = h.correctionTotal,
                                    records = h.records.map { it.toUiModel() },
                                )
                            } else {
                                LoadingPlaceholder()
                            }
                        }
                        // 作业详情页
                        selectedAssignmentId != null -> {
                            val summary = assignments.find { it.id == selectedAssignmentId }
                            AssignmentDetailScreen(
                                title = summary?.title ?: "",
                                date = summary?.date ?: "",
                                subject = summary?.subject ?: "",
                                totalStudents = summary?.totalStudents ?: 0,
                                submittedCount = summary?.submittedCount ?: 0,
                                correctionDone = summary?.correctionDone ?: 0,
                                correctionTotal = summary?.needsCorrection ?: 0,
                                submissions = assignmentSubmissions,
                                onStudentClick = { sid -> selectedStudentId = sid },
                            )
                        }
                        // 一级页面（底部 Tab 切换）
                        else -> {
                            when (currentRoute) {
                                "dashboard" -> {
                                    val s = dashboard
                                    if (s != null) {
                                        DashboardScreen(
                                            stats = s,
                                            recentAlerts = alerts.filter { !it.acknowledged },
                                            onAlertClick = { /* 展开预警详情 */ },
                                            onStudentClick = { sid -> selectedStudentId = sid },
                                            onViewAllAlerts = { currentRoute = "alerts" },
                                        )
                                    } else {
                                        LoadingPlaceholder()
                                    }
                                }
                                "assignments" -> AssignmentListScreen(
                                    assignments = assignments,
                                    onAssignmentClick = { aid -> selectedAssignmentId = aid },
                                )
                                "alerts" -> AlertsScreen(
                                    alerts = alerts,
                                    onAlertClick = { /* 处理预警 */ },
                                    onStudentClick = { sid -> selectedStudentId = sid },
                                )
                                else -> {
                                    val s = dashboard
                                    if (s != null) {
                                        DashboardScreen(
                                            stats = s,
                                            recentAlerts = alerts.filter { !it.acknowledged },
                                            onAlertClick = {},
                                            onStudentClick = { sid -> selectedStudentId = sid },
                                            onViewAllAlerts = { currentRoute = "alerts" },
                                        )
                                    } else {
                                        LoadingPlaceholder()
                                    }
                                }
                            }
                        }
                    }
                }

                // ── 底部导航栏（仅一级页面显示）──
                if (!isDetailPage) {
                    BottomNavBar(
                        currentRoute = currentRoute,
                        onNavigate = { route -> currentRoute = route },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
    }
}

/**
 * 顶部 App Bar——简单实现，避免引入 Toolbar 依赖。
 */
@Composable
private fun TopAppBar(
    title: String,
    showBack: Boolean,
    onBackClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier = modifier
            .fillMaxWidth()
            .background(Panel)
            .padding(horizontal = 4.dp, vertical = 4.dp),
    ) {
        if (showBack) {
            IconButton(
                onClick = onBackClick,
                modifier = Modifier.align(Alignment.CenterStart),
            ) {
                Text(
                    text = "←",
                    color = TextPrimary,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }
        if (title.isNotEmpty()) {
            Text(
                text = title,
                color = TextPrimary,
                fontSize = 17.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.align(Alignment.Center),
            )
        }
    }
}

/**
 * 加载占位——真实数据尚未返回（或异常回落前）的短暂空态。
 */
@Composable
private fun LoadingPlaceholder() {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Bg)
            .padding(16.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text = "加载中…", color = TextPrimary, fontSize = 14.sp)
    }
}
