package com.drafftink.homework.ui.theme

import androidx.compose.ui.graphics.Color

// ── 骨架色（沿用桌面端 dark 主题） ──
val Bg = Color(0xFF14161A)
val Panel = Color(0xFF1C1F26)
val Panel2 = Color(0xFF232733)
val Border = Color(0xFF2C3140)
val TextPrimary = Color(0xFFE6E8EE)
val TextMuted = Color(0xFF9AA3B2)
val Accent = Color(0xFF4C8DFF)

// ── 预警语义色（与预警分级一一对应，禁作装饰） ──
val LevelUrgent = Color(0xFFFF5C5C)    // 🔴 紧急
val LevelWarn = Color(0xFFFFD166)      // 🟠 预警
val LevelWatch = Color(0xFFB8A13C)     // 🟡 关注（降饱和）
val LevelOk = Color(0xFF8CE99A)        // 🟢 已掌握/已处理

// ── 错因语义色（错题模块专用） ──
val CauseConcept = Color(0xFFC77DFF)
val CauseCompute = Color(0xFF4C8DFF)
val CauseRead = Color(0xFFF4A261)
val CauseCareless = Color(0xFF9AA3B2)

// ── 提交状态色 ──
val StatusSubmitted = LevelOk          // 已交
val StatusMissing = LevelUrgent        // 未交
val StatusLate = LevelWarn             // 补交
val StatusExempt = TextMuted           // 免做

// ── 订正状态色 ──
val CorrectionDone = LevelOk           // 已订正
val CorrectionPending = LevelWarn      // 待订正
val CorrectionRe = LevelUrgent         // 二次订正
val CorrectionNone = TextMuted         // 无需订正
