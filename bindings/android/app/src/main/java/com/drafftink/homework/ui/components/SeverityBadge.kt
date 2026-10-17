package com.drafftink.homework.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.drafftink.homework.ui.theme.LevelOk
import com.drafftink.homework.ui.theme.LevelUrgent
import com.drafftink.homework.ui.theme.LevelWatch
import com.drafftink.homework.ui.theme.LevelWarn
import com.drafftink.homework.ui.model.AlertSeverity

/**
 * 预警级别徽章——色 + 图标 + 文字三合一。
 * 颜色永远带文字，红绿色盲友好。
 * 语义色只做小面积（角标、左边条），大面积一律骨架中性色。
 */
@Composable
fun SeverityBadge(
    severity: AlertSeverity,
    modifier: Modifier = Modifier,
) {
    val (color, icon, label) = when (severity) {
        AlertSeverity.HIGH -> Triple(LevelUrgent, "⚠", "紧急")
        AlertSeverity.MEDIUM -> Triple(LevelWarn, "▲", "预警")
        AlertSeverity.LOW -> Triple(LevelWatch, "●", "关注")
    }
    Box(
        modifier = modifier
            .clip(CircleShape)
            .background(color.copy(alpha = 0.15f))
            .border(1.dp, color.copy(alpha = 0.3f), CircleShape)
    ) {
        Text(
            text = "$icon $label",
            color = color,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
        )
    }
}

/**
 * 预警圆点——用在学生姓名旁，仅显示色点，不下钻时不占空间。
 * 透明色 = 无预警。
 */
@Composable
fun SeverityDot(
    severity: AlertSeverity?,
    modifier: Modifier = Modifier,
) {
    val color = when (severity) {
        AlertSeverity.HIGH -> LevelUrgent
        AlertSeverity.MEDIUM -> LevelWarn
        AlertSeverity.LOW -> LevelWatch
        null -> Color.Transparent
    }
    Box(
        modifier = modifier
            .size(8.dp)
            .clip(CircleShape)
            .background(color),
    )
}
