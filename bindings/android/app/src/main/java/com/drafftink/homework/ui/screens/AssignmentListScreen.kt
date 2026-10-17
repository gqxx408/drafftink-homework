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
import com.drafftink.homework.ui.components.AssignmentRow
import com.drafftink.homework.ui.components.FilterChipRow
import com.drafftink.homework.ui.theme.Bg
import com.drafftink.homework.ui.theme.LevelOk
import com.drafftink.homework.ui.theme.LevelWarn
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary
import com.drafftink.homework.ui.model.AssignmentSummary

/**
 * 作业列表页——按时间倒序展示所有作业。
 *
 * 核心信息：
 * - 每次作业的提交率（进度条 + 数字）
 * - 订正完成情况
 * - 学科标签
 *
 * 筛选维度：全部 / 未交预警 / 待订正 / 二次订正
 */
@Composable
fun AssignmentListScreen(
    assignments: List<AssignmentSummary>,
    onAssignmentClick: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    var filterIndex by remember { mutableStateOf(0) }

    val filtered = when (filterIndex) {
        1 -> assignments.filter { it.missingCount > 0 }       // 未交预警
        2 -> assignments.filter { it.correctionPending > 0 }   // 待订正
        3 -> assignments.filter { it.correctionRe > 0 }        // 二次订正
        else -> assignments
    }

    val filterLabels = listOf(
        "全部" to assignments.size,
        "有未交" to assignments.count { it.missingCount > 0 },
        "待订正" to assignments.count { it.correctionPending > 0 },
        "二次订正" to assignments.count { it.correctionRe > 0 },
    )

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(Bg),
    ) {
        // 顶部标题区
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Text(
                text = "作业列表",
                color = TextPrimary,
                fontSize = 20.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = "共 ${assignments.size} 次作业",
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

        // 作业列表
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
                            1 -> "全部已交，没有未交"
                            2 -> "全部订正完毕"
                            3 -> "没有二次订正项"
                            else -> "还没有作业"
                        },
                        color = TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.padding(top = 12.dp),
                    )
                    Text(
                        text = when (filterIndex) {
                            1 -> "全班提交率 100%"
                            2 -> "订正完成率 100%"
                            3 -> "一次通过，无需二次订正"
                            else -> "点击 + 添加第一次作业"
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

                items(filtered) { assignment ->
                    AssignmentRow(
                        title = assignment.title,
                        date = assignment.date,
                        subject = assignment.subject,
                        submitted = assignment.submittedCount,
                        total = assignment.totalStudents,
                        correctionDone = assignment.correctionDone,
                        correctionTotal = assignment.needsCorrection,
                        onClick = { onAssignmentClick(assignment.id) },
                    )
                }

                item { Box(modifier = Modifier.padding(bottom = 24.dp)) }
            }
        }
    }
}
