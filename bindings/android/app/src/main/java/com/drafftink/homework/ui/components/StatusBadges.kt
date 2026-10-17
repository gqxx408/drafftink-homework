package com.drafftink.homework.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.drafftink.homework.ui.theme.Border
import com.drafftink.homework.ui.theme.CorrectionDone
import com.drafftink.homework.ui.theme.CorrectionNone
import com.drafftink.homework.ui.theme.CorrectionPending
import com.drafftink.homework.ui.theme.CorrectionRe
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.StatusExempt
import com.drafftink.homework.ui.theme.StatusLate
import com.drafftink.homework.ui.theme.StatusMissing
import com.drafftink.homework.ui.theme.StatusSubmitted
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary
import com.drafftink.homework.ui.model.CorrectionStatus
import com.drafftink.homework.ui.model.SubmissionStatus

/**
 * 提交状态徽章——小面积色块 + 文字。
 * 语义色专用：红色=未交，绿色=已交，橙色=补交，灰色=免做
 */
@Composable
fun StatusBadge(
    status: SubmissionStatus,
    modifier: Modifier = Modifier,
) {
    val (color, label) = when (status) {
        SubmissionStatus.SUBMITTED -> StatusSubmitted to "已交"
        SubmissionStatus.MISSING -> StatusMissing to "未交"
        SubmissionStatus.LATE -> StatusLate to "补交"
        SubmissionStatus.EXEMPT -> StatusExempt to "免做"
    }
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(color.copy(alpha = 0.12f))
            .border(1.dp, color.copy(alpha = 0.25f), RoundedCornerShape(6.dp))
    ) {
        Text(
            text = label,
            color = color,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
        )
    }
}

/**
 * 订正状态徽章。
 */
@Composable
fun CorrectionBadge(
    status: CorrectionStatus,
    modifier: Modifier = Modifier,
) {
    val (color, label) = when (status) {
        CorrectionStatus.DONE -> CorrectionDone to "已订正"
        CorrectionStatus.PENDING -> CorrectionPending to "待订正"
        CorrectionStatus.RE_CORRECT -> CorrectionRe to "二次订正"
        CorrectionStatus.NONE -> CorrectionNone to "无需订正"
    }
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(color.copy(alpha = 0.12f))
            .border(1.dp, color.copy(alpha = 0.25f), RoundedCornerShape(6.dp))
    ) {
        Text(
            text = label,
            color = color,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
        )
    }
}

/**
 * 学生卡片——L2 行动层核心组件。
 * 一行半以内：姓名 + 预警圆点 + 触发原因一句话。
 */
@Composable
fun StudentCard(
    studentName: String,
    studentNumber: String,
    topSeverity: com.drafftink.homework.ui.model.AlertSeverity?,
    reason: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(Panel)
            .border(1.dp, Border, RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // 左侧预警色条（小面积语义色）
        val barColor = when (topSeverity) {
            com.drafftink.homework.ui.model.AlertSeverity.HIGH -> StatusMissing
            com.drafftink.homework.ui.model.AlertSeverity.MEDIUM -> StatusLate
            com.drafftink.homework.ui.model.AlertSeverity.LOW -> LevelWatchColor
            null -> Panel2
        }
        Box(
            modifier = Modifier
                .size(width = 4.dp, height = 32.dp)
                .clip(RoundedCornerShape(2.dp))
                .background(barColor)
        )

        Column(
            modifier = Modifier
                .padding(start = 12.dp)
                .weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                SeverityDot(severity = topSeverity)
                Text(
                    text = studentName,
                    color = TextPrimary,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.padding(start = 6.dp),
                )
                Text(
                    text = studentNumber,
                    color = TextMuted,
                    fontSize = 12.sp,
                    modifier = Modifier.padding(start = 8.dp),
                )
            }
            Text(
                text = reason,
                color = TextMuted,
                fontSize = 13.sp,
                maxLines = 1,
                modifier = Modifier.padding(top = 2.dp),
            )
        }

        // 右侧箭头
        Text(
            text = "›",
            color = TextMuted,
            fontSize = 20.sp,
        )
    }
}

private val LevelWatchColor = androidx.compose.ui.graphics.Color(0xFFB8A13C)
