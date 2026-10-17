package com.drafftink.homework.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.drafftink.homework.ui.components.SeverityBadge
import com.drafftink.homework.ui.components.StatCard
import com.drafftink.homework.ui.components.StudentCard
import com.drafftink.homework.ui.theme.Bg
import com.drafftink.homework.ui.theme.LevelOk
import com.drafftink.homework.ui.theme.LevelUrgent
import com.drafftink.homework.ui.theme.LevelWarn
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary
import com.drafftink.homework.ui.model.AlertSeverity
import com.drafftink.homework.ui.model.DashboardStats
import com.drafftink.homework.ui.model.AlertItem

/**
 * 首页概览——L1 结论层 + L2 行动层。
 *
 * 设计原则（来自 UI 设计规范 §2）：
 * - L1 用数字 + 颜色，不用图表开场
 * - L2 学生卡片一行半以内
 * - L3 一律懒加载，明细表不进首屏
 */
@Composable
fun DashboardScreen(
    stats: DashboardStats,
    recentAlerts: List<AlertItem>,
    onAlertClick: (AlertItem) -> Unit,
    onStudentClick: (Int) -> Unit,
    onViewAllAlerts: () -> Unit,
    modifier: Modifier = Modifier,
) {
    LazyColumn(
        modifier = modifier
            .fillMaxSize()
            .background(Bg)
            .padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        // ── 页面标题 ──
        item {
            Column(modifier = Modifier.padding(top = 12.dp)) {
                Text(
                    text = stats.className,
                    color = TextPrimary,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = "共 ${stats.totalStudents} 名学生 · 今日概览",
                    color = TextMuted,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(top = 2.dp),
                )
            }
        }

        // ── L1: 今日作业提交 ──
        item {
            SectionHeader(title = "今日作业")
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                StatCard(
                    label = "作业次数",
                    value = stats.todayAssignments.toString(),
                    accentColor = TextMuted,
                    modifier = Modifier.weight(1f),
                )
                StatCard(
                    label = "已交",
                    value = stats.todaySubmitted.toString(),
                    accentColor = LevelOk,
                    subtext = "未交 ${stats.todayMissing} 人",
                    modifier = Modifier.weight(1f),
                )
            }
        }

        // ── L1: 订正情况 ──
        item {
            SectionHeader(title = "订正追踪")
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                StatCard(
                    label = "待订正",
                    value = stats.pendingCorrection.toString(),
                    accentColor = LevelWarn,
                    modifier = Modifier.weight(1f),
                )
                StatCard(
                    label = "二次订正",
                    value = stats.reCorrection.toString(),
                    accentColor = LevelUrgent,
                    subtext = "需重点关注",
                    modifier = Modifier.weight(1f),
                )
            }
        }

        // ── L1: 预警概览 ──
        item {
            SectionHeader(
                title = "预警中心",
                action = "查看全部",
                onActionClick = onViewAllAlerts,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                StatCard(
                    label = "紧急",
                    value = stats.urgentAlerts.toString(),
                    accentColor = LevelUrgent,
                    modifier = Modifier.weight(1f),
                    onClick = onViewAllAlerts,
                )
                StatCard(
                    label = "预警",
                    value = stats.warnAlerts.toString(),
                    accentColor = LevelWarn,
                    modifier = Modifier.weight(1f),
                    onClick = onViewAllAlerts,
                )
                StatCard(
                    label = "关注",
                    value = stats.watchAlerts.toString(),
                    accentColor = androidx.compose.ui.graphics.Color(0xFFB8A13C),
                    modifier = Modifier.weight(1f),
                    onClick = onViewAllAlerts,
                )
            }
        }

        // ── L2: 需要关注的学生 ──
        if (recentAlerts.isNotEmpty()) {
            item {
                SectionHeader(title = "需要关注")
            }
            items(recentAlerts.take(5)) { alert ->
                StudentCard(
                    studentName = alert.studentName,
                    studentNumber = alert.studentNumber,
                    topSeverity = alert.severity,
                    reason = alert.reason,
                    onClick = { onStudentClick(alert.studentId) },
                    modifier = Modifier.padding(bottom = 8.dp),
                )
            }
        } else {
            item {
                EmptyState(
                    title = "本周无预警",
                    subtitle = "全班按时率优秀，继续保持",
                )
            }
        }

        // 底部留白
        item {
            Box(modifier = Modifier.padding(bottom = 24.dp))
        }
    }
}

/**
 * 区块标题 + 可选操作按钮。
 */
@Composable
private fun SectionHeader(
    title: String,
    action: String? = null,
    onActionClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            color = TextPrimary,
            fontSize = 16.sp,
            fontWeight = FontWeight.SemiBold,
        )
        if (action != null && onActionClick != null) {
            Box(modifier = Modifier.weight(1f))
            Text(
                    text = action,
                    color = TextMuted,
                    fontSize = 13.sp,
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .clickable { onActionClick() }
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                )
        }
    }
}

/**
 * 空状态——一句话 + 一个说明。
 * 不说"暂无数据"，给正向反馈。
 */
@Composable
private fun EmptyState(
    title: String,
    subtitle: String,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(Panel)
            .padding(vertical = 32.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Box(
                modifier = Modifier
                    .size(48.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(Panel2),
                contentAlignment = Alignment.Center,
            ) {
                Text(text = "✓", color = LevelOk, fontSize = 24.sp)
            }
            Text(
                text = title,
                color = TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                modifier = Modifier.padding(top = 12.dp),
            )
            Text(
                text = subtitle,
                color = TextMuted,
                fontSize = 13.sp,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
    }
}
