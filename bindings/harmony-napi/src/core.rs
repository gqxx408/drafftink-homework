//! # HomeworkCore —— 鸿蒙 NAPI 的统一门面
//!
//! 与 `android-uniffi/src/core.rs` **同一份领域逻辑**，只是导出宏换成
//! `#[napi]`（napi-ohos 的对应物），且事件回调走
//! `napi_ohos::ThreadsafeFunction`（ArkTS runtime 不是线程安全的，Rust worker
//! 禁止直接调 ArkTS 对象，唯一回传路径就是 ThreadsafeFunction——提示词 §4）。
//!
//! 七个方法：`create / start / submit_command / cancel / get_alerts /
//! subscribe / dispose`，与 Android 侧**逐字对应**（§8 双端一致性）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use homework_ports as ports;
use homework_ports::clock::Clock;
use homework_ports::snapshot::SnapshotRepository;
use napi_ohos::Status;
use napi_ohos::threadsafe_function::{ThreadsafeCallContext, ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive_ohos::napi;
use tokio_util::sync::CancellationToken;

use crate::types::*;

/// 进程级单例 runtime（提示词 §2.2）。
///
/// 2 个 worker：够跑 SQLite 的并发读，又不至于在低配手机上抢核。
/// `OnceLock` 保证只初始化一次，且**永不销毁**——runtime drop 会
/// 取消所有 spawn 的任务，进程退出时不需要这样做。
///
/// ⚠️ 与规格 §4 napi 示例里的 `HomeworkCore { runtime: Arc<Runtime> }`
/// 不同：这里用进程级单例而非每实例持有 runtime。理由同 `android-uniffi`
/// ——`dispose()` 不销毁 runtime（那是进程级的），只停本 Core 的任务；
/// 每实例 runtime 在 drop 时若被误关会连带取消别的 Core。若 napi-ohos
/// 1.2 的 async 支持要求实例持有 runtime，可改回字段式并加 `block_on_off_runtime`。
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

/// 锁 Mutex 并**从中毒中恢复**（理由同 android-uniffi）。
fn lock_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Core 的共享状态。
struct Inner {
    /// 事件回调注册表（ThreadsafeFunction，跨线程安全）。
    ///
    /// ArkTS 的回调对象**不能**被 Rust worker 线程持有引用——只能通过
    /// `ThreadsafeFunction` 在 ArkTS runtime 上异步调用。所以这里存的是
    /// tsfn 而非 `Arc<dyn Trait>`（那是 uniffi 的玩法）。
    subscribers: Mutex<HashMap<String, ThreadsafeFunction<CoreEvent, (), CoreEvent, Status, false>>>,
    /// 在途作业的子取消令牌（按 `job_id` 索引）。
    children: Mutex<Vec<ChildToken>>,
    /// 根取消令牌。`dispose()` 取消它，所有在途任务随之结束。
    root_cancel: CancellationToken,
    /// 是否已 `start`。
    started: AtomicBool,
    /// 是否已 `dispose`。
    disposed: AtomicBool,
    /// 订阅/作业 id 的单调计数器。
    next_id: AtomicU64,
    /// 仓储（redb 驱动）。
    repo: Arc<dyn SnapshotRepository>,
    /// 时钟（锚定业务时区，不是设备时区）。
    clock: Arc<dyn Clock>,
    /// 阈值与窗口。
    thresholds: homework_domain::Thresholds,
    /// 写路径串行守卫。
    write_lock: tokio::sync::Mutex<()>,
}

/// 鸿蒙 NAPI 门面。
#[napi]
pub struct HomeworkCore {
    inner: Arc<Inner>,
}

// ───────────────────────────── 创建 ─────────────────────────────

#[napi]
impl HomeworkCore {
    /// 创建 Core 实例（工厂方法）。
    ///
    /// 配置里的时区与阈值**在这里就校验**（`CoreConfig::into_ports`），
    /// 不留到第一次判定期。
    ///
    /// `db_path` 来自 `CoreConfig.db_path`（与规格 §4 napi 示例一致：
    /// 不单独传 db_path 参数）。库不存在会自动创建并跑迁移。
    #[napi(factory)]
    pub fn create(config: CoreConfig) -> napi_ohos::Result<Self> {
        if config.db_path.is_empty() {
            return Err(CoreError::InvalidInput {
                code: "INVALID_INPUT".into(),
                detail: "dbPath 不能为空".into(),
            }
            .into());
        }

        let path = std::path::PathBuf::from(&config.db_path);
        let ports_cfg = config.into_ports()?;
        let backend = homework_storage_sqlite::FjallBackend::open(&path)
            .map_err(|e| storage_err(format!("打开库失败：{e}")))?;
        backend
            .migrate()
            .map_err(|e| storage_err(format!("迁移失败：{e}")))?;

        let repo: Arc<dyn SnapshotRepository> =
            Arc::new(homework_storage_sqlite::FjallRepo::new(Arc::new(backend)));

        // 时钟锚定**业务时区**（默认东八区），不是设备时区。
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

        Ok(Self { inner: Arc::new(inner) })
    }

    /// 启动。幂等：重复调用直接返回 `Ok`。
    #[napi]
    pub fn start(&self) -> napi_ohos::Result<()> {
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
    /// 刻意不等到完成：NAPI 线程不能被 DB IO 阻塞，否则界面卡死。
    /// 结果通过 `get_alerts` 轮询或事件订阅获取。
    ///
    /// ⚠️ napi-ohos 把 `async fn` 包成 Promise，由它自己的 tokio runtime
    /// 驱动。本函数 spawn 到单例 runtime 后**立即**返回 `JobId`，
    /// 所以 Promise 瞬间 resolve，不阻塞 ArkTS。
    #[napi]
    pub async fn submit_command(&self, cmd: Command) -> napi_ohos::Result<JobId> {
        guard_disposed(&self.inner)?;
        if !self.inner.started.load(Ordering::SeqCst) {
            return Err(CoreError::InvalidInput {
                code: "INVALID_INPUT".into(),
                detail: "必须先 start() 再 submitCommand()".into(),
            }
            .into());
        }

        let id = JobId {
            value: format!("job-{}", self.inner.next_id.fetch_add(1, Ordering::SeqCst)),
        };
        let token = self.inner.root_cancel.child_token();
        let inner = self.inner.clone();
        let job = id.clone();

        lock_recover(&inner.children).push(ChildToken {
            job_id: id.value.clone(),
            cancel: token.clone(),
        });

        runtime().spawn(async move {
            let result = tokio::select! {
                _ = token.cancelled() => Err(CoreError::Cancelled {
                    code: "CANCELLED".into(),
                    detail: format!("作业 {} 已被取消", job.value),
                }),
                r = inner.run_command(cmd) => r,
            };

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
    /// ⚠️ 取消**不自动传播**：ArkTS 的 Promise 被取消时 Rust 收不到通知，
    /// 必须在 `catch`/取消逻辑里显式调本方法。找不到（已完成/从未存在）视为成功。
    #[napi]
    pub fn cancel(&self, id: JobId) -> napi_ohos::Result<()> {
        guard_disposed(&self.inner)?;
        let target = {
            let children = lock_recover(&self.inner.children);
            children
                .iter()
                .find(|c| c.job_id == id.value)
                .map(|c| c.cancel.clone())
        };
        if let Some(t) = target {
            t.cancel();
        }
        Ok(())
    }

    /// 读一页预警（同步阻塞）。
    ///
    /// ⚠️ NAPI 线程会被 DB IO 卡住，ArkTS 侧必须放在 `taskpool` 上调用，
    /// 不要在主线程直接 `await getAlerts`。
    #[napi]
    pub fn get_alerts(
        &self,
        class_id: i32,
        after: Option<AlertCursor>,
        limit: u32,
    ) -> napi_ohos::Result<AlertPage> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("getAlerts", || {
            let repo = self.inner.repo.clone();
            // ⚠️ **不能**用 `Runtime::block_on`：NAPI 回调可能在某 runtime 的
            // 线程上被调用，`block_on` 会 panic「Cannot start a runtime from
            // within a runtime」——FFI 边界的进程级 abort。
            // 用「spawn 到单例 runtime + 在新线程上等 channel」避免。
            block_on_off_runtime(runtime(), async move {
                repo.query_warning_page(class_id, after.map(Into::into), limit)
                    .await
                    .map(AlertPage::from)
                    .map_err(CoreError::from)
            })
        })?)
    }

    // ───────────────────────── 只读查询（UI 5 页用） ─────────────────────────
    //
    // 与 `get_alerts` 同构：`guard_disposed` + `guard_panic`（§6：FFI 边界绝不
    // 让 panic 穿过去）+ `block_on_off_runtime`（NAPI 线程不能 `block_on`，
    // 否则 runtime-within-runtime panic = 进程 abort）。
    //
    // ⚠️ 「今天」一律由 Core 的 `Clock` 按**业务时区**算，**绝不**让 ArkTS 传
    // 设备日期上来：否则同一份数据在不同时区设备上会算出不同的今日概览
    // （`chrono::Local::now()` 是跨端一致性的老坑，见根 MEMORY.md）。

    /// 首页概览（同步阻塞）。
    #[napi]
    pub fn get_class_overview(&self, class_id: i32) -> napi_ohos::Result<ClassOverview> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("getClassOverview", || {
            let repo = self.inner.repo.clone();
            let today = self.inner.clock.today();
            block_on_off_runtime(runtime(), async move {
                repo.class_overview(class_id, today)
                    .await
                    .map(ClassOverview::from)
                    .map_err(CoreError::from)
            })
        })?)
    }

    /// 一页作业（同步阻塞）。`after` 传 `null` 取首页。
    #[napi]
    pub fn get_assignments(
        &self,
        class_id: i32,
        after: Option<AssignmentCursor>,
        limit: u32,
    ) -> napi_ohos::Result<AssignmentPage> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("getAssignments", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.assignment_page(class_id, after.map(Into::into), limit)
                    .await
                    .map(AssignmentPage::from)
                    .map_err(CoreError::from)
            })
        })?)
    }

    /// 一次作业的学生提交明细（同步阻塞）。
    #[napi]
    pub fn get_assignment_submissions(
        &self,
        class_id: i32,
        assignment_id: i32,
    ) -> napi_ohos::Result<Vec<SubmissionDetail>> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("getAssignmentSubmissions", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.assignment_submissions(class_id, assignment_id)
                    .await
                    .map(|v: Vec<ports::dto::SubmissionDetail>| {
                        v.into_iter().map(SubmissionDetail::from).collect()
                    })
                    .map_err(CoreError::from)
            })
        })?)
    }

    /// 单个学生的历史 + 顶部统计（同步阻塞）。
    #[napi]
    pub fn get_student_history(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> napi_ohos::Result<StudentHistory> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("getStudentHistory", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.student_history(class_id, student_id)
                    .await
                    .map(StudentHistory::from)
                    .map_err(CoreError::from)
            })
        })?)
    }

    // ───────────────────── 首启 Bootstrap（同步，需拿回执） ─────────────────────
    //
    // ⚠️ 为什么这两个不走 `submitCommand` 的 job 队列：
    // job 队列只回 `JobId`，而首启**必须**拿到新建班的 `class_id` 才能继续
    // （后续所有页面都按 classId 查数据）。绕一圈用事件回传 id 只会更复杂。
    // 首启是单次、无并发的操作，不需要取消/进度；driver 内部仍有 Mutex 串行化。

    /// 新建班级，返回 `class_id`（同步阻塞）。
    ///
    /// ⚠️ **没有 teacher_id 参数**：提示词 §6「teacher_id 绝不来自前端」，
    /// 归属由 driver 决定（单机单老师 → 取/建本地默认账号）。
    #[napi]
    pub fn add_class_sync(&self, name: String) -> napi_ohos::Result<i32> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("addClassSync", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.add_class(&name).await.map_err(CoreError::from)
            })
        })?)
    }

    /// 批量导入学生（`[学号, 姓名]`），返回导入条数（同步阻塞）。
    ///
    /// 班内学号唯一，重复报 `Conflict`（对应 ArkTS 的 `CoreError`）。
    #[napi]
    pub fn import_students_sync(
        &self,
        class_id: i32,
        students: Vec<(String, String)>,
    ) -> napi_ohos::Result<u32> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("importStudentsSync", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                repo.import_students(class_id, &students)
                    .await
                    .map(|n| n as u32)
                    .map_err(CoreError::from)
            })
        })?)
    }

    /// 是否已有班级（首启路由用：库空 → 先跑 Setup）。
    ///
    /// 探 class_id 1..=8：空库时 `class()` 返回 `None`。取 8 是因为首启只会建
    /// 一个班，够用；真要多班列表，应另加 `get_classes()` 而不是把这里放大。
    #[napi]
    pub fn has_any_class(&self) -> napi_ohos::Result<bool> {
        guard_disposed(&self.inner)?;
        Ok(guard_panic("hasAnyClass", || {
            let repo = self.inner.repo.clone();
            block_on_off_runtime(runtime(), async move {
                for id in 1..=8 {
                    if let Ok(Some(c)) = repo.class(id).await {
                        if !c.name.is_empty() {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            })
        })?)
    }

    /// 订阅事件。返回句柄供 `unsubscribe` 使用。
    ///
    /// ⚠️ 必须在 `dispose()` 前解绑，否则 tsfn 持有的 ArkTS 回调对象
    /// 会被 Core 一直引用，GC 收不掉。
    ///
    /// `env` 与 `cb` 由 napi-ohos 自动注入（首参 `napi_ohos::Env`、
    /// 第二参 `napi_ohos::Function`）。`ts_args_type` 让生成的 `index.d.ts`
    /// 把回调写成 `(event: CoreEvent) => void`。
    #[napi(ts_args_type = "(event: CoreEvent) => void")]
    pub fn subscribe(&self, cb: napi_ohos::bindgen_prelude::Function<CoreEvent, ()>) -> napi_ohos::Result<SubscriptionId> {
        guard_disposed(&self.inner)?;

        // ⚠️ napi-ohos 1.2：`ThreadsafeFunction::create` 是 `pub(crate)`，公开路径是
        // `Function::build_threadsafe_function::<T>()`（builder）。它从 `Function` 自身取
        // `Env`，所以**不再需要** `env: Env` 参数（否则 `Env: FromNapiValue` 不满足而报错）。
        // 回调闭包返回 `Result<CoreEvent>`（单个入参），对应 ArkTS `(event) => void`。
        let tsfn: ThreadsafeFunction<CoreEvent, (), CoreEvent, Status, false> =
            cb.build_threadsafe_function::<CoreEvent>()
                .build_callback(|ctx: ThreadsafeCallContext<CoreEvent>| Ok(ctx.value))?;

        let id = SubscriptionId {
            value: format!("sub-{}", self.inner.next_id.fetch_add(1, Ordering::SeqCst)),
        };
        lock_recover(&self.inner.subscribers).insert(id.value.clone(), tsfn);
        Ok(id)
    }

    /// 解除订阅（幂等）。
    #[napi]
    pub fn unsubscribe(&self, sub: SubscriptionId) {
        if let Some(tsfn) = lock_recover(&self.inner.subscribers).remove(&sub.value) {
            // napi 的 ThreadsafeFunction 在不再被引用时由 GC 释放；
            // 若需要立即释放，可在此 `tsfn.abort()`（消费 self，需先 remove）。
            let _ = tsfn;
        }
    }

    /// 释放：停所有在途任务、清空订阅表。幂等。不销毁 runtime、不删库文件。
    #[napi]
    pub fn dispose(&self) {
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
    /// 派发事件给所有订阅者（经 ThreadsafeFunction，在 ArkTS runtime 上执行）。
    fn emit(&self, ev: CoreEvent) {
        // `ThreadsafeFunction` 在 napi-ohos 1.2 不实装 `Clone`，按引用遍历；
        // `call` 返回 `Status`（普通 enum，非 `Result`），按 `!= Status::Ok` 判失败。
        let subs = lock_recover(&self.subscribers);
        for tsfn in subs.values() {
            let status = tsfn.call(ev.clone(), ThreadsafeFunctionCallMode::NonBlocking);
            if status != Status::Ok {
                warn_line(&format!("事件回调派发失败: {status:?}"));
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
            fields: vec![Record {
                key: "message".into(),
                value: msg,
            }],
            error_code: Some(code),
        }
    }

    /// 真正的写逻辑。
    async fn run_command(&self, cmd: Command) -> Result<(), CoreError> {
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
            Command::SetTeacherComment {
                student_number,
                semester,
                text,
            } => {
                self.set_teacher_comment(&student_number, &semester, &text)
                    .await
            }
        }
    }

    async fn add_assignment(&self, a: AssignmentInput) -> Result<(), CoreError> {
        let class_id = a.class_id;
        let write = ports::snapshot::AssignmentWrite {
            class_id,
            date: a.date.clone(),
            subject: a.subject.clone(),
            title: a.title.clone(),
            exam_type: hub_core::warning_model::WorkType::from(a.exam_type)
                .as_str()
                .to_string(),
        };
        self.repo
            .insert_assignment(&write)
            .await
            .map_err(CoreError::from)?;
        self.recompute_class(class_id).await
    }

    async fn save_submissions(
        &self,
        class_id: i32,
        deltas: Vec<SubmissionDelta>,
    ) -> Result<(), CoreError> {
        if deltas.is_empty() {
            return Ok(());
        }
        let mut resolved: Vec<ports::writes::SubmissionDelta> = Vec::with_capacity(deltas.len());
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

        self.recompute_class(class_id).await
    }

    async fn set_teacher_comment(
        &self,
        student_number: &str,
        semester: &str,
        text: &str,
    ) -> Result<(), CoreError> {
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

    async fn student_id_of(&self, student_number: &str) -> Result<i32, CoreError> {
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

    async fn all_students(&self) -> Result<Vec<ports::snapshot::StudentRow>, CoreError> {
        for class_id in 1..=64 {
            if let Ok(v) = self.repo.students(class_id).await {
                if !v.is_empty() {
                    return Ok(v);
                }
            }
        }
        Ok(Vec::new())
    }

    async fn recompute_class(&self, class_id: i32) -> Result<(), CoreError> {
        let since = self.clock.days_ago(self.thresholds.window_days);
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

        // ⚠️ grade=0 表示「推不出年级」，影响 z-score 容差（已知偏差）。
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

/// 在**独立线程**上等一个 future 完成，返回它的结果（避免 runtime-within-runtime）。
fn block_on_off_runtime<F>(rt: &tokio::runtime::Runtime, fut: F) -> F::Output
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    rt.spawn(async move {
        let _ = tx.send(fut.await);
    });
    rx.recv().unwrap_or_else(|_| {
        panic!("Core runtime 已关闭，作业未完成")
    })
}

/// panic 兜底：FFI 边界绝不能让 panic 穿过去（鸿蒙上是进程 abort）。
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
    CoreError::Storage {
        code: "STORAGE".into(),
        detail: msg,
    }
}

/// 当前 UTC 的 RFC3339 串。
fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// 回调/派发失败的留痕。
///
/// ⚠️ 鸿蒙上 `log` 没有默认后端会编译成 no-op；若要在 hilog 看到，
/// 需在 App 侧或本 crate 接一个 `log` 的 hilog 实现（napi-ohos 不自动提供）。
/// 失败不阻启动（§6）。
fn warn_line(msg: &str) {
    log::warn!("[homework-core] {msg}");
}
