package com.drafftink.homework

import android.content.Context
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.homework_android_uniffi.AlertCursor
import uniffi.homework_android_uniffi.AlertPage
import uniffi.homework_android_uniffi.AssignmentInput
import uniffi.homework_android_uniffi.Command
import uniffi.homework_android_uniffi.Core
import uniffi.homework_android_uniffi.createCore
import uniffi.homework_android_uniffi.CoreConfig
import uniffi.homework_android_uniffi.CoreEvent
import uniffi.homework_android_uniffi.CoreEventCallback
import uniffi.homework_android_uniffi.CoreException
import uniffi.homework_android_uniffi.EventKind
import uniffi.homework_android_uniffi.JobId
import uniffi.homework_android_uniffi.AssignmentCursor
import uniffi.homework_android_uniffi.AssignmentPage
import uniffi.homework_android_uniffi.ClassOverview
import uniffi.homework_android_uniffi.SubmissionDelta
import uniffi.homework_android_uniffi.SubmissionDetail
import uniffi.homework_android_uniffi.StudentHistory
import uniffi.homework_android_uniffi.SubscriptionId
import uniffi.homework_android_uniffi.WorkType
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/**
 * 预警内核的 Kotlin 门面。
 *
 * ## 为什么需要这一层（而不是让 Activity 直接调生成的绑定）
 *
 * 生成的 `Core` 有三个「必须」在 Kotlin 侧正确处理、否则会出生产事故的性质：
 *
 * 1. 「`getAlerts` / `submitCommand` 是阻塞的」。它们跨 FFI 进 Rust 后
 *    要跑 SQLite IO。放主线程 = 界面卡死、ANR。所以每个调用都包
 *    `withContext(Dispatchers.IO)`。
 *
 * 2. 「取消不自动传播」。Kotlin 协程被取消时，Rust 侧的作业「收不到通知」
 *    （提示词 §4 明确要求显式 `cancel`）。所以 [submitCancellable] 用
 *    `invokeOnCompletion { core.cancel(id) }` 兜住——不这么做，
 *    页面退出后后台作业还在跑，任务与事务都不释放。
 *
 * 3. 「`Core` 是 `Arc`，不靠 GC 释放」。回调注册表被 Core 持有，
 *    形成 GC 收不掉的环。所以必须 [close] 显式 `unsubscribe` + `dispose`。
 */
    class HomeworkCore private constructor(
        private val core: Core,
        private val scope: CoroutineScope,
    ) : AutoCloseable {

        private val subscriptions = mutableListOf<SubscriptionId>()

    /**
     * 自身先订阅：[awaitOutcome] 靠这条链收到终态事件。
     *
     * ⚠️ **必须放在所有属性声明之后**（类体末尾）。
     * Kotlin 按「声明顺序」跑属性初始化与 `init` 块，而这里插在
     * [eventSink] 之前时编译照样过，运行期才炸：
     *     NullPointerException: ... Core.subscribe, parameter cb is null
     * ——`eventSink` 还没初始化，`core.subscribe(null)` 直接被 FFI 拒。
     * 这个错看着像 uniffi 的锅，其实是 Kotlin 的「前向引用」是**编译期允许**的。
     */
    private fun startInternalSubscription() {
        synchronized(subscriptions) {
            subscriptions.add(core.subscribe(eventSink))
        }
    }

    /**
     * 在途作业的等待者：`jobId` → 等它结果的那个人。
     *
     * [submitCommand] 是**异步**的（提交即返回），成败只通过事件回来。
     * 上层（ViewModel / 保存按钮）要的是「这一笔到底成了没有」，
     * 所以这里做一张 jobId → CompletableDeferred 的小表，
     * 让三条写命令能返回 [JobOutcome] 而不是让调用方去翻事件流。
     *
     * ⚠️ 用 jobId 而不是「下一个事件」匹配：`job-1` 之后的第一个
     * COMMAND_FINISHED 未必属于 `job-1`（`addAssignment` 内部还会重算整班，
     * 那是同一个 job，但 `AlertChanged` 是另一个 job）。按 jobId 才不会对串。
     */
    private val pending = ConcurrentHashMap<String, CompletableDeferred<JobOutcome>>()

    /**
     * 终态结果表：`jobId` → 那条作业**最后**的结果。
     *
     * 没有这张表 [awaitOutcome] 就只能等「未来才会来的事件」：
     * 第一次 await 之后事件已经飞过去了，第二次 await 会新建一个等待者
     * 干等满超时才返回 —— 而页面最常见的操作恰恰是「提交完没反应，回来再点一次」。
     * 所以终态事件一到就记账，谁先谁后都能重放同一个结果。
     *
     * ⚠️ 只记**终态**（Success / Failed），不记中间进度：
     * 中间态要推给 UI 看进度，那是 `events` 的活，混进来会让结果表变成「最后赢家」，
     * 而重放时拿到的可能是被覆盖的中间态。
     */
    private val results = ConcurrentHashMap<String, JobOutcome>()

    /**
     * 内建事件出口。
     *
     * 在构造时就订阅（见私有构造函数），因为 [awaitOutcome] **依赖**这条
     * 订阅才能收到终态事件——如果等结果的人另建订阅，而那个订阅建立时
     * 命令已经跑完，就会等一个永远不会来的事件，最后超时。
     *
     * 顺序：先答 [pending]（等结果的人），再推 `SharedFlow`（UI 消费）。
     * 反过来的话，等结果的人会在 UI 还没收到事件时就被叫醒，
     * 界面上出现「数据还没刷新但按钮已经变绿」。
     */
    private val eventSink = object : CoreEventCallback {
        override fun onEvent(event: CoreEvent) {
            dispatchPending(event)
            _events.tryEmit(event)
        }

        override fun onError(error: CoreException) {
            lastError = error
        }
    }

    /** 把终态事件交给已在等待的人。非终态直接忽略。 */
    private fun dispatchPending(event: CoreEvent) {
        val outcome = when (event.kind) {
            EventKind.COMMAND_FINISHED -> JobOutcome.Success
            EventKind.COMMAND_FAILED -> JobOutcome.Failed(
                code = event.errorCode.orEmpty(),
                // 原因在 fields 里（Rust 侧刻意不把长文本塞进 error_code：
                // 那个字段要给上层 switch，长度和字符集都得可预期）。
                message = event.fields.firstOrNull { it.key == "message" }?.value.orEmpty(),
            )
            // COMMAND_ACCEPTED / ALERT_CHANGED / CORE_* 对「等结果」无意义
            else -> return
        }
        val jobId = event.jobId?.value ?: return
        pending.remove(jobId)?.complete(outcome)
        // 记账：晚到的 awaitOutcome 靠这张表重放，而不是等一个早已飞过的事件。
        results.putIfAbsent(jobId, outcome)
        trimResults()
    }

    /**
     * 结果表留到上限就砍掉最早的（最多砍到上限的一半，避免长会话里无限涨）。
     *
     * 被砍掉的最多是一名「还没人来重放」的作业，代价是那一次 await 会超时——
     * 而上一次超时只会表现为「再点一次」，不会写坏数据（写路径幂等）。
     */
    private fun trimResults() {
        if (results.size <= RESULT_CACHE_MAX) return
        synchronized(results) {
            if (results.size <= RESULT_CACHE_MAX) return
            // 砍到上限的一半就停：`keys.first()` 顺手删掉即可，
            // 反复调用后自然收敛。用 first() 而不用迭代器，是因为
            // android.jar 的 stub 下 `entries.iterator()` 的类型推不出来。
            while (results.size > RESULT_CACHE_MAX / 2) {
                val victim = results.keys.firstOrNull() ?: return@synchronized
                results.remove(victim)
            }
        }
    }

    // 事件流：用 SharedFlow 而非直接回调，理由见 onEvent 的注释
    private val _events = MutableSharedFlow<CoreEvent>(
        replay = 0,
        extraBufferCapacity = 64,
        // 提示词 §4：回调批聚合 16~64 条。UI 慢时「丢弃中间进度」、只保终态
        // ——所以选 DROP_OLDEST（丢最旧的中间态）而不是 SUSPEND
        // （回压会顶住 Rust 的派发线程，导致事件堆积、内存涨）。
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val events: SharedFlow<CoreEvent> = _events

    /** Rust 侧错误（已脱敏，可安全打日志/上报）。 */
    @Volatile
    var lastError: CoreException? = null
        private set

    companion object {
        /** `hw.db` 的文件名（应用私有目录下）。 */
        private const val DEFAULT_DB_NAME = "hw.db"

        /**
         * 结果表 [results] 的上限（条）。
         *
         * 终态条目会被留下来（见 [awaitOutcome]：晚到的等待者仍应拿到真结果，
         * 而不是干等超时），长会话里会攒，所以要有个上限。
         */
        private const val RESULT_CACHE_MAX = 128

        /**
         * 命令的最长等待（毫秒）。
         *
         * 10 秒是在真机上估的：一次写 = SQLite 事务 + 整班重算（造快照→判定→写回）。
         * 40 人的班在千元机上实测亚秒级，10 秒留足余量又不会让「界面卡住」变成常态。
         */
        private const val DEFAULT_TIMEOUT_MS = 10_000L

        /**
         * 等结果时的复查间隔（毫秒）。
         *
         * 见 [awaitOutcomeInline]：终态事件可能抢在等待者登记之前就飞过，
         * 光靠 `CompletableDeferred.await()` 会一路干等到超时。
         * 50ms 足够快（界面上看不出延迟），又不至于把 CPU 打满。
         */
        private const val RESULT_POLL_MS = 50L

        /**
         * 默认配置。
         *
         * ⚠️ uniffi **不给 Record 生成默认值**——Rust 侧的 `impl Default`不跨 FFI
         * （只导出类型结构，不导出行为）。所以生成的 `CoreConfig` 每个字段都是必填，
         * 写`CoreConfig()` 会报一串"No value passed for parameter"。
         *
         * 好处是「默认值只有一处」：这里是 Kotlin 侧的唯一副本，
         * 与 Rust 侧 `CoreConfig::default()` 的一致性由
         * `bindings/android-uniffi/src/types.rs` 里的单测守着
         * （`config_defaults_match_ports_defaults`）。
         */
        fun defaultConfig(): CoreConfig = CoreConfig(
            dbPath = "",                 // 由 create() 填成 dbFile.absolutePath
            businessTz = "UTC+8",        // 固定偏移；不接受 IANA 名
            dropThreshold = 10.0f,
            dropConsecutive = 1u,
            missingCount = 2u,
            windowDays = 14u,
            pageSize = 50u,
        )

        /**
         * 创建并启动。
         *
         * @param dbFile `hw.db`。传应用私有目录（`context.filesDir`）——
         *   「不要」传外部存储：Android 11+ scoped storage 会拒。
         */
        suspend fun create(
            context: Context,
            config: CoreConfig = defaultConfig(),
            dbFile: File = File(context.filesDir, DEFAULT_DB_NAME),
            scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default),
        ): Result<HomeworkCore> = createForDb(dbFile, config, scope)

        /**
         * 不碰 `Context` 的入口。
         *
         * 存在的理由有两个：
         * 1. JVM 单测拿不到 [Context]（那是 `androidTest` 才有的东西，
         *    而写路径的回归测试跑 JVM 就够了——`.dll` 与 `.so` 走的是同一份
         *    uniffi 编解码代码）；
         * 2. 「要 Context 才能建库」是假的：Context 只用来算私有目录路径，
         *    真要换目录时还是得把 dbFile 传进来。
         */
        suspend fun createForDb(
            dbFile: File,
            config: CoreConfig = defaultConfig(),
            scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default),
        ): Result<HomeworkCore> = withContext(Dispatchers.IO) {
            runCatching {
                // dbPath 写进 config，让 Rust 侧与 Kotlin 侧看到同一个值
                // ——写两处迟早不一致，而那种 bug 极难查。
                val cfg = config.copy(dbPath = dbFile.absolutePath)
                val core = createCore(cfg, dbFile.absolutePath)
                core.start()
                HomeworkCore(core, scope)
            }
        }
    }

    /**
     * 订阅事件。
     *
     * ⚠️ 回调发生在 「Rust 的 core 线程」，不是主线程。
     * 这里只做 `tryEmit`（非阻塞），重活交给 [scope]。
     * 在回调里做重活会阻塞 Rust 派发线程，导致所有作业卡住。
     */
    fun subscribeEvents(onError: (CoreException) -> Unit = {}): SubscriptionId {
        val cb = object : CoreEventCallback {
            override fun onEvent(event: CoreEvent) {
                // 缓冲满时 tryEmit 返回 false —— 那就丢弃。
                // 宁可丢中间进度，也不能在这里阻塞。
                _events.tryEmit(event)
            }

            override fun onError(error: CoreException) {
                lastError = error
                onError(error)
            }
        }
        val id = core.`subscribe`(cb)
        synchronized(subscriptions) { subscriptions.add(id) }
        return id
    }

    /** 提交命令，立刻返回 JobId（Rust 侧异步执行）。 */
    suspend fun submit(command: Command): JobId = withContext(Dispatchers.IO) {
        core.submitCommand(command)
    }

    /**
     * 提交命令，并在协程结束（成功/失败/「取消」）时「保证」通知 Rust 取消。
     *
     * 用 [Job.invokeOnCompletion] 而不是 `try/finally`：
     * `invokeOnCompletion` 在协程被「取消」时也会触发，而 `finally` 里的
     * suspend 调用在取消上下文中可能不执行。漏掉这一步的后果是——
     * 页面退出 → 协程取消 → Rust 作业仍在跑 → 事务与statement 都不释放。
     */
    suspend fun submitCancellable(command: Command): Job {
        // 先在 IO 上拿到 JobId（阻塞调用），再挂 invokeOnCompletion。
        // ⚠️ 不能把 submitCommand 放进 async{} 里再取 id：
        // 协程被取消时那个 async 也会被取消，id 永远取不到 → cancel 调不出去。
        val jobId = core.submitCommand(command)
        val handle = CompletableDeferred<Unit>()
        val job = scope.launch(Dispatchers.IO) {
            try {
                handle.await()          // 挂在这里等取消信号
            } finally {
                // 无论怎么结束都显式通知 Rust。
                // 已完成时 Rust 侧幂等（找不到 child token 直接返回 Ok）。
                runCatching { core.cancel(jobId) }
            }
        }
        job.invokeOnCompletion { handle.complete(Unit) }
        return job
    }

    /** 读一页预警（分页）。`limit` 会被 Rust 侧夹到合法区间。 */
    suspend fun getAlerts(
        classId: Int,
        after: AlertCursor? = null,
        limit: Int = 50,
    ): AlertPage = withContext(Dispatchers.IO) {
        core.getAlerts(classId, after, limit.toUInt())
    }

    /** 读首页班级概览（一次性算好的全部计数）。 */
    suspend fun getClassOverview(classId: Int): ClassOverview =
        withContext(Dispatchers.IO) { core.getClassOverview(classId) }

    /** 读一页作业（按 `date DESC, id DESC` 排序，分页）。 */
    suspend fun getAssignments(
        classId: Int,
        after: AssignmentCursor? = null,
        limit: Int = 50,
    ): AssignmentPage = withContext(Dispatchers.IO) {
        core.getAssignments(classId, after, limit.toUInt())
    }

    /** 读单作业的逐生提交快照（作业详情页）。 */
    suspend fun getAssignmentSubmissions(
        classId: Int,
        assignmentId: Int,
    ): List<SubmissionDetail> = withContext(Dispatchers.IO) {
        core.getAssignmentSubmissions(classId, assignmentId)
    }

    /** 读单个学生的作业历史 + 顶部统计（学生详情页）。 */
    suspend fun getStudentHistory(
        classId: Int,
        studentId: Int,
    ): StudentHistory = withContext(Dispatchers.IO) {
        core.getStudentHistory(classId, studentId)
    }

    /** 确认某条预警（圆点变绿但留痕）。 */
    suspend fun acknowledge(warningId: String): JobId = withContext(Dispatchers.IO) {
        core.submitCommand(Command.AcknowledgeAlert(warningId))
    }

    /** 整班重算。 */
    suspend fun recomputeClass(classId: Int): JobId = withContext(Dispatchers.IO) {
        core.submitCommand(Command.RecomputeClass(classId))
    }

    /**
     * 记一次作业（写完之后 Rust 侧自动整班重算）。
     *
     * ⚠️ 四个参数都**必须**由调用方给齐，不替你「猜」：
     * - `classId`：班级归属是安全边界，不能从标题推（两个班都可能有「语文一」）；
     * - `date`：必须按业务时区当天，不能取设备本地时区——同一份数据
     *   在不同时区的手机上会落进不同的 14 天窗口，缺交统计就分叉；
     * - `subject` / `examType`：**作业类型决定难度归一化系数**
     *   （模考 ×0.85、随堂测 ×0.9、竞赛 ×1.2）。前端随手选错一个，
     *   同一条成绩序列算出来的下滑预警就完全不同，而这种错看不出来。
     */
    suspend fun addAssignment(
        classId: Int,
        date: String,
        subject: String,
        title: String,
        examType: WorkType,
        timeoutMs: Long = DEFAULT_TIMEOUT_MS,
    ): JobOutcome = submitAwait(
        Command.AddAssignment(
            AssignmentInput(
                classId = classId,
                date = date,
                subject = subject,
                title = title,
                examType = examType,
            )
        ),
        timeoutMs,
    )

    /**
     * 批量写提交（★ 推荐：一次改 status 和 score 就放这一个调用里）。
     *
     * ## 为什么只收「批量」而不收「单格」
     *
     * 归并口径在 `homework_ports::writes::merge_deltas`，它按
     * `(student, assignment)` 分组后**先读旧值再落整行**。
     * 若前端把「状态改成已交」和「分数改成 88」拆成两次单格提交，
     * 就是两次独立的读—旧值—写：后发的一发会把前一发写进的字段盖回去
     * （丢字段），而这类 bug 的表现是「偶尔丢一次」，极难复现。
     *
     * @param deltas 学号 + 作业 id + 字段名 + 值；`value = null` 表示清空该字段。
     */
    suspend fun saveSubmissions(
        classId: Int,
        deltas: List<SubmissionDelta>,
        timeoutMs: Long = DEFAULT_TIMEOUT_MS,
    ): JobOutcome = submitAwait(
        Command.SaveSubmissions(classId = classId, deltas = deltas),
        timeoutMs,
    )

    /**
     * 写一条教师评语（空串 = 清空）。
     *
     * `semester` 必须与总评/评语的归属口径一致——学期名的唯一来源是
     * Rust 侧的 `facade::resolve_semester`，这里由调用方按同一规则传，
     * 否则「评语写了但总评 PDF 里那一栏是空的」。
     *
     * 超 300 字会被 Rust 侧拒（PDF 只留 4 行预算），返回
     * [JobOutcome.Failed]（code = `INVALID_INPUT`）而不是截断。
     */
    suspend fun setTeacherComment(
        studentNumber: String,
        semester: String,
        text: String,
        timeoutMs: Long = DEFAULT_TIMEOUT_MS,
    ): JobOutcome = submitAwait(
        Command.SetTeacherComment(
            studentNumber = studentNumber,
            semester = semester,
            text = text,
        ),
        timeoutMs,
    )

    /**
     * 提交命令并**等到终态**。
     *
     * 三条写命令走这里：[submit] 只负责把活丢进 Rust 的队列，
     * 真正的成败从事件里回来（[JobOutcome]）。
     */
    private suspend fun submitAwait(command: Command, timeoutMs: Long): JobOutcome =
        try {
            // ⚠️ 「提交」与「登记等结果的人」必须在**同一个 withContext 块**里。
            // 拆成 `submit()` + `awaitOutcome()` 两次 `withContext(Dispatchers.IO)`
            // 会留下一道窗口：Rust 的命令可能就在这几微秒里跑完并 emit 终态，
            // 而此刻 Kotlin 侧还没人登记 —— `dispatchPending` 找不到等待者，
            // 事件被静默丢掉，之后这次作业再也不会发第二个终态，只能干等超时。
            //
            // 症状很有迷惑性：`addAssignment` 这种「快命令」偶发转圈到超时，
            // 而 `setTeacherComment`（要点名，慢）反而每次都成功——
            // 慢命令总是晚于登记，快命令抢在登记前面跑完了。
            withContext(Dispatchers.IO) {
                awaitOutcomeInline(core.submitCommand(command), timeoutMs)
            }
        } catch (e: CoreException) {
            // 提交前的硬错（未 start、已 dispose）：它发生在事件之前，
            // 没有 jobId 可等，所以只能就地转成同一个结果类型，
            // 让调用方只处理一种失败形状。
            JobOutcome.Failed(code = e.stableCode(), message = e.stableDetail())
        }

    /**
     * 等一个作业跑完。超时返回 [JobOutcome.Timeout]（≠ 失败）。
     *
     * ⚠️ 超时与失败要分开：手机上「慢」是常态（IO 争用、GC 抖动），
     * 把它报成失败会让老师以为没写进去而重复点保存——
     * 而写路径是幂等的，重发安全，所以宁可让它超时也别谎报失败。
     */
    suspend fun awaitOutcome(
        jobId: JobId,
        timeoutMs: Long = DEFAULT_TIMEOUT_MS,
    ): JobOutcome = withContext(Dispatchers.IO) {
        awaitOutcomeInline(jobId, timeoutMs)
    }

    /**
     * [awaitOutcome] 的**不加调度**版本。
     *
     * 单独存在是为了让 [submitAwait] 能把「提交 + 首次登记」压进一个
     * `withContext(Dispatchers.IO)`（见那里的注释）。
     *
     * ⚠️ 它是 `suspend` 但**内部不再 `withContext`**：在 `withContext` 块里
     * 直接调用它不会切换线程（没有新的调度边界），这正是我们要的——
     * 「提交」和「登记」之间不允许插入任何线程切换。
     */
    private suspend fun awaitOutcomeInline(
        jobId: JobId,
        timeoutMs: Long,
    ): JobOutcome {
        // 先回放：这条已经有终态了（命令早跑完，或 [close] 兜的 CANCELLED）。
        // 直接返回，不去等一个早已飞过的事件 —— 等下去只会超时。
        results[jobId.value]?.let { return it }

        val waiter = CompletableDeferred<JobOutcome>()
        val existing = pending.putIfAbsent(jobId.value, waiter)
        if (existing != null) {
            if (existing.isCompleted) {
                // 这一条已经出结果了（多半是 [close] 以 CANCELLED 兜的，
                // 也可能是提交后等了很久才回来）。把真结果还给等待者，
                // 而不是让他再干等一个超时——页面重建时点「重试」很容易踩到。
                pending.remove(jobId.value)
                existing.await()
            } else {
                // 同一条作业被两个调用方同时等 = 上层 bug。给 code 让他查。
                return JobOutcome.Failed(code = "CONFLICT", message = "作业已在被等：$jobId")
            }
        }
        return try {
            // ⚠️ 不能 `waiter.await()` 一路干等：快命令会**抢在登记之前**跑完
            // （点名要遍历 64 个班、JVM 上每次查询都有 JNA 开销，Rust 侧 1ms 就能跑完，
            // 而「登记等待者」要跨线程调度，可能比它慢）。那种情况下 waiter 永远不会
            // complete，但 `dispatchPending` 已经把终态记进了 [results]。
            //
            // 所以每 50ms 复查一次 results：既不用死等事件，也不会把已经落地的
            // 结果拖到超时才返回（症状是「明明写进去了，按钮却转圈 10 秒才变绿」）。
            withTimeout(timeoutMs) {
                while (results[jobId.value] == null && !waiter.isCompleted) {
                    withTimeoutOrNull(RESULT_POLL_MS) { waiter.await() }
                }
            }
            results[jobId.value] ?: JobOutcome.Timeout
        } catch (e: TimeoutCancellationException) {
            results[jobId.value] ?: JobOutcome.Timeout
        } finally {
            // 无论超时还是成功都摘掉，否则表随作业数增长
            pending.remove(jobId.value)
        }
    }


    init {
        // 见 startInternalSubscription 的注释：这里必须在属性都就绪之后跑。
        startInternalSubscription()
    }

    /** 显式取消。Kotlin 协程取消时「不会」自动传播，必须走这里。 */
    suspend fun cancel(jobId: JobId) = withContext(Dispatchers.IO) {
        core.cancel(jobId)
    }

    /**
     * 释放：先解绑所有订阅，再 dispose Core。
     *
     * 顺序有意义：先 `unsubscribe` 让回调对象不再被 Core 持有；
     * 直接 `dispose`（内部会 clear 注册表）也行，但显式解绑能让
     * 「谁还持有回调」在日志里更清楚。
     */
    override fun close() {
        synchronized(subscriptions) {
            subscriptions.forEach { runCatching { core.unsubscribe(it) } }
            subscriptions.clear()
        }
        // 还挂着的人（例如页面退出时恰好在等写结果）直接叫醒，
        // 否则他们会一路等到超时才看到结果，而那时界面早没了。
        //
        // ⚠️ 只 complete + 记账、**不清表**：留着终态，之后晚到的 [awaitOutcome]
        // 才拿得到「CANCELLED」而不是干等超时。条目由 trimResults 兜底。
        val cancelled = JobOutcome.Failed(code = "CANCELLED", message = "内核已释放")
        pending.keys.forEach { results.putIfAbsent(it, cancelled) }
        pending.values.forEach { it.complete(cancelled) }
        runCatching { core.dispose() }
        scope.cancel()
    }
}

/**
 * 一条命令的执行结果。
 *
 * 之所以不用异常的「成功/失败」二分：[submitCommand] 是异步的，
 * 成败从事件回来，而**超时**既不是成功也不是失败——手机端 IO 抖动很常见，
 * 把它归类成失败会诱导老师重复点保存（虽然写路径幂等，但那是后话）。
 * 让调用方显式写三个分支，比替他猜更稳妥。
 */
sealed class JobOutcome {
    /** 命令跑完且无错。 */
    object Success : JobOutcome()

    /** 命令失败。`code` 是稳定机器码（与 Rust 侧一致），可用来分流重试。 */
    data class Failed(val code: String, val message: String) : JobOutcome()

    /** 超过默认等待（10 秒）仍未出结果；数据可能已落库。 */
    object Timeout : JobOutcome()

    /** 兜底展示。 */
    override fun toString(): String = when (this) {
        Success -> "成功"
        is Failed -> "$code: $message"
        Timeout -> "超时"
    }
}

/**
 * uniffi 异常的**稳定码**。
 *
 * `code` / `detail` 是声明在**各子类**上的，静态类型是基类时取不到
 * （`receiver type mismatch`），所以必须 `when` 收窄。
 * 这里做成扩展函数，避免每个调用点重复写一串 `is`。
 */
fun uniffi.homework_android_uniffi.CoreException.stableCode(): String = when (this) {
    is uniffi.homework_android_uniffi.CoreException.Storage -> code
    is uniffi.homework_android_uniffi.CoreException.Transport -> code
    is uniffi.homework_android_uniffi.CoreException.NotFound -> code
    is uniffi.homework_android_uniffi.CoreException.Forbidden -> code
    is uniffi.homework_android_uniffi.CoreException.InvalidInput -> code
    is uniffi.homework_android_uniffi.CoreException.Conflict -> code
    is uniffi.homework_android_uniffi.CoreException.Cancelled -> code
    is uniffi.homework_android_uniffi.CoreException.Unavailable -> code
    is uniffi.homework_android_uniffi.CoreException.Internal -> code
}

/**
 * uniffi 异常的**脱敏详情**（不带类型前缀）。
 *
 * ⚠️ 不要用基类上的 `message`：那由 uniffi 拼成 `"code=…, detail=…"`，
 * 取不出裸码，也容易把内部类名泄出去。
 */
fun uniffi.homework_android_uniffi.CoreException.stableDetail(): String = when (this) {
    is uniffi.homework_android_uniffi.CoreException.Storage -> detail
    is uniffi.homework_android_uniffi.CoreException.Transport -> detail
    is uniffi.homework_android_uniffi.CoreException.NotFound -> detail
    is uniffi.homework_android_uniffi.CoreException.Forbidden -> detail
    is uniffi.homework_android_uniffi.CoreException.InvalidInput -> detail
    is uniffi.homework_android_uniffi.CoreException.Conflict -> detail
    is uniffi.homework_android_uniffi.CoreException.Cancelled -> detail
    is uniffi.homework_android_uniffi.CoreException.Unavailable -> detail
    is uniffi.homework_android_uniffi.CoreException.Internal -> detail
}

/**
 * 便捷入口：`use {}` 保证 [HomeworkCore.close] 被调用。
 *
 * ```kotlin
 * HomeworkCore.create(ctx).getOrNull()?.use { core ->
 *     val page = core.getAlerts(classId = 1)
 * }
 * ```
 */
inline fun <R> HomeworkCore.use(block: (HomeworkCore) -> R): R = try {
    block(this)
} finally {
    close()
}
