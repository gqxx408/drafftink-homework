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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.drafftink.homework.ui.components.FilterChipRow
import com.drafftink.homework.ui.components.SeverityBadge
import com.drafftink.homework.ui.theme.Bg
import com.drafftink.homework.ui.theme.LevelOk
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary
import com.drafftink.homework.ui.model.AlertItem
import com.drafftink.homework.ui.model.AlertSeverity

/**
 * 预警中心页——按严重度展示所有需要关注的学生。
 *
 * 设计原则（UI 规范 §4.2）：
 * - 默认只显示 🔴 + 🟠，🟡 收进筛选
 * - 卡片流（非表格）：触发依据 + 建议动作
 * - 空状态给正向反馈
 */
@Composable
fun AlertsScreen(
    alerts: List<AlertItem>,
    onAlertClick: (AlertItem) -> Unit,
    onStudentClick: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    var filterIndex by remember { mutableStateOf(0) }

    val filtered = when (filterIndex) {
        1 -> alerts.filter { it.severity == AlertSeverity.HIGH && !it.acknowledged }
        2 -> alerts.filter { it.severity == AlertSeverity.MEDIUM && !it.acknowledged }
        3 -> alerts.filter { it.severity == AlertSeverity.LOW && !it.acknowledged }
        4 -> alerts.filter { it.acknowledged }
        else -> alerts.filter { !it.acknowledged }  // 默认：未处理的
    }

    val filterLabels = listOf(
        "待处理" to alerts.count { !it.acknowledged },
        "🔴 紧急" to alerts.count { it.severity == AlertSeverity.HIGH && !it.acknowledged },
        "🟠 预警" to alerts.count { it.severity == AlertSeverity.MEDIUM && !it.acknowledged },
        "🟡 关注" to alerts.count { it.severity == AlertSeverity.LOW && !it.acknowledged },
        "已处理" to alerts.count { it.acknowledged },
    )

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(Bg),
    ) {
        // 顶部标题
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Text(
                text = "预警中心",
                color = TextPrimary,
                fontSize = 20.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = "共 ${alerts.count { !it.acknowledged }} 条待处理",
                color = TextMuted,
                fontSize = 13.sp,
                modifier = Modifier.padding(top = 2.dp),
            )
        }

        // 筛选器
        FilterChipRow(
            filters = filterLabels,
            selectedIndex = filterIndex,
            onSelect = { filterIndex = it },
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
        )

        // 预警列表
        if (filtered.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(horizontal = 16.dp, vertical = 32.dp),
                contentAlignment = Alignment.TopCenter,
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
                        text = when (filterIndex) {
                            4 -> "暂无已处理预警"
                            else -> "本周无预警"
                        },
                        color = TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.padding(top = 12.dp),
                    )
                    Text(
                        text = when (filterIndex) {
                            4 -> "处理过的预警会显示在这里"
                            else -> "全班状态良好，继续保持"
                        },
                        color = TextMuted,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                item { Box(modifier = Modifier.padding(top = 8.dp)) }

                items(filtered) { alert ->
                    AlertCard(
                        alert = alert,
                        onClick = { onAlertClick(alert) },
                        onStudentClick = { onStudentClick(alert.studentId) },
                    )
                }

                item { Box(modifier = Modifier.padding(bottom = 24.dp)) }
            }
        }
    }
}

/**
 * 预警卡片——触发依据 + 学生信息 + 级别徽章。
 */
@Composable
private fun AlertCard(
    alert: AlertItem,
    onClick: () -> Unit,
    onStudentClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val barColor = when (alert.severity) {
        AlertSeverity.HIGH -> androidx.compose.ui.graphics.Color(0xFFFF5C5C)
        AlertSeverity.MEDIUM -> androidx.compose.ui.graphics.Color(0xFFFFD166)
        AlertSeverity.LOW -> androidx.compose.ui.graphics.Color(0xFFB8A13C)
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(Panel)
            .clickable(onClick = onClick)
            .padding(14.dp),
    ) {
        // 顶部：学生姓名 + 级别徽章
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // 左侧色条
            Box(
                modifier = Modifier
                    .size(width = 4.dp, height = 32.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(barColor)
            )

            Column(modifier = Modifier.padding(start = 10.dp)) {
                Text(
                    text = alert.studentName,
                    color = TextPrimary,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    text = alert.studentNumber,
                    color = TextMuted,
                    fontSize = 12.sp,
                )
            }

            Box(modifier = Modifier.weight(1f))

            SeverityBadge(severity = alert.severity)
        }

        // 触发原因
        Text(
            text = alert.reason,
            color = TextPrimary,
            fontSize = 14.sp,
            modifier = Modifier.padding(top = 10.dp),
        )

        // 底部：学科 + 时间
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .background(Panel2)
            ) {
                Text(
                    text = alert.subject,
                    color = TextMuted,
                    fontSize = 11.sp,
                    modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                )
            }
            Text(
                text = " · ${alert.examType}",
                color = TextMuted,
                fontSize = 12.sp,
            )
            Box(modifier = Modifier.weight(1f))
            Text(
                text = alert.createdAt,
                color = TextMuted,
                fontSize = 12.sp,
            )
        }

        // 已处理标记
        if (alert.acknowledged) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 10.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(LevelOk.copy(alpha = 0.1f)),
            ) {
                Text(
                    text = "✓ 已处理",
                    color = LevelOk,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                )
            }
        }
    }
}
