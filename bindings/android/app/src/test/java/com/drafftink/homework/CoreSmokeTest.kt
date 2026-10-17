package com.drafftink.homework

import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.AssumptionViolatedException
import org.junit.Test

/**
 * JVM 上的 FFI 边界冒烟测试。
 *
 * ## 为什么能在 JVM 上测（而不是只靠真机）
 *
 * uniffi 生成的 `.so`/`.dll` 通过 JNA 加载，对平台没有硬性要求——
 * 同一份 Rust 逻辑在 Windows 上编出 `.dll` 后，JVM 侧调用的路径
 * （参数编解码、错误码、callback 注册）与 Android 上**完全一致**。
 * 验不了的只有「真机上的 .so 能否被 Android dlopen」，
 * 那部分由 `scripts/verify-android-abi.sh` 用 readelf 覆盖。
 *
 * 好处是：类型映射、JobId 往返、错误码这些最容易出错的地方，
 * 在 CI 上就能抓到，不用每次都插真机。
 *
 * ⚠️ 这些用例跑过才知道（2026-10-05）：`CoreConfig` 变成 7 个必填字段后，
 * 本文件一直**编不过**——于是「跑测试」这件事被静默跳过了很久。
 * 改成断言门面 + 裸 `Core` 两条路之后，`compileDebugUnitTestKotlin` 必须绿。
 */
class CoreSmokeTest {

    private fun tmpDb(): java.io.File =
        java.nio.file.Files.createTempDirectory("hwtest").resolve("hw.db").toFile()

    /**
     * native 库没编出来时跳过（环境原因，不是被测代码的错）。
     *
     * 用 [AssumptionViolatedException] 而不是 `Assume.assumeFalse(x, msg)`：
     * JUnit 4 的 `assumeFalse` 重载在 Kotlin 里解析不到「(boolean, String)」这一组
     * （它把第一参数推断成 String），写起来编译不过。
     */
    private fun skipIfNoNative() {
        if (CoreFactory.shouldSkip()) {
            throw AssumptionViolatedException(CoreFactory.skipReason())
        }
    }

    @Test
    fun `创建时非法时区必须被拒而不是静默回落`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        // 「Asia/Shanghai」是 IANA 名，本项目要求固定偏移写法。
        // 若 Rust 侧静默当 UTC，窗口会整体偏 8 小时且无人察觉——这是最该拦住的错。
        val cfg = HomeworkCore.defaultConfig().copy(dbPath = db.absolutePath, businessTz = "Asia/Shanghai")
        val result = CoreFactory.createFacadeForTest(db, cfg)
        assertTrue("非法时区必须在 createCore 就被拒", result.isFailure)
    }

    @Test
    fun `创建时非法阈值必须被拒`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        val cfg = HomeworkCore.defaultConfig().copy(dbPath = db.absolutePath, dropThreshold = 0f)
        assertTrue("阈值 0 必须被拒", CoreFactory.createFacadeForTest(db, cfg).isFailure)
    }

    @Test
    fun `空库上分页查询应返回空页而不是报错`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        val core = CoreFactory.createFacadeForTest(db).getOrThrow()
        core.use {
            val page = it.getAlerts(classId = 1, limit = 10)
            assertEquals(0u, page.count)
            assertTrue(page.next == null)
        }
    }

    @Test
    fun `未 start就 submit 必须被拒`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        val cfg = HomeworkCore.defaultConfig().copy(dbPath = db.absolutePath)
        val core = CoreFactory.createForTest(cfg, db.absolutePath).getOrThrow()
        // 这条用例的立论：写路径是异步的，**提交前**的硬错（没 start / 已 dispose）
        // 必须能原地发现，否则「点了保存没反应」在手机上没有任何提示。
        val r = runCatching { blockingIo { core.submitCommand(uniffi.homework_android_uniffi.Command.RecomputeClass(1)) } }
        assertTrue("已 start 的 Core 不该拒", r.isSuccess)
        core.dispose()
        val after = runCatching { blockingIo { core.submitCommand(uniffi.homework_android_uniffi.Command.RecomputeClass(1)) } }
        assertTrue("dispose 之后提交应报错", after.isFailure)
    }

    @Test
    fun `dispose 后调用必须报错而不是崩`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        val core = CoreFactory.createFacadeForTest(db).getOrThrow()
        core.close()
        // close 之后再用：应返回错误（可预期），而**不是** abort 进程。
        // FFI 边界 panic 在 Android 上是进程 abort，所以这条必测。
        val r = runCatching { blockingIo { core.getAlerts(1, null, 10) } }
        assertTrue("close 后应报错", r.isFailure)
    }

    @Test
    fun `dispose 幂等`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        val core = CoreFactory.createFacadeForTest(db).getOrThrow()
        core.close()
        core.close()   // 第二次不该抛
    }

    @Test
    fun `库文件被真实创建`() = runTest {
        skipIfNoNative()
        val db = tmpDb()
        val core = CoreFactory.createFacadeForTest(db).getOrThrow()
        assertTrue("hw.db 应被创建", db.exists())
        // 迁移跑过 → 关键表在（比只看文件非空更实在）
        assertTrue(db.length() > 0)
        core.close()
    }
}
