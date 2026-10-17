package com.drafftink.homework.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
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
import com.drafftink.homework.ui.components.CorrectionBadge
import com.drafftink.homework.ui.components.SeverityBadge
import com.drafftink.homework.ui.components.StatusBadge
import com.drafftink.homework.ui.theme.Bg
import com.drafftink.homework.ui.theme.Border
import com.drafftink.homework.ui.theme.LevelOk
import com.drafftink.homework.ui.theme.LevelUrgent
import com.drafftink.homework.ui.theme.LevelWarn
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary
import com.drafftink.homework.ui.model.AlertSeverity
import com.drafftink.homework.ui.model.CorrectionStatus
import com.drafftink.homework.ui.model.StudentAssignmentRecord

/**
 * 学生详情页——单个学生的作业历史与订正追踪。
 *
 * L1: 学生信息 + 整体统计（提交率/订正率/预警状态）
 * L2: 作业历史列表（按时间倒序，每次作业一行）
 * L3: 预警记录（折叠区）
 */
@Composable
fun StudentDetailScreen(
    studentName: String,
    studentNumber: String,
    topSeverity: AlertSeverity?,
    totalAssignments: Int,
    submittedCount: Int,
    correctionDone: Int,
    correctionTotal: Int,
    records: List<StudentAssignmentRecord>,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(Bg),
    ) {
        // ── L1: 学生信息 + 统计 ──
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(Panel)
                .padding(horizontal = 16.dp, vertical = 16.dp),
        ) {
            // 姓名 + 预警级别
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = studentName,
                    color = TextPrimary,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.Bold,
                )
                if (topSeverity != null) {
                    SeverityBadge(
                        severity = topSeverity,
                        modifier = Modifier.padding(start = 10.dp),
                    )
                }
            }
            Text(
                text = "学号：$studentNumber",
                color = TextMuted,
                fontSize = 13.sp,
                modifier = Modifier.padding(top = 4.dp),
            )

            // 统计数据行
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 14.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                StatMini(
                    label = "作业次数",
                    value = totalAssignments.toString(),
                    accent = TextMuted,
                    modifier = Modifier.weight(1f),
                )
                StatMini(
                    label = "提交率",
                    value = "${(submittedCount.toFloat() / totalAssignments * 100).toInt()}%",
                    accent = LevelOk,
                    subValue = "$submittedCount/$totalAssignments",
                    modifier = Modifier.weight(1f),
                )
                StatMini(
                    label = "订正率",
                    value = if (correctionTotal == 0) "—" else "${(correctionDone.toFloat() / correctionTotal * 100).toInt()}%",
                    accent = LevelWarn,
                    subValue = "$correctionDone/$correctionTotal",
                    modifier = Modifier.weight(1f),
                )
            }
        }

        // 作业历史标题
        Text(
            text = "作业历史",
            color = TextPrimary,
            fontSize = 16.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 8.dp),
        )

        // ── L2: 作业历史列表 ──
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
        ) {
            items(records) { record ->
                StudentAssignmentRow(record = record)
            }
            item {
                Box(modifier = Modifier.padding(bottom = 24.dp))
            }
        }
    }
}

/**
 * 小型统计卡片——学生详情页顶部用。
 */
@Composable
private fun StatMini(
    label: String,
    value: String,
    accent: androidx.compose.ui.graphics.Color,
    modifier: Modifier = Modifier,
    subValue: String? = null,
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .background(Panel2)
            .padding(vertical = 10.dp, horizontal = 12.dp),
    ) {
        Column {
            Text(
                text = label,
                color = TextMuted,
                fontSize = 11.sp,
            )
            Text(
                text = value,
                color = accent,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.padding(top = 2.dp),
            )
            if (subValue != null) {
                Text(
                    text = subValue,
                    color = TextMuted,
                    fontSize = 11.sp,
                )
            }
        }
    }
}

/**
 * 学生作业记录行——日期 + 标题 + 状态 + 成绩 + 订正状态。
 */
@Composable
private fun StudentAssignmentRow(
    record: StudentAssignmentRecord,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(Panel)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // 日期列
        Column(modifier = Modifier.width(64.dp)) {
            Text(
                text = record.date.substring(5), // MM-DD
                color = TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
            )
            Text(
                text = record.subject,
                color = TextMuted,
                fontSize = 11.sp,
            )
        }

        // 标题
        Column(
            modifier = Modifier.weight(1f),
        ) {
            Text(
                text = record.title,
                color = TextPrimary,
                fontSize = 14.sp,
                maxLines = 1,
            )
            Row(
                modifier = Modifier.padding(top = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                StatusBadge(status = record.status)
                if (record.correctionStatus != CorrectionStatus.NONE) {
                    CorrectionBadge(
                        status = record.correctionStatus,
                        modifier = Modifier.padding(start = 6.dp),
                    )
                }
            }
        }

        // 成绩
        Text(
            text = record.score ?: "—",
            color = if (record.score != null) TextPrimary else TextMuted,
            fontSize = 16.sp,
            fontWeight = FontWeight.Medium,
        )
    }
    // 分隔线
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .size(width = 0.dp, height = 0.5.dp)
            .background(Panel2)
            .padding(start = 80.dp),
    )
}
