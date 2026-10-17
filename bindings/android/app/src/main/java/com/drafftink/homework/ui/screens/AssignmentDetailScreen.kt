package com.drafftink.homework.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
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
import com.drafftink.homework.ui.components.CorrectionBadge
import com.drafftink.homework.ui.components.CorrectionProgressBar
import com.drafftink.homework.ui.components.FilterChipRow
import com.drafftink.homework.ui.components.SeverityDot
import com.drafftink.homework.ui.components.StatusBadge
import com.drafftink.homework.ui.theme.Bg
import com.drafftink.homework.ui.theme.Border
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary
import com.drafftink.homework.ui.model.CorrectionStatus
import com.drafftink.homework.ui.model.SubmissionRecord
import com.drafftink.homework.ui.model.SubmissionStatus

/**
 * 作业详情页——清晰展示每位学生的提交与订正状态。
 *
 * 三层结构：
 * L1: 顶部统计（提交率、订正率）
 * L2: 分段筛选（全部/未交/待订正/二次订正）
 * L3: 学生列表（姓名 + 状态 + 成绩 + 订正状态）
 *
 * 每行信息密度控制：姓名 + 预警点 + 状态徽章 + 成绩 + 订正徽章
 */
@Composable
fun AssignmentDetailScreen(
    title: String,
    date: String,
    subject: String,
    totalStudents: Int,
    submittedCount: Int,
    correctionDone: Int,
    correctionTotal: Int,
    submissions: List<SubmissionRecord>,
    onStudentClick: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    var filterIndex by remember { mutableStateOf(0) }

    val filtered = when (filterIndex) {
        1 -> submissions.filter { it.status == SubmissionStatus.MISSING }   // 未交
        2 -> submissions.filter { it.correctionStatus == CorrectionStatus.PENDING }  // 待订正
        3 -> submissions.filter { it.correctionStatus == CorrectionStatus.RE_CORRECT } // 二次订正
        else -> submissions
    }

    val filterLabels = listOf(
        "全部" to submissions.size,
        "未交" to submissions.count { it.status == SubmissionStatus.MISSING },
        "待订正" to submissions.count { it.correctionStatus == CorrectionStatus.PENDING },
        "二次订正" to submissions.count { it.correctionStatus == CorrectionStatus.RE_CORRECT },
    )

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(Bg),
    ) {
        // ── L1: 顶部作业信息 + 统计 ──
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(Panel)
                .padding(horizontal = 16.dp, vertical = 14.dp),
        ) {
            Text(
                text = title,
                color = TextPrimary,
                fontSize = 18.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Row(
                modifier = Modifier.padding(top = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // 学科标签
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(4.dp))
                        .background(Panel2)
                ) {
                    Text(
                        text = subject,
                        color = TextMuted,
                        fontSize = 11.sp,
                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                    )
                }
                Text(
                    text = " · $date",
                    color = TextMuted,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(start = 2.dp),
                )
            }

            // 提交率 + 订正率 两行
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "提交率",
                        color = TextMuted,
                        fontSize = 12.sp,
                    )
                    Text(
                        text = "${(submittedCount.toFloat() / totalStudents * 100).toInt()}%",
                        color = TextPrimary,
                        fontSize = 22.sp,
                        fontWeight = FontWeight.Bold,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                    Text(
                        text = "$submittedCount / $totalStudents",
                        color = TextMuted,
                        fontSize = 12.sp,
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "订正率",
                        color = TextMuted,
                        fontSize = 12.sp,
                    )
                    Text(
                        text = if (correctionTotal == 0) "—" else "${(correctionDone.toFloat() / correctionTotal * 100).toInt()}%",
                        color = TextPrimary,
                        fontSize = 22.sp,
                        fontWeight = FontWeight.Bold,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                    Text(
                        text = "$correctionDone / $correctionTotal",
                        color = TextMuted,
                        fontSize = 12.sp,
                    )
                }
            }

            // 订正进度条
            if (correctionTotal > 0) {
                CorrectionProgressBar(
                    done = correctionDone,
                    total = correctionTotal,
                    pending = submissions.count { it.correctionStatus == CorrectionStatus.PENDING },
                    reCorrect = submissions.count { it.correctionStatus == CorrectionStatus.RE_CORRECT },
                    modifier = Modifier.padding(top = 12.dp),
                )
            }
        }

        // ── L2: 筛选器 ──
        FilterChipRow(
            filters = filterLabels,
            selectedIndex = filterIndex,
            onSelect = { filterIndex = it },
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
        )

        // ── L3: 学生列表 ──
        if (filtered.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(horizontal = 16.dp, vertical = 32.dp),
                contentAlignment = Alignment.TopCenter,
            ) {
                Text(
                    text = when (filterIndex) {
                        1 -> "全部已交，没有未交"
                        2 -> "全部订正完毕"
                        3 -> "没有二次订正项"
                        else -> "暂无学生"
                    },
                    color = TextMuted,
                    fontSize = 14.sp,
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
            ) {
                items(filtered) { record ->
                    SubmissionRow(
                        record = record,
                        onClick = { onStudentClick(record.studentId) },
                    )
                }
                item {
                    Box(modifier = Modifier.padding(bottom = 24.dp))
                }
            }
        }
    }
}

/**
 * 单行提交记录——学生姓名 + 预警点 + 状态 + 成绩 + 订正状态。
 *
 * 布局：
 * [预警色条] [姓名 学号] [状态徽章] [成绩] [订正徽章] →
 */
@Composable
private fun SubmissionRow(
    record: SubmissionRecord,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(Panel)
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // 左侧预警色条
        val barColor = when (record.topSeverity) {
            com.drafftink.homework.ui.model.AlertSeverity.HIGH -> androidx.compose.ui.graphics.Color(0xFFFF5C5C)
            com.drafftink.homework.ui.model.AlertSeverity.MEDIUM -> androidx.compose.ui.graphics.Color(0xFFFFD166)
            com.drafftink.homework.ui.model.AlertSeverity.LOW -> androidx.compose.ui.graphics.Color(0xFFB8A13C)
            null -> Panel2
        }
        Box(
            modifier = Modifier
                .size(width = 3.dp, height = 28.dp)
                .clip(RoundedCornerShape(2.dp))
                .background(barColor)
        )

        // 姓名 + 学号
        Column(
            modifier = Modifier
                .padding(start = 12.dp)
                .weight(1f),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                SeverityDot(severity = record.topSeverity)
                Text(
                    text = record.studentName,
                    color = TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.padding(start = 6.dp),
                )
            }
            Text(
                text = record.studentNumber,
                color = TextMuted,
                fontSize = 12.sp,
            )
        }

        // 成绩
        Text(
            text = record.score ?: "—",
            color = if (record.score != null) TextPrimary else TextMuted,
            fontSize = 16.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier
                .width(50.dp)
                .padding(end = 12.dp),
        )

        // 状态徽章
        StatusBadge(status = record.status)

        // 订正徽章（仅当需要订正时显示）
        if (record.correctionStatus != CorrectionStatus.NONE) {
            CorrectionBadge(
                status = record.correctionStatus,
                modifier = Modifier.padding(start = 8.dp),
            )
        }
    }
    // 分隔线
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(0.5.dp)
            .background(Panel2)
            .padding(start = 31.dp),  // 对齐到姓名列
    )
}
