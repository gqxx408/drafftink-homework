package com.drafftink.homework.ui.screens

import androidx.compose.foundation.layout.RowScope
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.unit.sp
import com.drafftink.homework.ui.theme.Accent
import com.drafftink.homework.ui.theme.Panel
import com.drafftink.homework.ui.theme.TextMuted
import com.drafftink.homework.ui.theme.TextPrimary

/**
 * 底部导航栏——三个主 Tab：概览 / 作业 / 预警
 *
 * 沿用 Material3 NavigationBar，适配暗色主题。
 */
@Composable
fun BottomNavBar(
    currentRoute: String,
    onNavigate: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    NavigationBar(
        modifier = modifier,
        containerColor = Panel,
        contentColor = TextMuted,
    ) {
        NavItem(
            label = "概览",
            icon = "📊",
            selected = currentRoute == "dashboard",
            onClick = { onNavigate("dashboard") },
        )
        NavItem(
            label = "作业",
            icon = "📝",
            selected = currentRoute == "assignments",
            onClick = { onNavigate("assignments") },
        )
        NavItem(
            label = "预警",
            icon = "⚠️",
            selected = currentRoute == "alerts",
            onClick = { onNavigate("alerts") },
        )
    }
}

@Composable
private fun RowScope.NavItem(
    label: String,
    icon: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    NavigationBarItem(
        selected = selected,
        onClick = onClick,
        icon = {
            Text(
                text = icon,
                fontSize = 20.sp,
            )
        },
        label = {
            Text(
                text = label,
                fontSize = 12.sp,
            )
        },
        colors = NavigationBarItemDefaults.colors(
            selectedIconColor = Accent,
            selectedTextColor = Accent,
            unselectedIconColor = TextMuted,
            unselectedTextColor = TextMuted,
            indicatorColor = Panel,
        ),
    )
}
