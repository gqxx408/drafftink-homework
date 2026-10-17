package com.drafftink.homework.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.drafftink.homework.ui.theme.Border
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.Panel2
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary

/**
 * 首页统计卡片——L1 结论层。
 * 数字 + 标签，一眼读出结论。
 * 语义色只用在左侧小色条上，大面积保持中性色。
 */
@Composable
fun StatCard(
    label: String,
    value: String,
    accentColor: Color,
    modifier: Modifier = Modifier,
    subtext: String? = null,
    onClick: (() -> Unit)? = null,
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .background(Panel)
            .border(1.dp, Border, RoundedCornerShape(14.dp))
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(14.dp),
    ) {
        Column {
            // 顶部小色条 + 标签
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Box(
                    modifier = Modifier
                        .size(width = 3.dp, height = 14.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(accentColor)
                )
                Text(
                    text = label,
                    color = TextMuted,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(start = 8.dp),
                )
            }
            // 大数字
            Text(
                text = value,
                color = TextPrimary,
                fontSize = 28.sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.padding(top = 6.dp),
            )
            // 副文本
            if (subtext != null) {
                Text(
                    text = subtext,
                    color = TextMuted,
                    fontSize = 12.sp,
                    modifier = Modifier.padding(top = 2.dp),
                )
            }
        }
    }
}

/**
 * 作业列表行——每次作业一行，显示提交率和订正进度。
 */
@Composable
fun AssignmentRow(
    title: String,
    date: String,
    subject: String,
    submitted: Int,
    total: Int,
    correctionDone: Int,
    correctionTotal: Int,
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
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            // 标题行
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = title,
                    color = TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Medium,
                )
                // 学科标签
                Box(
                    modifier = Modifier
                        .padding(start = 8.dp)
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
            }
            // 日期
            Text(
                text = date,
                color = TextMuted,
                fontSize = 12.sp,
            )
            // 提交率进度条
            SubmissionRateBar(
                submitted = submitted,
                total = total,
                modifier = Modifier.padding(top = 4.dp),
            )
            // 订正摘要
            Text(
                text = "订正：$correctionDone/$correctionTotal",
                color = TextMuted,
                fontSize = 12.sp,
            )
        }
        Text(
            text = "›",
            color = TextMuted,
            fontSize = 20.sp,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}

/**
 * 分段筛选器——作业详情页的状态筛选。
 */
@Composable
fun FilterChipRow(
    filters: List<Pair<String, Int>>,  // label to count
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(Panel2)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        filters.forEachIndexed { index, (label, count) ->
            val isSelected = index == selectedIndex
            Box(
                modifier = Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (isSelected) Panel else Color.Transparent)
                    .clickable { onSelect(index) }
                    .padding(vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = label,
                        color = if (isSelected) TextPrimary else TextMuted,
                        fontSize = 13.sp,
                        fontWeight = if (isSelected) FontWeight.Medium else FontWeight.Normal,
                    )
                    if (count > 0) {
                        Text(
                            text = count.toString(),
                            color = if (isSelected) TextPrimary else TextMuted,
                            fontSize = 11.sp,
                            modifier = Modifier
                                .padding(start = 4.dp)
                                .clip(RoundedCornerShape(999))
                                .background(if (isSelected) Panel2 else Panel)
                                .padding(horizontal = 6.dp, vertical = 1.dp),
                        )
                    }
                }
            }
        }
    }
}
