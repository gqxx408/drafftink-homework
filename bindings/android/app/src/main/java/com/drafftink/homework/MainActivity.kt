package com.drafftink.homework

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.Composable
import androidx.compose.ui.tooling.preview.Preview
import com.drafftink.homework.ui.HomeworkApp

/**
 * 主 Activity——承载 Jetpack Compose UI。
 *
 * 原有的 FFI 验证逻辑保留（见 git history），这里替换为完整的 UI 入口。
 * 真实数据接入：通过 ViewModel + HomeworkCore FFI 从 Rust 侧获取，
 * 目前使用 MockData 进行 UI 预览和开发。
 */
class MainActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        setContent {
            HomeworkApp()
        }
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
fun AppPreview() {
    HomeworkApp()
}
