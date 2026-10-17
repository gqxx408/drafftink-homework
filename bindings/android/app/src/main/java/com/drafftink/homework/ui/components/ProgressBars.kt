package com.drafftink.homework.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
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
import com.drafftink.homework.ui.theme.LevelOk
import com.drafftink.homework.ui.theme.LevelWarn
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary

/**
 * 订正进度条——单色渐变，语义色只在进度条填充上。
 * 三段：已订正（绿）/ 待订正（橙）/ 二次订正（红）
 * 但为避免"满屏色块"疲劳，只显示主进度（已订正），
 * 待订正和二次订正在文字中标注。
 */
@Composable
fun CorrectionProgressBar(
    done: Int,
    total: Int,
    pending: Int = 0,
    reCorrect: Int = 0,
    modifier: Modifier = Modifier,
) {
    val progress = if (total == 0) 0f else done.toFloat() / total

    Column(modifier = modifier) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(10.dp)
                    .clip(RoundedCornerShape(999))
                    .background(Panel2)
                    .borderThin(Border, RoundedCornerShape(999))
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth(progress.coerceIn(0f, 1f))
                        .height(10.dp)
                        .background(LevelOk)
                )
            }
            Text(
                text = "${(progress * 100).toInt()}%",
                color = TextMuted,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                modifier = Modifier.padding(start = 10.dp),
            )
        }
        if (pending > 0 || reCorrect > 0) {
            Text(
                text = buildString {
                    append("已订正 $done/$total")
                    if (pending > 0) append(" · 待订正 $pending")
                    if (reCorrect > 0) append(" · 二次订正 $reCorrect")
                },
                color = TextMuted,
                fontSize = 12.sp,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
    }
}

/**
 * 提交率进度条——更简洁，只用在列表行。
 */
@Composable
fun SubmissionRateBar(
    submitted: Int,
    total: Int,
    modifier: Modifier = Modifier,
) {
    val rate = if (total == 0) 0f else submitted.toFloat() / total
    val color = when {
        rate >= 0.95f -> LevelOk
        rate >= 0.8f -> LevelWarn
        else -> LevelWarn
    }

    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .weight(1f)
                .height(8.dp)
                .clip(RoundedCornerShape(999))
                .background(Panel2)
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth(rate.coerceIn(0f, 1f))
                    .height(8.dp)
                    .background(color)
            )
        }
        Text(
            text = "$submitted/$total",
            color = TextMuted,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}

// 辅助：细边框
private fun Modifier.borderThin(color: androidx.compose.ui.graphics.Color, shape: androidx.compose.ui.graphics.Shape): Modifier =
    this.then(Modifier.border(1.dp, color, shape))
