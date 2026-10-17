package com.drafftink.homework

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import uniffi.homework_android_uniffi.AlertCursor
import uniffi.homework_android_uniffi.Core
import uniffi.homework_android_uniffi.CoreConfig
import uniffi.homework_android_uniffi.createCore
import java.io.File

/**
 * 测试用的入口。
 *
 * ## 为什么有两套（裸 `Core` 与 [HomeworkCore] 门面）
 *
 * - 冒烟测试要验的是**FFI 边界本身**：参数编解码、错误码在异常里怎么回来、
 *   `dispose` 之后调用是不是可预期地报错而不是 abort 掉 JVM。
 *   这类断言必须站在裸 `Core` 上，套一层门面会把错误吞掉。
 * - 写路径测试要走**门面**：那儿关心的是「按钮按下后结果怎么回来」，
 *   也就是 Kotlin 层自己加的那层（事件关联、超时、取消传播）。
 *
 * ⚠️ JVM 冒烟测试的前提：uniffi 的 `.dll` 必须在 `java.library.path` 里
 * （见 `app/build.gradle.kts` 的 `test { systemProperty }`）。
 * 没配好时测试用 `Assume` 跳过——「.so 没找到」是环境问题，
 * 但绝不能静默「通过」（那等于没测）。
 */
object CoreFactory {

    private fun libLoaded(): Boolean = runCatching {
        Core::class.java.getDeclaredMethod("getAlerts", Int::class.java, AlertCursor::class.java, kotlin.UInt::class.java)
        true
    }.getOrDefault(false)

    /**
     * JVM 上没 native 库时返回 true，让测试用 `Assume` 跳过。
     *
     * ⚠️ 「跳过」默认是**静默的**：构建绿、用例数也不少，其实一条没跑。
     * 所以留了 `-Dhw.requireNative=true` 的开关：CI 上把「环境没备好」
     * 升级成「失败」，逼着把 native 库先编出来。
     */
    fun shouldSkip(): Boolean =
        if (System.getProperty("hw.requireNative", "false").toBoolean()) false else !libLoaded()

    /** 跳过原因，打印在测试输出里（否则只看到「跳过了」，不知道为什么）。 */
    fun skipReason(): String =
        if (shouldSkip()) "未找到 uniffi native 库：先跑 scripts/build-android.sh" else ""

    /**
     * 创建裸 `Core`（不经门面），失败时返回 `Result.failure`（不抛），
     * 便于测试断言「该拒的拒了」。
     *
     * ⚠️ 必须显式 `start()`：`createCore` 只建对象。
     * 忘了 start 会让「未 start 就提交应报错」这条测试**通过得很假**
     * （它本来就会因为没 start 而报错，掩盖了真正的被测行为）。
     */
    fun createForTest(config: CoreConfig, dbPath: String): Result<Core> = runCatching {
        val core = createCore(config, dbPath)
        core.start()
        core
    }

    /**
     * 创建门面（不碰 `Context`，JVM 单测拿不到 [android.content.Context]）。
     */
    suspend fun createFacadeForTest(
        db: File,
        config: CoreConfig = HomeworkCore.defaultConfig(),
        scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default),
    ): Result<HomeworkCore> = HomeworkCore.createForDb(db, config, scope)
}

/** 在 IO 线程跑一段阻塞调用（`getAlerts` 是阻塞的，不能放主线程）。 */
suspend fun <T> runBlockingIo(block: () -> T): T = withContext(Dispatchers.IO) { block() }

/**
 * 非挂起版的 [runBlockingIo]，供 `runCatching` 里用。
 *
 * ⚠️ 参数必须是 `suspend () -> T` 而不是 `() -> T`：里面要调 [HomeworkCore]
 * 的挂起方法（比如 `getAlerts` 之外那些带 `withContext` 的），
 * 写成非挂起 lambda 会编译报「只能在协程体内调用挂起函数」——
 * 那个错看着像调用点的问题，其实是这里漏了 `suspend`。
 */
fun <T> blockingIo(block: suspend () -> T): T = runBlocking(Dispatchers.IO) { block() }
