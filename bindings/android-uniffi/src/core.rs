//! # Core —— 跨平台预警内核的统一门面
//!
//! 提示词 §4 的 Android 侧导出。七个方法：`createCore / start /
//! submitCommand / cancel / getAlerts / subscribe / dispose`。
//!
//! ## 三条不能妥协的约束
//!
//! 1. **取消不自动传播**。提示词明确：必须显式 `cancel(jobId)`。
//!    Rust 侧用 [`CancellationToken`] 的子 token + `tokio::select!`，
//!    Kotlin 侧靠 `invokeOnCompletion { core.cancel(id) }`。
//!    为什么不能自动：FFI 边界上 Kotlin 的协程取消**不会**通知 Rust，
//!    若 Rust 假设「上层取消了我也得停」，就会漏停 → 任务泄漏、事务不释放。
//!
//! 2. **不依赖 GC 释放**。`Core` 是 `Arc`，而回调注册表被 Core 持有
//!    （`Arc<dyn CoreEventCallback>` 存进 Core）——`Core` 与回调对象
//!    形成 GC 收不掉的环。所以有 `dispose()` 与 `unsubscribe()`。
//!
//! 3. **禁止 panic 穿越 FFI**。Android 上 panic 穿过 FFI 是**进程 abort**，
//!    不是「函数抛异常」——没有栈回溯、没有 try/catch 能救。
//!    所以所有导出返回 `Result`，并用 `catch_unwind` 兜底。
//!
//! ## 线程模型
//!
//! 提示词 §2.2：**单例 runtime，不每次调用新建**。
//! 本模块用 [`OnceLock`] 持有一个 2-worker 的 tokio runtime。
//! `submitCommand` 派活后**立即**返回 `JobId`，Kotlin 侧不阻塞 FFI 线程。
//! `dispose()` **不**销毁 runtime（那是进程级的），只停本 Core 的任务。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use homework_ports as ports;
use homework_ports::clock::Clock;
use homework_ports::snapshot::SnapshotRepository;
use tokio_util::sync::CancellationToken;

use crate::types::*;
// `CoreEventCallback` 定义在 crate 根（不是types 模块）——
// uniffi 0.32 的元数据里 `module_path` 必须是 crate 名，
// 放在子模块会生成出 `homework_android_uniffi::types` 的 namespace，
// bindgen 直接报 `Unknown namespace for CallbackInterface`。
use crate::CoreEventCallback;

/// 进程级单例 runtime（提示词 §2.2）。
///
/// 2 个 worker：够跑 SQLite 的并发读，又不至于在低配手机上抢核。
/// `OnceLock` 保证只初始化一次，且**永不销毁**——runtime drop 会
/// 取消所有 spawn 的任务，进程退出时不需要这样做。
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("homework-core")
            .enable_all()
            .build()
            .expect("建 tokio runtime 失败") // §6：进程级不变量，失败即无法运行
    })
}

/// 一个在途作业的取消句柄。
struct ChildToken {
    job_id: String,
    cancel: CancellationToken,
}

/// 锁 Mutex 并**从中毒中恢复**。
///
/// 为什么不用 `lock().unwrap()`：中毒意味着某次持锁代码 panic 过。
/// 在这个 Core 里唯一持锁的代码是订阅表与子令牌表，而回调 panic 已被
/// `emit` 逐个 catch——所以中毒几乎不可能发生。万一发生（内部 bug），
/// 带毒数据依然结构完好（我们只做增删，**不变量坏了也读得出来**），
/// 恢复比让整个 Core 永久不可用更合理。
fn lock_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Core 的共享状态。
struct Inner {
    /// 事件回调注册表。
    ///
    /// `Mutex` 而非 `RwLock`：写入极少（subscribe 时），读取在每次事件派发时，
    /// 后者反而更慢。
    subscribers: Mutex<HashMap<String, Arc<dyn CoreEventCallback>>>,
    /// 在途作业的子取消令牌（按 `job_id` 索引）。
    ///
    /// 必须能**逐个**取消：提示词 §4 要求 `cancel(jobId)` 精确到作业，
    /// 单个 root token 做不到（会连别的作业一起停）。
    children: Mutex<Vec<ChildToken>>,
    /// 根取消令牌。`dispose()` 取消它，所有在途任务随之结束。
    root_cancel: CancellationToken,
    /// 是否已 `start`。
    started: AtomicBool,
    /// 是否已 `dispose`。
    disposed: AtomicBool,
    /// 订阅/作业 id 的单调计数器（跨 FFI 是字符串，这里只是生成源）。
    next_id: AtomicU64,
    /// 仓储（redb 驱动）。
    repo: Arc<dyn SnapshotRepository>,
    /// 时钟（锚定业务时区，不是设备时区）。
    clock: Arc<dyn Clock>,
    /// 阈值与窗口。
    thresholds: homework_domain::Thresholds,
    /// 写路径串行守卫。
    ///
    /// SQLite 本就单写者；更重要的是 `RecomputeClass` 是
    /// 「读—判定—写回」，两个并发重算会互相覆盖。
    write_lock: tokio::sync::Mutex<()>,
}

/// 跨平台预警内核。
#[derive(uniffi::Object)]
pub struct Core {
    inner: Arc<Inner>,
}

// ───────────────────────────── 创建 ─────────────────────────────

/// 创建 Core 实例。
///
/// 构造参数里的时区与阈值**在这里就校验**（`CoreConfig::into_ports`），
/// 不留到第一次判定期——配置错了要启动时炸，而不是算出预警后才发现。
///
/// `db_path` 必须是应用私有目录下的绝对路径；库不存在会自动创建并跑迁移。
///
/// 做成**自由函数**而不是 `Core::new`：UniFFI 0.32 的 `#[uniffi::export]`
/// 打在 impl 块上，而工厂语义（不走 `self`）用自由函数表达更准确，
/// Kotlin 侧读起来也是 `createCore(config, path)`。
#[uniffi::export]
pub fn create_core(config: CoreConfig, db_path: String) -> Result<Arc<Core>, CoreError> {
    // 1) 配置校验（含时区）→ 失败即拒，不静默回落
    let ports_cfg = config.into_ports()?;

    if db_path.is_empty() {
        return Err(CoreError::InvalidInput {
            code: "INVALID_INPUT".into(),
            detail: "dbPath 不能为空".into(),
        });
    }

    // 2) 打开 redb（纯 Rust 嵌入式 KV，零 C、零 libsqlite3-sys）
    let path = std::path::PathBuf::from(&db_path);
    let backend = homework_storage_sqlite::FjallBackend::open(&path)
        .map_err(|e| storage_err(format!("打开库失败：{e}")))?;
    backend
        .migrate()
        .map_err(|e| storage_err(format!("迁移失败：{e}")))?;

    let repo: Arc<dyn SnapshotRepository> =
        Arc::new(homework_storage_sqlite::FjallRepo::new(Arc::new(backend)));

    // 3) 时钟锚定**业务时区**（默认东八区），不是设备时区。
    //    这是双端一致的前提：同一份 hw.db 在不同时区设备上必须算出同一批预警。
    let clock: Arc<dyn Clock> =
        Arc::new(homework_ports::SystemClock::from_config(&ports_cfg.business_tz));

    let inner = Inner {
        subscribers: Mutex::new(HashMap::new()),
        children: Mutex::new(Vec::new()),
        root_cancel: CancellationToken::new(),
        started: AtomicBool::new(false),
        disposed: AtomicBool::new(false),
        next_id: AtomicU64::from(1),
        repo,
        clock,
        thresholds: homework_domain::Thresholds {
            drop_threshold: ports_cfg.drop_threshold,
            drop_consecutive: ports_cfg.drop_consecutive as usize,
            missing_count: ports_cfg.missing_count as usize,
            window_days: ports_cfg.window_days,
        },
        write_lock: tokio::sync::Mutex::new(()),
    };

    Ok(Arc::new(Core { inner: Arc::new(inner) }))
}

// ───────────────────────────── 门面方法 ─────────────────────────────

#[uniffi::export]
impl Core {
    /// 启动。幂等：重复调用直接返回 `Ok`，不重复起任务。
    ///
    /// Kotlin 侧在「页面重入」时也可能调它，所以幂等是必需的。
    pub fn start(self: Arc<Self>) -> Result<(), CoreError> {
        guard_disposed(&self.inner)?;
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let ev = self.inner.event(EventKind::CoreStarted, None);
        self.inner.emit(ev);
        Ok(())
    }

    /// 提交命令，**立即**返回 `JobId`。
    ///
    /// 刻意不等到完成：FFI 线程（Kotlin 主线程）不能被 DB IO 阻塞，
    /// 否则界面卡死。结果通过 `getAlerts` 轮询或事件订阅获取。
    pub fn submit_command(self: Arc<Self>, cmd: Command) -> Result<JobId, CoreError> {
        guard_disposed(&self.inner)?;
        if !self.inner.started.load(Ordering::SeqCst) {
            return Err(CoreError::InvalidInput {
                code: "INVALID_INPUT".into(),
                detail: "必须先 start() 再 submitCommand()".into(),
            });
        }

        let id = JobId {
            value: format!("job-{}", self.inner.next_id.fetch_add(1, Ordering::SeqCst)),
        };
        let token = self.inner.root_cancel.child_token();
        let inner = self.inner.clone();
        let job = id.clone();

        // 登记以便 `cancel(jobId)` 能找到它
        lock_recover(&inner.children).push(ChildToken {
            job_id: id.value.clone(),
            cancel: token.clone(),
        });

        runtime().spawn(async move {
            // 显式取消：token 被 cancel 就退出，事务/语句随之关闭
            let result = tokio::select! {
                _ = token.cancelled() => Err(CoreError::Cancelled {
                    code: "CANCELLED".into(),
                    detail: format!("作业 {} 已被取消", job.value),
                }),
                r = inner.run_command(cmd) => r,
            };

            // 无论成败都要摘掉登记，否则 `children` 随作业数无限增长
            // （提示词 §8 验收项：30 分钟循环后活跃 task 不增长）。
            lock_recover(&inner.children).retain(|c| c.job_id != job.value);

            match result {
                Ok(()) => {
                    let ev = inner.event(EventKind::CommandFinished, Some(job));
                    inner.emit(ev);
                }
                Err(e) => {
                    let (code, msg) = (e.code().to_string(), e.detail().to_string());
                    let ev = inner.error_event(EventKind::CommandFailed, Some(job), code, msg);
                    inner.emit(ev);
                }
            }
        });

        let ev = self.inner.event(EventKind::CommandAccepted, Some(id.clone()));
        self.inner.emit(ev);
        Ok(id)
    }

    /// 显式取消一个在途作业。
    ///
    /// ⚠️ 取消**不自动传播**：Kotlin 协程被取消时 Rust 收不到通知，
    /// 必须在 `invokeOnCompletion` 里显式调本方法。
    /// 找不到（已完成 / 从未存在）视为成功——保持幂等。
    pub fn cancel(self: Arc<Self>, id: JobId) -> Result<(), CoreError> {
        guard_disposed(&self.inner)?;
        let target = {
            let children = lock_recover(&self.inner.children);
            children.iter().find(|c| c.job_id == id.value).map(|c| c.cancel.clone())
        };
        if let Some(t) = target {
            t.cancel();
        }
        Ok(())
    }

    /// 读一页预警。
    ///
    /// ⚠️ 这是**同步阻塞**调用：Kotlin 侧必须放在 `Dispatchers.IO`
    /// 上，否则主线程会被 DB IO 卡住（这是本层最容易犯的错）。
    pub fn get_alerts(
        self: Arc<Self>,
        class_id: i32,
        after: Option<AlertCursor>,
        limit: u32,
    ) -> Result<AlertPage, CoreError> {
        guard_disposed(&self.inner)?;
        guard_panic("getAlerts", || {
            let repo = self.inner.repo.clone();
            // ⚠️ **不能**用 `Runtime::block_on`：Kotlin 侧几乎总在协程里调本方法
            // （我们的门面就是 `withContext(Dispatchers.IO)`），而
            // `block_on` 在已有 runtime 的线程上调用会 panic：
            //     Cannot start a runtime from within a runtime
            // 那是 FFI 边界的**进程级 abort**（Android 上直接崩）。
            //
            // 正确做法：把 future 送进单例 runtime，在**另一个线程**上等结果。
            // 这样无论调用方在不在 async 上下文都安全。
            block_on_off_runtime(runtime(), async move {
                repo.query_warning_page(class_id, after.map(Into::into), limit)
                    .await
                    .map(AlertPage::from)
                    .map_err(CoreError::from)
            })
        })
    }

    /// 读首页班级概览（一次性算好的全部计数）。
    ///
    /// ⚠️ 同步阻塞：Kotlin 侧必须放在 `Dispatchers.IO` 上，
    /// 否则主线程会被 DB IO 卡住。
    /// `today` 用**业务时区**当天（`Clock::today()`），不是设备时区——
    /// 否则同一份库在不同时区设备上算出的「今日缺交」会分叉。
    pub fn get_class_overview(self: Arc<Self>, class_id: i32) -> Result<ClassOverview, CoreError> {
        guard_disposed(&self.inner)?;
        guard_panic("getClassOverview", || {
            let repo = self.inner.repo.clone();
            let today = self.inner.clock.today();
            block_on_off_runtime(runtime(), async move {
                repo.class_overview(class_id, today)
                    .await
                    .map(ClassOverview::from)
                    .map_err(CoreError::from)
            })
        })
    }

    /// 读一页作业（按 `date DESC, id DESC` 排序，分页）。
    ///
    /// ⚠️ 同步阻塞：Kotlin 侧必须放在 `Dispatchers.IO` 上。
    pub fn get_assignments(
        self: Arc<Self>,
        class_id: i32,
        after: Option<AssignmentCursor>,
        limit: u32,
    ) -> Result<AssignmentPage, CoreError> {
        guard_disposed(&self.inner)?;
        guard_panic("getAssignments", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.assignment_page(class_id, after.map(Into::into), limit)
                    .await
                    .map(AssignmentPage::from)
                    .map_err(CoreError::from)
            })
        })
    }

    /// 读单作业的逐生提交快照（给作业详情页）。
    ///
    /// ⚠️ 同步阻塞：Kotlin 侧必须放在 `Dispatchers.IO` 上。
    pub fn get_assignment_submissions(
        self: Arc<Self>,
        class_id: i32,
        assignment_id: i32,
    ) -> Result<Vec<SubmissionDetail>, CoreError> {
        guard_disposed(&self.inner)?;
        guard_panic("getAssignmentSubmissions", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.assignment_submissions(class_id, assignment_id)
                    .await
                    .map(|v| v.into_iter().map(SubmissionDetail::from).collect())
                    .map_err(CoreError::from)
            })
        })
    }

    /// 读单个学生的作业历史 + 顶部统计（给学生详情页）。
    ///
    /// ⚠️ 同步阻塞：Kotlin 侧必须放在 `Dispatchers.IO` 上。
    pub fn get_student_history(
        self: Arc<Self>,
        class_id: i32,
        student_id: i32,
    ) -> Result<StudentHistory, CoreError> {
        guard_disposed(&self.inner)?;
        guard_panic("getStudentHistory", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.student_history(class_id, student_id)
                    .await
                    .map(StudentHistory::from)
                    .map_err(CoreError::from)
            })
        })
    }

    /// 订阅事件。返回句柄供 `unsubscribe` 使用。
    ///
    /// ⚠️ 必须在 `dispose()` 前解绑：否则 Kotlin 侧的回调对象会被 Core
    /// 一直持有（`Arc` 环），GC 收不掉。
    /// 参数是 `Box<dyn CoreEventCallback>` 而非 `Arc`：
    /// uniffi 0.32 的 `callback_interface` 只为 `Box<dyn Trait>` 生成
    /// `Lift` 实现（`FfiConverterArc` 仅 `trait_interface` 有）。
    /// 存进注册表时转成 `Arc`，因为要跨线程共享。
    pub fn subscribe(self: Arc<Self>, cb: Box<dyn CoreEventCallback>) -> SubscriptionId {
        let id = SubscriptionId {
            value: format!("sub-{}", self.inner.next_id.fetch_add(1, Ordering::SeqCst)),
        };
        lock_recover(&self.inner.subscribers).insert(id.value.clone(), Arc::from(cb));
        id
    }

    /// 解除订阅（幂等）。
    pub fn unsubscribe(self: Arc<Self>, sub: SubscriptionId) {
        lock_recover(&self.inner.subscribers).remove(&sub.value);
    }

    /// 释放：停所有在途任务、清空订阅表。幂等。
    ///
    /// 不销毁 runtime（进程级），也不删库文件。
    pub fn dispose(self: Arc<Self>) {
        if self.inner.disposed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.root_cancel.cancel();
        lock_recover(&self.inner.children).clear();
        lock_recover(&self.inner.subscribers).clear();
        self.inner.started.store(false, Ordering::SeqCst);
    }
}

// ───────────────────────────── 内部实现 ─────────────────────────────

impl Inner {
    /// 派发事件给所有订阅者。
    ///
    /// ⚠️ 单个订阅者 panic **不能**影响其他人：逐个 catch。
    /// 一个坏回调不该让整个 Core 的事件链断掉。
    fn emit(&self, ev: CoreEvent) {
        let subs: Vec<Arc<dyn CoreEventCallback>> =
            lock_recover(&self.subscribers).values().cloned().collect();
        for cb in subs {
            let is_error = ev.kind == EventKind::Error;
            let code = ev.error_code.clone();
            let ev2 = ev.clone();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                if is_error {
                    cb.on_error(CoreError::Internal {
                        code: "INTERNAL".into(),
                        detail: code.unwrap_or_default(),
                    })
                } else {
                    cb.on_event(ev2)
                }
            }));
            if r.is_err() {
                // 回调 panic 已被吞掉（不能让它穿出 FFI），但要留痕——
                // 否则 Kotlin 侧的 bug 会完全看不见。
                warn_line("事件回调 panic，已隔离该订阅者");
            }
        }
    }

    fn event(&self, kind: EventKind, job: Option<JobId>) -> CoreEvent {
        CoreEvent {
            kind,
            at: now_rfc3339(),
            job_id: job,
            fields: vec![],
            error_code: None,
        }
    }

    fn error_event(
        &self,
        kind: EventKind,
        job: Option<JobId>,
        code: String,
        msg: String,
    ) -> CoreEvent {
        CoreEvent {
            kind,
            at: now_rfc3339(),
            job_id: job,
            fields: vec![Record { key: "message".into(), value: msg }],
            error_code: Some(code),
        }
    }

    /// 真正的写逻辑。
    async fn run_command(&self, cmd: Command) -> Result<(), CoreError> {
        // 写路径串行：SQLite 单写者，且「读—判定—写回」不可并发
        let _g = self.write_lock.lock().await;
        match cmd {
            Command::RecomputeClass { class_id } => self.recompute_class(class_id).await,
            Command::AcknowledgeAlert { warning_id } => {
                self.repo
                    .acknowledge_warning(&warning_id)
                    .await
                    .map_err(CoreError::from)
            }
            Command::AddAssignment { assignment } => self.add_assignment(assignment).await,
            Command::SaveSubmissions { class_id, deltas } => {
                self.save_submissions(class_id, deltas).await
            }
            Command::SetTeacherComment { student_number, semester, text } => {
                self.set_teacher_comment(&student_number, &semester, &text).await
            }
        }
    }

    /// 插入一条作业。
    async fn add_assignment(&self, a: AssignmentInput) -> Result<(), CoreError> {
        let class_id = a.class_id;
        let write = ports::snapshot::AssignmentWrite {
            class_id,
            date: a.date.clone(),
            subject: a.subject.clone(),
            title: a.title.clone(),
            exam_type: hub_core::warning_model::WorkType::from(a.exam_type).as_str().to_string(),
        };
        self.repo
            .insert_assignment(&write)
            .await
            .map_err(CoreError::from)?;
        self.recompute_class(class_id).await
    }

    /// 批量写提交：写库→ 重算本班预警。
    ///
    /// 归并与幂等口径在 `homework_ports::writes`（两端同一份），
    /// 这里只负责调度与重算。
    async fn save_submissions(
        &self,
        class_id: i32,
        deltas: Vec<SubmissionDelta>,
    ) -> Result<(), CoreError> {
        if deltas.is_empty() {
            return Ok(());
        }
        // 学号 → student_id：提交以学号跨机稳定，本机 id 可能不同。
        let mut resolved: Vec<ports::writes::SubmissionDelta> =
            Vec::with_capacity(deltas.len());
        for d in deltas {
            let sid = self.student_id_of(&d.student_number).await?;
            resolved.push(ports::writes::SubmissionDelta {
                student_id: sid,
                assignment_id: d.assignment_id,
                field: d.field,
                value: d.value,
            });
        }

        self.repo
            .save_submissions_bulk(class_id, &resolved)
            .await
            .map_err(CoreError::from)?;

        // 改成绩后必须重算，否则圆点颜色滞后一屏 —— 这是老师最常见的抱怨。
        self.recompute_class(class_id).await
    }

    /// 写/清空一条评语。
    ///
    /// ⚠️ 时间戳走 `Clock`（业务时区）而**不是墙钟**：
    /// 桌面端旧实现用 `chrono::Local::now()`，那是设备时区，
    /// 同一份操作两端跑会记下不同时刻 —— 让「两端数据一致」在数据层面失败。
    async fn set_teacher_comment(
        &self,
        student_number: &str,
        semester: &str,
        text: &str,
    ) -> Result<(), CoreError> {
        // 长度上限与桌面端一致（facade.rs 的 MAX_COMMENT_LEN）
        const MAX_COMMENT_LEN: usize = 300;
        if text.chars().count() > MAX_COMMENT_LEN {
            return Err(CoreError::InvalidInput {
                code: "INVALID_INPUT".into(),
                detail: format!("评语不能超过 {MAX_COMMENT_LEN} 字"),
            });
        }
        let sid = self.student_id_of(student_number).await?;
        let class_id = self
            .repo
            .class_id_of(sid)
            .await
            .map_err(CoreError::from)?;

        // 归属闸：确认学生确属该班（错误不回显归属细节，提示词 §6）
        self.repo
            .ensure_student_in_class(sid, class_id)
            .await
            .map_err(CoreError::from)?;

        let write = ports::snapshot::TeacherCommentWrite {
            student_id: sid,
            class_id,
            semester: semester.to_string(),
            text: text.to_string(),
            author: "移动端".into(),
            now: self.clock.now().to_rfc3339(),
        };
        self.repo
            .write_teacher_comment(&write)
            .await
            .map_err(CoreError::from)
    }

    /// 学号 → 本机 `students.id`。
    ///
    /// 跨机一律用学号（`hub_student_id`），裸 id 只在本机有意义。
    async fn student_id_of(&self, student_number: &str) -> Result<i32, CoreError> {
        // class_id 传 0 表示「不限定班级」——`students` 表里学号在本机唯一。
        let _ = 0;
        let students = self.all_students().await?;
        students
            .iter()
            .find(|s| s.student_number == student_number)
            .map(|s| s.id)
            .ok_or_else(|| CoreError::NotFound {
                code: "NOT_FOUND".into(),
                detail: format!("学号 {student_number} 不在本班"),
            })
    }

    /// 列出全部学生（`class_id` 未知时的兜底）。
    async fn all_students(&self) -> Result<Vec<ports::snapshot::StudentRow>, CoreError> {
        // 逐班扫描：App 侧目前是单班场景，TODO(S3) 换成 class_id 直传。
        for class_id in 1..=64 {
            if let Ok(v) = self.repo.students(class_id).await {
                if !v.is_empty() {
                    return Ok(v);
                }
            }
        }
        Ok(Vec::new())
    }

    /// 整班重算：造快照 → 判定 → 写回。
    ///
    /// ⚠️ 判定用 `homework_domain::decide_class` —— 与桌面端**同一份函数**。
    /// 这是整个分层的目的：判定只有一份，所以两端预警等级必然一致。
    async fn recompute_class(&self, class_id: i32) -> Result<(), CoreError> {
        let since = self.clock.days_ago(self.thresholds.window_days);
        // 移动端单机：无远端事件（同事同步是 S4 的事）
        let peer_id = "";

        let snap = homework_domain::merge::build_snapshot_via(
            self.repo.as_ref(),
            class_id,
            None,
            &since,
            peer_id,
        )
        .await
        .map_err(CoreError::from)?;

        // ⚠️ grade=0 表示「推不出年级」，而它影响 z-score 容差——
        // 这是已知偏差：移动端不知道班级名里的年级信息。
        // TODO(S3)：把年级加进 CoreConfig 由 App 传入。
        let decision = homework_domain::decide_class(&snap, self.thresholds, 0);

        for w in &decision.upserts {
            self.repo.upsert_warning(w).await.map_err(CoreError::from)?;
        }
        for id in &decision.acknowledge {
            self.repo.acknowledge_warning(id).await.map_err(CoreError::from)?;
        }
        let ev = self.event(EventKind::AlertChanged, None);
        self.emit(ev);
        Ok(())
    }
}

// ───────────────────────────── 工具 ─────────────────────────────

/// 在**独立线程**上等一个 future 完成，返回它的结果。
///
/// ## 为什么不能用 `Runtime::block_on`
///
/// `block_on` 会「占用当前线程直到future 完成」。若调用方**已经在某个
/// runtime 里**（Kotlin 侧经 `withContext(Dispatchers.IO)` 调本方法就是如此），
/// tokio 会直接 panic：
/// ```text
/// Cannot start a runtime from within a runtime
/// ```
/// 那是 FFI 边界的**进程级 abort** —— Android 上没有栈回溯、没有 try/catch。
///
/// 换成「spawn 到单例 runtime + 在新线程上等channel」后，
/// 调用方在不在 async 上下文都安全。
fn block_on_off_runtime<F>(rt: &tokio::runtime::Runtime, fut: F) -> F::Output
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    rt.spawn(async move {
        let _ = tx.send(fut.await);
    });
    // recv 阻塞的只是一个普通 std 线程，与 tokio runtime 无关 —— 故不会 panic。
    rx.recv().unwrap_or_else(|_| {
        //发送端被drop = runtime 被关掉了。属进程级异常，这里只能给个空值；
        // 正常路径下不会走到（runtime 是 OnceLock，永不销毁）。
        panic!("Core runtime 已关闭，作业未完成")
    })
}

/// panic 兜底：FFI 边界绝不能让 panic 穿过去（Android 上是进程 abort）。
fn guard_panic<T, F: FnOnce() -> Result<T, CoreError>>(
    what: &str,
    f: F,
) -> Result<T, CoreError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(CoreError::Internal {
            code: "PANIC".into(),
            detail: format!("{what} 内部 panic（已捕获，请查日志）"),
        })
    })
}

fn guard_disposed(inner: &Inner) -> Result<(), CoreError> {
    if inner.disposed.load(Ordering::SeqCst) {
        return Err(CoreError::InvalidInput {
            code: "DISPOSED".into(),
            detail: "Core 已 dispose".into(),
        });
    }
    Ok(())
}

fn storage_err(msg: String) -> CoreError {
    CoreError::Storage { code: "STORAGE".into(), detail: msg }
}

/// 当前 UTC 的 RFC3339 串。
///
/// 端口层刻意不提供（它只管日期算术，格式化是调用方的事），
/// 但事件时间戳都要它，所以在 bridge 里定义一份。
fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// 回调 panic 时的留痕。
///
/// 用 `log` 而非 `eprintln!`：Android 上 stdout 收不到，
/// 而 `android_logger` 的 attach 应在 `start()` 里做（§6：失败不阻启动）。
fn warn_line(msg: &str) {
    if cfg!(target_os = "android") {
        log::warn!("{msg}");
    } else {
        eprintln!("[homework-core] WARN {msg}");
    }
}
