package com.drafftink.homework

import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.AssumptionViolatedException
import org.junit.Test
import uniffi.homework_android_uniffi.SubmissionDelta
import uniffi.homework_android_uniffi.WorkType
import java.io.File
import java.nio.file.Files
import java.sql.DriverManager
import java.time.LocalDate
import java.time.ZoneOffset

/**
 * 三条写命令的端到端测试（Kotlin 门面 → uniffi → rusqlite → hw.db → 读回）。
 *
 * ## 为什么还多一层 Kotlin 测试（Rust 侧 `write_path.rs` 已经测过同样的命令）
 *
 * 两处测的东西不一样：
 *
 * | 层 | 抓的是什么 |
 * |---|---|
 * | `bindings/android-uniffi/tests/write_path.rs` | FFI 契约：uniffi 编解码、错误码往返、JobId |
 * | 本文件 | **Kotlin 侧自己的胶水**：事件关联（CommandFailed → [JobOutcome]）、
 *   命令构造（枚举/字段名写错在编译期也能抓）、超时语义、close 时在途作业的处理 |
 *
 * 换言之：Rust 测试证明「内核写对了」，本文件证明「这层 Kotlin 接线没接错」。
 *
 * ## 为什么先 [boot] 再播种
 *
 * 顺序反了会报 `no such table: users`：迁移是**建 Core 时**跑的，
 * 而播种得在表都建好之后插行。
 *
 * ## 播种为什么用 JDBC
 *
 * JVM 单测里没有别的办法往 `hw.db` 里插 `users` / `classes` / `students` 行——
 * 内核侧没有「建班」命令（那是 S4 的活），而 sqlite-jdbc 只挂在
 * `testImplementation` 上，不会进 APK。
 *
 * ⚠️ 断言读库也走 JDBC：用 `getAlerts` 之类的读接口回读**证明不了**数据落对了
 * （预警是「算出来的」，不是原始行）。这里要验的是原始行。
 */
class WritePathTest {

    private fun freshDb(): File = Files.createTempDirectory("hwwrite").resolve("hw.db").toFile()

    /** 今天（业务时区东八区，不是设备时区）。 */
    private fun today(): String = LocalDate.now(ZoneOffset.ofHours(8)).toString()

    private fun skipIfNoNative() {
        if (CoreFactory.shouldSkip()) {
            throw AssumptionViolatedException(CoreFactory.skipReason())
        }
    }

    /** 建库 + 跑迁移（顺序要在 [seed] 之前）。 */
    private suspend fun boot(db: File): HomeworkCore = HomeworkCore.createForDb(db).getOrThrow()

    /** 开一个 JDBC 连接（负责注册驱动）。 */
    private fun connect(db: File): java.sql.Connection {
        Class.forName("org.sqlite.JDBC")
        return DriverManager.getConnection("jdbc:sqlite:${db.absolutePath}")
    }

    /** 播种：一位老师、一个班、一个学生（张三 / 学号 0001）。 */
    private fun seed(db: File) {
        connect(db).use { conn ->
            conn.createStatement().use { st ->
                // 显式开外键：不加这条，插入顺序错了也不会有人提醒，
                // 而生产库上 migrate() 之后外键是开着的——测试就该按生产约束跑。
                st.executeUpdate("PRAGMA foreign_keys = ON")
                st.executeUpdate(
                    "INSERT INTO users (id, username, password_hash, display_name, created_at) " +
                        "VALUES (1, 't', 'h', '老师', '" + today() + "')"
                )
                st.executeUpdate(
                    "INSERT INTO classes (id, teacher_id, name, semester, created_at) " +
                        "VALUES (1, 1, '五(1)', '2026 秋', '" + today() + "')"
                )
                st.executeUpdate(
                    "INSERT INTO students (id, class_id, name, student_number) " +
                        "VALUES (1, 1, '张三', '0001')"
                )
            }
        }
    }

    /** 执行一条查询，把结果拉成字符串列表（顺序稳定）。 */
    private fun query(db: File, sql: String): List<String> {
        connect(db).use { conn ->
            conn.prepareStatement(sql).use { ps ->
                ps.executeQuery().use { rs ->
                    val out = mutableListOf<String>()
                    val cols = rs.metaData.columnCount
                    while (rs.next()) {
                        out.add((1..cols).joinToString("|") { i -> rs.getString(i) ?: "NULL" })
                    }
                    return out
                }
            }
        }
    }

    private fun scalar(db: File, sql: String): String? =
        query(db, sql).firstOrNull()?.split("|")?.getOrNull(0)

    @Test
    fun `addAssignment 落库并把 exam_type 一起写对`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            assertEquals(
                JobOutcome.Success,
                core.addAssignment(1, today(), "语文", "语文一", WorkType.REGULAR),
            )
        }
        assertEquals(
            listOf("语文一|regular|1"),
            query(db, "SELECT title, exam_type, class_id FROM assignments ORDER BY id"),
        )
    }

    @Test
    fun `同一次提交里 status 和 score 两格都要落`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            core.addAssignment(1, today(), "语文", "语文一", WorkType.REGULAR)
            val aid = scalar(db, "SELECT id FROM assignments ORDER BY id DESC LIMIT 1")!!.toInt()

            // 关键用例：同一格（张三 × 语文一）一次提交里同时给 status 和 score。
            // 拆成两次单格提交就是两次「读旧值—写整行」，后发的一发会盖掉先发的，
            // 症状是「偶尔丢一个字段」——所以这里必须两个字段都对。
            assertEquals(
                JobOutcome.Success,
                core.saveSubmissions(
                    classId = 1,
                    deltas = listOf(
                        SubmissionDelta("0001", aid, "status", "已交"),
                        SubmissionDelta("0001", aid, "score", "95"),
                    ),
                ),
            )
            // 比对整行而不是取第一列：失败时消息里要能看见「哪一格没落」，
            // 只报一个标量会让人以为是断言写错、而不是数据写错。
            assertEquals(
                listOf("已交|95"),
                query(db, "SELECT status, score FROM submissions WHERE student_id = 1"),
            )
        }
    }

    @Test
    fun `setTeacherComment 写入读回再用空串清空`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            val r1 = core.setTeacherComment("0001", "2026 秋", "进步很大，继续保持。")
            assertEquals(JobOutcome.Success, r1)
            assertEquals(
                "进步很大，继续保持。",
                scalar(db, "SELECT text FROM teacher_comments WHERE student_id = 1 AND semester = '2026 秋'"),
            )

            // 空串 = 清空（不是报错、也不是留旧值）
            val r2 = core.setTeacherComment("0001", "2026 秋", "")
            assertEquals(JobOutcome.Success, r2)
            val after = scalar(db, "SELECT text FROM teacher_comments WHERE student_id = 1 AND semester = '2026 秋'")
            // ⚠️ 用 assertEquals 而不是 assertNull：JUnit 同时有
            // `assertNull(Object)` / `assertNull(Object, String)` / `assertNull(String, Object)`
            // 三种重载，`(String?, String)` 在这上面的解析会掉到「message 在前」那条，
            // 把要断言的值当成断言消息报出来 —— 消息长得像断言失败，其实格式是错的。
            assertEquals("空串必须真的删行", null, after)
        }
    }

    @Test
    fun `未知学号必须返回 NOT_FOUND而不是静默成功`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            val r = core.setTeacherComment("9999", "2026 秋", "写给不存在的人")
            assertTrue("未知学号必须失败：$r", r is JobOutcome.Failed)
            assertEquals("NOT_FOUND", (r as JobOutcome.Failed).code)
        }
    }

    @Test
    fun `超长评语被拒`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            val r = core.setTeacherComment("0001", "2026 秋", "字".repeat(301))
            assertTrue("超长评语必须被拒：$r", r is JobOutcome.Failed)
            assertEquals("INVALID_INPUT", (r as JobOutcome.Failed).code)
        }
    }

    @Test
    fun `改成绩后预警能读到（写→重算→判定 一整条链）`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            val now = today()
            val yesterday = LocalDate.now(ZoneOffset.ofHours(8)).minusDays(1).toString()

            core.addAssignment(1, now, "语文", "语文一", WorkType.REGULAR)
            core.addAssignment(1, yesterday, "语文", "语文二", WorkType.REGULAR)
            val a1 = scalar(db, "SELECT id FROM assignments WHERE title = '语文一'")!!.toInt()
            val a2 = scalar(db, "SELECT id FROM assignments WHERE title = '语文二'")!!.toInt()

            // 下滑 35 分 > 阈值 10：整班重算由 saveSubmissions 顺带触发
            assertEquals(
                JobOutcome.Success,
                core.saveSubmissions(
                    classId = 1,
                    deltas = listOf(
                        SubmissionDelta("0001", a1, "score", "95"),
                        SubmissionDelta("0001", a2, "score", "60"),
                    ),
                ),
            )

            val page = core.getAlerts(classId = 1, limit = 50)
            assertTrue("95→60 应触发下滑预警，实际条数 ${page.count}", page.count > 0u)

            // ⚠️ 别在预警条目上断言学科：本地 `local_warnings` 表没有学科列，
            // driver 刻意返回空串（crates/homework-storage-sqlite/src/lib.rs 的
            // query_warning_page），上层按空串显示「—」。学科的正确落点是
            // assignments 原始行，下面那条断言才验得准。
            assertTrue(
                "预警条目应带 warning_id，实际：${page.items.map { it.warningId }}",
                page.items.any { it.warningId.isNotEmpty() },
            )
            assertEquals(
                listOf("语文|语文一|regular", "语文|语文二|regular"),
                query(db, "SELECT subject, title, exam_type FROM assignments ORDER BY id"),
            )
        }
    }

    @Test
    fun `close 之后再等旧作业仍拿同一个结果`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        val core = boot(db)
        seed(db)
        val job = core.submit(uniffi.homework_android_uniffi.Command.RecomputeClass(1))
        val first = core.awaitOutcome(job, 5_000L)
        assertTrue("重算类命令应在 5 秒内出结果，实际 $first", first !is JobOutcome.Timeout)

        core.close()

        // 关完之后再等（页面重建后「重试」的典型路径）：必须**立刻**回放，
        // 不能干等满 1 秒才超时 —— 数据多半已经落库，只是没人通知它。
        assertEquals(first, core.awaitOutcome(job, 1_000L))
    }

    @Test
    fun `close 时还在等的人会被叫醒而不是干等`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            val job = core.submit(uniffi.homework_android_uniffi.Command.RecomputeClass(1))
            // 提交后立刻切页面就是这个样子：人还挂着等，Core 已经关了。
            val waiter = coroutineScope { async { core.awaitOutcome(job, 8_000L) } }
            core.close()
            val r = waiter.await()
            // 拿到 Success（命令抢在 close 前跑完）或 CANCELLED（被兜底）都算对，
            // 唯独不该让人一路等到超时 —— 那时界面早没了。
            assertTrue("close 必须让等待者立刻有结果，实际 $r", r !is JobOutcome.Timeout)
        }
    }

    @Test
    fun `出过结果的作业再等一次仍然拿真结果`() = blockingIo {
        skipIfNoNative()
        val db = freshDb()
        boot(db).use { core ->
            seed(db)
            val job = core.submit(uniffi.homework_android_uniffi.Command.RecomputeClass(1))
            assertEquals(JobOutcome.Success, core.awaitOutcome(job, 5_000L))
            // 同一条再等一次：结果表还留着终态，应立刻回同一个结果，
            // 而不是抛 CONFLICT（页面重建后点「重试」很容易踩到这条路径）。
            assertEquals(JobOutcome.Success, core.awaitOutcome(job, 5_000L))
        }
    }
}
