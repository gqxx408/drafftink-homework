//! # homework-storage —— 移动端纯 Rust 存储驱动（fjall）
//!
//! 用 [`fjall`]（LSM-tree 嵌入式 ACID KV，**零 C、零 libsqlite3-sys**）实现
//! [`homework_ports::SnapshotRepository`]，让 Android / 鸿蒙端能在**同一份
//! 逻辑 schema** 上跑与桌面端 sqlx **同一份判定逻辑**。
//!
//! ## 为什么是纯 Rust 引擎而不是 rusqlite
//!
//! 旧实现用 `rusqlite`(bundled) 把 `sqlite3.c` 编进 .so，因此它被迫排除在
//! workspace 之外（与桌面端 sqlx 的 `libsqlite3-sys 0.26` 符号冲突）。改用
//! 纯 Rust 引擎后**彻底不碰任何 C 工具链**：鸿蒙/Android 交叉编译不再有 `sqlite3.c`，
//! 满足提示词 §8 的「core 依赖树零 C」目标；也顺带消解了上面的 exclude 冲突
//! （见根 Cargo.toml 注释，可重新评估是否回收进 workspace）。
//!
//! ## 引擎演进：redb → fjall（2026-10-11）
//!
//! 最初用 redb，后换 fjall 3.x，两个理由：
//! 1. redb 的 `begin_read()` **全局串行**，多读并发差（需 `spawn_blocking` 绕）；
//! 2. redb manifest 带 `crate-type = ["cdylib","rlib"]`（它无 feature 可关），
//!    交叉编译时会白建一个用不上的 `libredb-*.so`，而该 cdylib 链接失败会**拖挂
//!    整个 build**。fjall 的 `[lib]` 只有 rlib。
//!
//! ## 数据模型
//!
//! 8 张表各映射成一个 fjall **keyspace**（各自独立 LSM 树，等价 column family；
//! 键与值都用 JSON 字符串，简单且无歧义）：
//! - `users` / `classes` / `students`：主键 = 本机 id 字符串
//! - `students_by_class`：二级索引，键 = `"{class_id}:{student_number}"`，值 = 学生 id
//!   （天然按学号二进制序，对应 SQL `ORDER BY student_number`）
//! - `assignments` / `assignments_by_class`：作业主键 id；二级索引键 =
//!   `"{class_id}:{date}:{id:010}"`，值 = 作业 id（按 date DESC, id DESC 序）
//! - `submissions`：键 = `"{assignment_id}:{student_id}"`（UPSERT 主键）
//! - `local_warnings`：键 = `warning_id`
//! - `teacher_comments`：键 = `"{student_id}:{semester}"`
//! - `p2p_remote_events`：键 = `event_id`
//! - `_meta`：schema 版本 + 各迁移文件校验和（给 schema_parity 守门用）
//!
//! ## ⚠️ 迭代顺序 = §8 的生命线（换引擎时务必先验证）
//!
//! LSM 引擎不保证迭代顺序，但**本 driver 的排序语义依赖它**。已实测 fjall 3.1.12
//! 的 `range(..)` / `prefix(..)` 返回**严格字典序**（含 `"1" < "10" < "2"` 这种
//! 字符串序陷阱），与 redb B-tree 一致 —— 这是 §8 能保住的前提。若将来换引擎，
//! **必须先跑一个迭代序探针再改**，否则同一份数据会在两端算出不同预警。
//!
//! ## 并发模型（serial executor）
//!
//! `Arc<Mutex<Database>>` 与旧 `Arc<Mutex<Connection>>` 同构：单写者、串行化是
//! **正确**语义。fjall 本身支持并发读写，但这里刻意保留串行执行器：
//! 1. 让跨方法语义与旧实现完全一致；
//! 2. `insert_assignment` 的「读 max(id) → +1 → 写」与 `save_submissions_bulk`
//!    的「单事务读改写」依赖它才是原子的（fjall 的 WriteBatch 只保证**写**原子，
//!    读-改-写之间的原子性要靠这把锁）。
//!
//! ## 查询语义一致性（§8 双端一致性的照妖镜）
//!
//! 每个读方法返回的**行与排序**必须和桌面端 sqlx 版逐字相同，否则同一份数据
//! 在两端算出不同预警。具体约定：
//! - `local_submissions`：`ORDER BY date ASC, id ASC`（日期串字典序 = 时间序）
//! - `student_history` / `assignment_page`：`ORDER BY date DESC, id DESC`
//! - `students`：`ORDER BY student_number`（二级索引键序即二进制序）
//! - `query_warning_page`：游标 `(student_id, warning_id)` 字典序
//! - `remote_events`：`ORDER BY occurred_at ASC`
//!
//! `tests/cross_driver_parity.rs` 用同一份数据集造快照，与桌面端黄金 JSON 逐字节比对。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use fjall::{Database, Keyspace, KeyspaceCreateOptions, PersistMode};
use homework_ports::dto::{
    AlertCursor, AlertDto, AlertPage, AlertStatus, AssignmentCursor, AssignmentPage,
    AssignmentSummary, ClassOverview, DtoSeverity, StudentHistory, StudentRecord, SubmissionDetail,
};
use homework_ports::error::{CoreError, CoreResult};
use homework_ports::snapshot::{
    AssignmentWrite, ClassRow, RemoteEventRow, SnapshotRepository, StudentRow, SubmissionRow,
    TeacherCommentWrite, WarningWrite,
};
use homework_ports::writes::{default_submission, merge_deltas, ExistingSubmission, SubmissionDelta};
use serde::Serialize;

// ── 移动端 TCP 同步适配器：把 fjall 存储接入 homework-sync 的客户端端口 ──
mod sync_store;

// ── keyspace 名：所有键/值都是 JSON 字符串 ──
const USERS: &str = "users";
const CLASSES: &str = "classes";
const STUDENTS: &str = "students";
const STUDENTS_BY_CLASS: &str = "students_by_class";
const ASSIGNMENTS: &str = "assignments";
const ASSIGNMENTS_BY_CLASS: &str = "assignments_by_class";
const SUBMISSIONS: &str = "submissions";
const LOCAL_WARNINGS: &str = "local_warnings";
const TEACHER_COMMENTS: &str = "teacher_comments";
const P2P_REMOTE_EVENTS: &str = "p2p_remote_events";
// ── 移动端 TCP 同步用（homework-sync 客户端端口） ──
// outbox：断网/杀后台不丢数据——本地先落 pending，有连接再重放（规格 §8）。
const SYNC_OUTBOX: &str = "sync_outbox";
// inbox：收到服务端增量后原样落库（保真 + 可重处理），键 = event_id。
const SYNC_INBOX: &str = "sync_inbox";
const META: &str = "_meta";

/// 全部 keyspace 名（迁移时逐个打开即创建；`table_names()` 的期望全集）。
const ALL_KEYSPACES: &[&str] = &[
    USERS,
    CLASSES,
    STUDENTS,
    STUDENTS_BY_CLASS,
    ASSIGNMENTS,
    ASSIGNMENTS_BY_CLASS,
    SUBMISSIONS,
    LOCAL_WARNINGS,
    TEACHER_COMMENTS,
    P2P_REMOTE_EVENTS,
    SYNC_OUTBOX,
    SYNC_INBOX,
    META,
];

/// schema 版本（与桌面端逻辑 schema 对齐的标记；不保证文件级兼容）。
const SCHEMA_VERSION: &str = "1";

/// 迁移清单：**内联** `homework-core/migrations/` 下的真实文件。
///
/// 顺序必须与文件名顺序一致（sqlx 按文件名时间顺序执行），且**只在这里**登记一次。
/// 这里不再把 SQL 当可执行语句（fjall 无 SQL），但保留清单有两个守门作用：
/// 1. `schema_parity::test_every_migration_file_is_registered` —— 桌面端加迁移忘了登记就红；
/// 2. `migrate()` 把每个文件的校验和写进 `_meta`，两端编进来的字节不一致立刻发现。
pub const MIGRATIONS: &[(&str, &str)] = &[
    (
        "20260101000000_init",
        include_str!("../../homework-core/migrations/20260101000000_init.sql"),
    ),
    (
        "20260913000001_warning_id_unique",
        include_str!("../../homework-core/migrations/20260913000001_warning_id_unique.sql"),
    ),
    (
        "20260913000002_assignment_exam_type",
        include_str!("../../homework-core/migrations/20260913000002_assignment_exam_type.sql"),
    ),
    (
        "20260919100000_p2p_sync",
        include_str!("../../homework-core/migrations/20260919100000_p2p_sync.sql"),
    ),
    (
        "20261001000000_wrong_question",
        include_str!("../../homework-core/migrations/20261001000000_wrong_question.sql"),
    ),
    (
        "20261003000000_teacher_comments",
        include_str!("../../homework-core/migrations/20261003000000_teacher_comments.sql"),
    ),
];

// ── 行值（全部可 JSON 序列化；字段与桌面端各表列一一对应） ──

#[derive(Serialize, serde::Deserialize)]
struct UserValue {
    id: i32,
    username: String,
    password_hash: String,
    display_name: String,
}

#[derive(Serialize, serde::Deserialize)]
struct ClassValue {
    id: i32,
    teacher_id: i32,
    name: String,
    class_uid: String,
    semester: String,
}

#[derive(Serialize, serde::Deserialize)]
struct StudentValue {
    id: i32,
    class_id: i32,
    student_number: String,
    name: String,
}

#[derive(Serialize, serde::Deserialize)]
struct AssignmentValue {
    id: i32,
    class_id: i32,
    date: String,
    subject: String,
    title: String,
    exam_type: String,
}

#[derive(Serialize, serde::Deserialize)]
struct SubmissionValue {
    assignment_id: i32,
    student_id: i32,
    status: String,
    score: Option<String>,
    correction_status: String,
    wrong_questions: Option<String>,
    grade_level: Option<String>,
    hub_synced: bool,
}

#[derive(Serialize, serde::Deserialize)]
struct WarningValue {
    student_id: i32,
    warning_id: String,
    reason: String,
    severity: String,
    status: String,
    created_at: String,
}

#[derive(Serialize, serde::Deserialize)]
struct TeacherCommentValue {
    student_id: i32,
    class_id: i32,
    semester: String,
    kind: String,
    text: String,
    author: String,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize, serde::Deserialize)]
struct RemoteEventValue {
    event_id: String,
    class_key: String,
    student_number: String,
    assignment_id: String,
    subject: String,
    work_type: String,
    kind: String,
    score: Option<f64>,
    max_score: Option<f64>,
    author: String,
    teacher_name: String,
    occurred_at: String,
}

fn map_err<E: std::fmt::Display>(e: E) -> CoreError {
    CoreError::Storage(e.to_string())
}

fn int_err<E: std::fmt::Display>(e: E) -> CoreError {
    CoreError::Internal(format!("存储内部错误：{e}"))
}

/// 把 limit 夹到 `[1, MAX_PAGE_LIMIT]`（与 dto 的 `clamp_limit` 同口径）。
fn clamp_limit(limit: u32) -> u32 {
    if limit == 0 {
        1
    } else {
        limit.min(homework_ports::MAX_PAGE_LIMIT)
    }
}

/// 迁移内容的校验和（FNV-1a 64 → hex）。
///
/// 用途：两端跑同一份 SQL 文件，但**万一**某端编进来的字节不同（误改了
/// include_str! 指向），checksum 不同 → 立刻发现，而不是等到「同一份数据
/// 在两端算出不同预警」。
fn checksum_hex(sql: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in sql.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

/// 校验名字是我们管理的 keyspace 之一（挡住拼写错误，别静默建野 keyspace）。
fn check_keyspace(name: &str) -> CoreResult<()> {
    if ALL_KEYSPACES.contains(&name) {
        Ok(())
    } else {
        Err(CoreError::Internal(format!("未知 keyspace {name}")))
    }
}

/// fjall 后端（serial executor）。
pub struct FjallBackend {
    db: Arc<Mutex<Database>>,
    /// `open_in_memory()` 用的临时目录；drop 时删掉。
    /// fjall 没有内存后端（它是 LSM，必须落盘），所以「内存库」= 独立临时目录。
    tmp_dir: Option<PathBuf>,
}

impl FjallBackend {
    /// 打开（或创建）指定路径的库。
    pub fn open<P: AsRef<Path>>(path: P) -> CoreResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            // fjall 不会自动建父目录，缺了会直接报错
            std::fs::create_dir_all(parent)
                .map_err(|e| CoreError::Storage(format!("建库目录失败：{e}")))?;
        }
        let db = Database::builder(path)
            .open()
            .map_err(|e| CoreError::Storage(format!("打开库失败：{e}")))?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            tmp_dir: None,
        })
    }

    /// 「内存」库（测试用）：**独立临时目录 + drop 时删除**。
    ///
    /// ⚠️ fjall 无内存后端，且它会**锁目录**（同 LMDB），所以不能用固定路径
    /// 反复开关——每次必须一个独占的新目录，否则报 `Error::Locked`。
    pub fn open_in_memory() -> CoreResult<Self> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "homework-fjall-{}-{}",
            std::process::id(),
            id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| CoreError::Storage(format!("建临时库目录失败：{e}")))?;
        let db = Database::builder(&dir)
            .open()
            .map_err(|e| CoreError::Storage(format!("打开临时库失败：{e}")))?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            tmp_dir: Some(dir),
        })
    }

    /// 建 keyspace（幂等）。
    ///
    /// fjall 没有「执行 SQL 建表」的概念：`db.keyspace(name, ..)` 在不存在时
    /// 自动创建。这里把 8 张业务表 + `_meta` 全部打开一遍即建好，并把 schema
    /// 版本与各迁移文件校验和写进 `_meta`（供 schema_parity 守门）。
    pub fn migrate(&self) -> CoreResult<()> {
        let db = self.db()?;
        for name in ALL_KEYSPACES {
            db.keyspace(name, KeyspaceCreateOptions::default)
                .map_err(map_err)?;
        }
        let meta = db.keyspace(META, KeyspaceCreateOptions::default).map_err(map_err)?;
        meta.insert("schema_version", SCHEMA_VERSION)
            .map_err(map_err)?;
        for (n, sql) in MIGRATIONS {
            meta.insert(&*format!("migration:{n}"), &*checksum_hex(sql))
                .map_err(map_err)?;
        }
        db.persist(PersistMode::SyncAll).map_err(map_err)?;
        Ok(())
    }

    /// 列出库里所有已存在的 keyspace 名（迁移守门用）。
    ///
    /// ⚠️ **必须排序**：fjall 的 `list_keyspace_names()` 按内部登记顺序返回
    /// （实测 `["t2","t"]`，非字典序），而 redb 的 `list_tables()` 是有序的。
    /// 不排序会让 schema_parity 的比对在换引擎后莫名其妙地红。
    pub fn table_names(&self) -> CoreResult<Vec<String>> {
        let db = self.db()?;
        let mut names: Vec<String> = db
            .list_keyspace_names()
            .iter()
            .map(|n| n.to_string())
            .collect();
        names.sort();
        Ok(names)
    }

    /// 读 `_meta` keyspace 里的一个键值（迁移守门 / 校验和比对用）。
    ///
    /// `_meta` 存 `schema_version` 与各迁移文件校验和（`migration:<name>`），
    /// 替代 SQLite 的 `_sqlx_migrations` 跟踪表——移动端不共享桌面端的库文件，
    /// 所以不需要「桌面 sqlx 打开时不重跑」那种跨 driver 协调。
    pub fn meta_value(&self, key: &str) -> CoreResult<Option<String>> {
        let db = self.db()?;
        // 同 `ks_read`：未迁移时不能靠自动建表把「没迁移」伪装成「没这个键」。
        if !db.keyspace_exists(META) {
            return Err(CoreError::Storage(format!(
                "keyspace {META} 不存在（库尚未迁移？）"
            )));
        }
        let meta = db.keyspace(META, KeyspaceCreateOptions::default).map_err(map_err)?;
        Ok(meta.get(key).map_err(map_err)?.map(|v| String::from_utf8_lossy(&v).to_string()))
    }

    /// 同步落盘（关库前调一次，确保数据真正到磁盘）。
    pub fn persist(&self) -> CoreResult<()> {
        let db = self.db()?;
        db.persist(PersistMode::SyncAll).map_err(map_err)
    }

    fn db(&self) -> CoreResult<std::sync::MutexGuard<'_, Database>> {
        self.db
            .lock()
            .map_err(|_| CoreError::Internal("fjall 库锁已中毒（某次操作 panic 了）".into()))
    }
}

impl Drop for FjallBackend {
    fn drop(&mut self) {
        // ⚠️ 这里**故意不删**临时目录。
        // fjall 像 LMDB 一样对目录加锁 + 长期持有文件句柄，而 `Drop::drop` 的
        // 执行时机早于字段析构——此时 `self.db` 里的 Database 还活着，
        // 在 Windows 上 `remove_dir_all` 会撞上未释放的句柄而反复重试
        // （实测让一个本该毫秒级的单测拖到 10s，6 个测试并发时直接看似卡死）。
        //
        // 临时库落在 `%TEMP%\homework-fjall-<pid>-<n>`，由 OS 回收即可；
        // 真要立即清理，必须先把 Database 彻底 drop（refcount 归零）再删目录。
        let _ = &self.tmp_dir;
    }
}

/// fjall 实现 [`SnapshotRepository`]。
///
/// ⚠️ 每个方法的**行与排序**必须与桌面端 sqlx 版逐字一致
/// （`ORDER BY` 尤其）。排序不同 → 快照不同 → 判定输入不同 → 预警不同。
/// `tests/cross_driver_parity.rs` 用同一份库跑两个 driver 并逐字节比对输出。
pub struct FjallRepo {
    backend: Arc<FjallBackend>,
}

impl FjallRepo {
    pub fn new(backend: Arc<FjallBackend>) -> Self {
        Self { backend }
    }

    fn db(&self) -> CoreResult<std::sync::MutexGuard<'_, Database>> {
        self.backend.db()
    }

    /// 打开（或建）一个 keyspace 句柄 —— **写路径**用。
    ///
    /// fjall 的 `db.keyspace()` 不存在时会自动创建，这与旧 redb 写事务
    /// `open_table` 自动建表的语义一致，所以写路径保持自动创建。
    fn ks(&self, name: &str) -> CoreResult<Keyspace> {
        check_keyspace(name)?;
        let db = self.db()?;
        db.keyspace(name, KeyspaceCreateOptions::default).map_err(map_err)
    }

    /// 打开一个**必须已存在**的 keyspace —— **读路径**用。
    ///
    /// ⚠️ 读路径绝不能用 `ks()`：fjall 自动建表会把「库未迁移」悄悄变成
    /// 「查不到」（`get` 返回 `Ok(None)`），丢掉提示词 §6 要求的稳定错误码
    /// （`test_missing_table_gives_typed_error_not_panic` 就是守这个的）。
    /// 旧 redb 读事务 `open_table` 缺表即报错，这里显式对齐。
    fn ks_read(&self, name: &str) -> CoreResult<Keyspace> {
        check_keyspace(name)?;
        let db = self.db()?;
        if !db.keyspace_exists(name) {
            return Err(CoreError::Storage(format!(
                "keyspace {name} 不存在（库尚未迁移？）"
            )));
        }
        db.keyspace(name, KeyspaceCreateOptions::default).map_err(map_err)
    }

    /// 读一张 keyspace 全部 `(key, value_json)`，**按字典序**（= redb 原行为）。
    fn scan_json(&self, table: &str) -> CoreResult<Vec<(String, String)>> {
        let ks = self.ks_read(table)?;
        let mut out = Vec::new();
        for g in ks.range::<&str, _>(..) {
            let kv = g.into_inner().map_err(map_err)?;
            out.push((
                String::from_utf8_lossy(&kv.0).to_string(),
                String::from_utf8_lossy(&kv.1).to_string(),
            ));
        }
        Ok(out)
    }

    /// 读单键的 value_json（不存在返回 None；**表本身不存在则报 Storage 错**）。
    fn get_json(&self, table: &str, key: &str) -> CoreResult<Option<String>> {
        let ks = self.ks_read(table)?;
        Ok(ks
            .get(key)
            .map_err(map_err)?
            .map(|v| String::from_utf8_lossy(&v).to_string()))
    }

    /// 通用写入原语（播种/测试用）：值走 JSON 序列化。
    fn put_value<V: Serialize>(&self, table: &str, key: &str, v: &V) -> CoreResult<()> {
        let json = serde_json::to_string(v).map_err(int_err)?;
        let ks = self.ks(table)?;
        ks.insert(key, json.as_str()).map_err(map_err)?;
        Ok(())
    }

    /// 通用写入原语（原始字符串值，**不走 JSON 序列化**）。
    ///
    /// 二级索引表（`students_by_class` / `assignments_by_class`）的值就是裸的
    /// 学号 / 作业 id 字符串，读取方拿它当 `students` 表的键直接查。若走
    /// `put_value`，`serde_json::to_string(&String)` 会把值套成 `"1"`（带引号），
    /// 读回后当键去查 `students` 就查不到（键变成 `"1"` 而非 `1`），导致
    /// `students()` 返回空。这里存裸串，round-trip 才正确。
    fn put_value_raw(&self, table: &str, key: &str, raw: &str) -> CoreResult<()> {
        let ks = self.ks(table)?;
        ks.insert(key, raw).map_err(map_err)?;
        Ok(())
    }

    /// 某生在本班的预警最高档（High/Medium/Low），无则 None。
    ///
    /// 对应 SQL `MAX(CASE severity WHEN 'High' THEN 3 WHEN 'Medium' THEN 2
    /// WHEN 'Low' THEN 1 ELSE 0 END)`。
    fn top_severity_for(&self, student_id: i32) -> CoreResult<Option<String>> {
        let warns = self.scan_json(LOCAL_WARNINGS)?;
        let mut best = 0i32;
        for (_, v) in warns {
            let wv: WarningValue = match serde_json::from_str(&v) {
                Ok(x) => x,
                Err(_) => continue,
            };
            if wv.student_id != student_id {
                continue;
            }
            let r = match wv.severity.as_str() {
                "High" => 3,
                "Medium" => 2,
                "Low" => 1,
                _ => 0,
            };
            if r > best {
                best = r;
            }
        }
        Ok(match best {
            3 => Some("High".into()),
            2 => Some("Medium".into()),
            1 => Some("Low".into()),
            _ => None,
        })
    }

    // ─────────────────── 播种原语（测试 / 诊断用） ───────────────────
    // 与旧 `exec_raw` 同角色：双端一致测试往库里塞**同一份**数据。
    // 这里不走 SQL，而是直接写 keyspace（键/值用上面定义的结构）。

    pub fn seed_user(&self, id: i32, username: &str, pwd: &str, name: &str) -> CoreResult<()> {
        self.put_value(
            USERS,
            &id.to_string(),
            &UserValue {
                id,
                username: username.into(),
                password_hash: pwd.into(),
                display_name: name.into(),
            },
        )
    }

    pub fn seed_class(&self, id: i32, teacher_id: i32, name: &str, class_uid: &str) -> CoreResult<()> {
        self.put_value(
            CLASSES,
            &id.to_string(),
            &ClassValue {
                id,
                teacher_id,
                name: name.into(),
                class_uid: class_uid.into(),
                semester: String::new(),
            },
        )
    }

    pub fn seed_student(&self, id: i32, class_id: i32, num: &str, name: &str) -> CoreResult<()> {
        self.put_value(
            STUDENTS,
            &id.to_string(),
            &StudentValue {
                id,
                class_id,
                student_number: num.into(),
                name: name.into(),
            },
        )?;
        self.put_value_raw(
            STUDENTS_BY_CLASS,
            &format!("{class_id}:{num}"),
            &id.to_string(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn seed_assignment(
        &self,
        id: i32,
        class_id: i32,
        date: &str,
        subject: &str,
        title: &str,
        exam_type: &str,
    ) -> CoreResult<()> {
        self.put_value(
            ASSIGNMENTS,
            &id.to_string(),
            &AssignmentValue {
                id,
                class_id,
                date: date.into(),
                subject: subject.into(),
                title: title.into(),
                exam_type: exam_type.into(),
            },
        )?;
        self.put_value_raw(
            ASSIGNMENTS_BY_CLASS,
            &format!("{class_id}:{date}:{id:010}"),
            &id.to_string(),
        )
    }

    pub fn seed_submission(
        &self,
        assignment_id: i32,
        student_id: i32,
        status: &str,
        score: Option<&str>,
    ) -> CoreResult<()> {
        // 默认「无需订正」，保留原 4 参签名（其他测试/绑定层直读测试都靠它）。
        self.seed_submission_full(assignment_id, student_id, status, score, "无需订正")
    }

    /// 完整版：可指定订正状态（覆盖 `pending` / `二次订正` 计数的测试用）。
    #[allow(clippy::too_many_arguments)]
    pub fn seed_submission_full(
        &self,
        assignment_id: i32,
        student_id: i32,
        status: &str,
        score: Option<&str>,
        correction: &str,
    ) -> CoreResult<()> {
        self.put_value(
            SUBMISSIONS,
            &format!("{assignment_id}:{student_id}"),
            &SubmissionValue {
                assignment_id,
                student_id,
                status: status.into(),
                score: score.map(String::from),
                correction_status: correction.into(),
                wrong_questions: None,
                grade_level: None,
                hub_synced: false,
            },
        )
    }

    pub fn seed_warning(
        &self,
        student_id: i32,
        warning_id: &str,
        reason: &str,
        severity: &str,
        status: &str,
    ) -> CoreResult<()> {
        self.put_value(
            LOCAL_WARNINGS,
            warning_id,
            &WarningValue {
                student_id,
                warning_id: warning_id.into(),
                reason: reason.into(),
                severity: severity.into(),
                status: status.into(),
                created_at: chrono::Utc::now().to_rfc3339(),
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn seed_remote_event(
        &self,
        event_id: &str,
        class_key: &str,
        student_number: &str,
        assignment_id: &str,
        subject: &str,
        work_type: &str,
        kind: &str,
        score: Option<f64>,
        max_score: Option<f64>,
        author: &str,
        teacher_name: &str,
        occurred_at: &str,
    ) -> CoreResult<()> {
        self.put_value(
            P2P_REMOTE_EVENTS,
            event_id,
            &RemoteEventValue {
                event_id: event_id.into(),
                class_key: class_key.into(),
                student_number: student_number.into(),
                assignment_id: assignment_id.into(),
                subject: subject.into(),
                work_type: work_type.into(),
                kind: kind.into(),
                score,
                max_score,
                author: author.into(),
                teacher_name: teacher_name.into(),
                occurred_at: occurred_at.into(),
            },
        )
    }

    /// 诊断/测试用：读某生某学期的评语文本（None = 未写或已清空）。
    ///
    /// 与 `seed_*` 同角色——仅供双端一致测试与诊断读回，不属于端口层契约
    /// （应用层读评语走 Core 门面的对应方法）。
    pub fn read_teacher_comment(
        &self,
        student_id: i32,
        semester: &str,
    ) -> CoreResult<Option<String>> {
        let key = format!("{student_id}:{semester}");
        match self.get_json(TEACHER_COMMENTS, &key)? {
            Some(v) => {
                let tv: TeacherCommentValue = serde_json::from_str(&v).map_err(int_err)?;
                Ok(Some(tv.text))
            }
            None => Ok(None),
        }
    }
}

#[async_trait::async_trait]
impl SnapshotRepository for FjallRepo {
    async fn class(&self, class_id: i32) -> CoreResult<Option<ClassRow>> {
        match self.get_json(CLASSES, &class_id.to_string())? {
            Some(v) => {
                let c: ClassValue = serde_json::from_str(&v).map_err(int_err)?;
                Ok(Some(ClassRow {
                    id: c.id,
                    name: c.name,
                    class_uid: c.class_uid,
                }))
            }
            None => Ok(None),
        }
    }

    async fn students(&self, class_id: i32) -> CoreResult<Vec<StudentRow>> {
        let prefix = format!("{class_id}:");
        let idx = self.scan_json(STUDENTS_BY_CLASS)?;
        let mut out = Vec::new();
        for (k, idv) in idx {
            // 二级索引键序 = 学号二进制序，天然对应 SQL `ORDER BY student_number`
            if !k.starts_with(&prefix) {
                continue;
            }
            if let Some(sv) = self.get_json(STUDENTS, &idv)? {
                let s: StudentValue = serde_json::from_str(&sv).map_err(int_err)?;
                out.push(StudentRow {
                    id: s.id,
                    class_id: s.class_id,
                    student_number: s.student_number,
                    name: s.name,
                });
            }
        }
        Ok(out)
    }

    async fn subject_raws(&self, class_id: i32) -> CoreResult<Vec<String>> {
        // 按 keyspace 字典序扫描（deterministic），保留首次出现顺序 —— 与旧 redb
        // 版 `SELECT DISTINCT subject` 在 rowid 序下的表现一致。
        let rows = self.scan_json(ASSIGNMENTS)?;
        let mut out = Vec::new();
        for (_, v) in rows {
            let a: AssignmentValue = serde_json::from_str(&v).map_err(int_err)?;
            if a.class_id == class_id && !out.contains(&a.subject) {
                out.push(a.subject);
            }
        }
        Ok(out)
    }

    async fn class_id_of(&self, student_id: i32) -> CoreResult<i32> {
        match self.get_json(STUDENTS, &student_id.to_string())? {
            Some(v) => {
                let s: StudentValue = serde_json::from_str(&v).map_err(int_err)?;
                Ok(s.class_id)
            }
            None => Ok(-1),
        }
    }

    async fn local_submissions(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> CoreResult<Vec<SubmissionRow>> {
        let subs = self.scan_json(SUBMISSIONS)?;
        let assigns = self.scan_json(ASSIGNMENTS)?;
        let amap: HashMap<i32, AssignmentValue> = assigns
            .into_iter()
            .filter_map(|(_, v)| {
                let a: AssignmentValue = serde_json::from_str(&v).ok()?;
                Some((a.id, a))
            })
            .collect();
        let mut rows = Vec::new();
        for (_, v) in subs {
            let s: SubmissionValue = serde_json::from_str(&v).map_err(int_err)?;
            if s.student_id != student_id {
                continue;
            }
            let a = match amap.get(&s.assignment_id) {
                Some(a) => a,
                None => continue,
            };
            if a.class_id != class_id {
                continue;
            }
            rows.push((
                a.date.clone(),
                a.id,
                SubmissionRow {
                    date: a.date.clone(),
                    title: a.title.clone(),
                    exam_type: a.exam_type.clone(),
                    subject: a.subject.clone(),
                    status: s.status.clone(),
                    score: s.score.clone(),
                },
            ));
        }
        // `ORDER BY a.date ASC, a.id ASC`（日期串字典序 = 时间序；id 数值序）
        rows.sort_by(|a, b| (a.0.as_str(), a.1).cmp(&(b.0.as_str(), b.1)));
        Ok(rows.into_iter().map(|(_, _, r)| r).collect())
    }

    async fn remote_events(
        &self,
        class_key: &str,
        student_number: &str,
        exclude_author: &str,
    ) -> CoreResult<Vec<RemoteEventRow>> {
        let rows = self.scan_json(P2P_REMOTE_EVENTS)?;
        let mut out = Vec::new();
        for (_, v) in rows {
            let e: RemoteEventValue = serde_json::from_str(&v).map_err(int_err)?;
            if e.class_key != class_key
                || e.student_number != student_number
                || e.author == exclude_author
            {
                continue;
            }
            out.push(RemoteEventRow {
                assignment_key: e.assignment_id.clone(),
                subject: e.subject,
                work_type: e.work_type,
                kind: e.kind,
                score: e.score,
                max_score: e.max_score,
                occurred_at: e.occurred_at,
                author: e.author,
            });
        }
        // `ORDER BY occurred_at ASC`
        out.sort_by(|a, b| a.occurred_at.cmp(&b.occurred_at));
        Ok(out)
    }

    async fn upsert_warning(&self, w: &WarningWrite) -> CoreResult<()> {
        let ks = self.ks(LOCAL_WARNINGS)?;
        ks.insert(
            w.warning_id.as_str(),
            serde_json::to_string(&WarningValue {
                student_id: w.student_id,
                warning_id: w.warning_id.clone(),
                reason: w.reason.clone(),
                severity: w.severity.clone(),
                status: w.status.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .map_err(int_err)?,
        )
        .map_err(map_err)
    }

    async fn acknowledge_warning(&self, warning_id: &str) -> CoreResult<()> {
        let ks = self.ks(LOCAL_WARNINGS)?;
        // 读-改-写整体在 serial executor 的锁内（见文件头「并发模型」注释）
        let current: Option<WarningValue> = match ks.get(warning_id).map_err(map_err)? {
            Some(v) => Some(
                serde_json::from_str(std::str::from_utf8(&v).map_err(int_err)?).map_err(int_err)?,
            ),
            None => None,
        };
        if let Some(mut wv) = current {
            // 只翻 Open → Acknowledged（留痕，圆点变绿但不删行）
            if wv.status == "Open" {
                wv.status = "Acknowledged".into();
                ks.insert(
                    warning_id,
                    serde_json::to_string(&wv).map_err(int_err)?,
                )
                .map_err(map_err)?;
            }
        }
        Ok(())
    }

    async fn query_warning_page(
        &self,
        class_id: i32,
        after: Option<AlertCursor>,
        limit: u32,
    ) -> CoreResult<AlertPage> {
        use homework_ports::dto::AlertPage;

        // 先换出班级学生 id 集合（预警按 student_id 归属）
        let roster = self.students(class_id).await?;
        let ids: Vec<i32> = roster.iter().map(|s| s.id).collect();
        if ids.is_empty() {
            return Ok(AlertPage {
                items: vec![],
                next: None,
                count: 0,
            });
        }
        let number_of = |id: i32| -> String {
            roster
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.student_number.clone())
                .unwrap_or_default()
        };
        let name_of = |id: i32| -> String {
            roster
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.name.clone())
                .unwrap_or_default()
        };

        let cap = clamp_limit(limit) as usize;
        let warns = self.scan_json(LOCAL_WARNINGS)?;
        let mut out: Vec<AlertDto> = Vec::new();
        for (_, v) in warns {
            let wv: WarningValue = serde_json::from_str(&v).map_err(int_err)?;
            if !ids.contains(&wv.student_id) {
                continue;
            }
            // 游标过滤：`(student_id, warning_id)` 严格大于 `(after.*)` 才保留
            if let Some(a) = &after {
                if (wv.student_id, wv.warning_id.as_str())
                    <= (a.after_student_id, a.after_warning_id.as_str())
                {
                    continue;
                }
            }
            out.push(AlertDto {
                student_id: wv.student_id,
                student_number: number_of(wv.student_id),
                student_name: name_of(wv.student_id),
                warning_id: wv.warning_id.clone(),
                reason: wv.reason.clone(),
                // 强类型枚举：库里的字面量解析失败就报错，**不静默降级**
                severity: DtoSeverity::parse(&wv.severity)?,
                status: AlertStatus::parse(&wv.status)?,
                created_at: wv.created_at.clone(),
                // ⚠️ 这两列本地表没有（历史表结构如此），返回空串而不是编造
                exam_type: String::new(),
                subject: String::new(),
            });
        }
        // `ORDER BY student_id ASC, warning_id ASC`
        out.sort_by(|a, b| {
            (a.student_id, a.warning_id.as_str())
                .cmp(&(b.student_id, b.warning_id.as_str()))
        });
        // AlertPage::build 负责 over-fetch-by-one 与 next 游标
        Ok(AlertPage::build(out, cap as u32))
    }

    async fn class_overview(&self, class_id: i32, today: String) -> CoreResult<ClassOverview> {
        let students = self.students(class_id).await?;
        let total = students.len() as i32;
        let roster_ids: std::collections::HashSet<i32> =
            students.iter().map(|s| s.id).collect();

        let assigns = self.scan_json(ASSIGNMENTS)?;
        let class_assigns: Vec<AssignmentValue> = assigns
            .into_iter()
            .filter_map(|(_, v)| {
                let a: AssignmentValue = serde_json::from_str(&v).ok()?;
                if a.class_id == class_id {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        let today_ids: std::collections::HashSet<i32> =
            class_assigns.iter().filter(|a| a.date == today).map(|a| a.id).collect();
        let class_ids: std::collections::HashSet<i32> =
            class_assigns.iter().map(|a| a.id).collect();
        let today_assignments = today_ids.len() as i32;

        let subs = self.scan_json(SUBMISSIONS)?;
        let mut today_submitted = 0i32;
        let mut today_missing = 0i32;
        let mut pending_correction = 0i32;
        let mut re_correction = 0i32;
        for (_, v) in &subs {
            let s: SubmissionValue = match serde_json::from_str(v) {
                Ok(x) => x,
                Err(_) => continue,
            };
            if !class_ids.contains(&s.assignment_id) {
                continue;
            }
            match s.correction_status.as_str() {
                "待订正" => pending_correction += 1,
                "二次订正" => re_correction += 1,
                _ => {}
            }
            if today_ids.contains(&s.assignment_id) {
                match s.status.as_str() {
                    "已交" | "补交" => today_submitted += 1,
                    "未交" => today_missing += 1,
                    _ => {}
                }
            }
        }

        let warns = self.scan_json(LOCAL_WARNINGS)?;
        let mut urgent_alerts = 0i32;
        let mut warn_alerts = 0i32;
        let mut watch_alerts = 0i32;
        for (_, v) in &warns {
            let wv: WarningValue = match serde_json::from_str(v) {
                Ok(x) => x,
                Err(_) => continue,
            };
            if !roster_ids.contains(&wv.student_id) || wv.status != "Open" {
                continue;
            }
            match wv.severity.as_str() {
                "High" => urgent_alerts += 1,
                "Medium" => warn_alerts += 1,
                "Low" => watch_alerts += 1,
                _ => {}
            }
        }

        let class_name = self
            .class(class_id)
            .await?
            .map(|c| c.name)
            .unwrap_or_default();

        Ok(ClassOverview {
            class_name,
            total_students: total,
            today_assignments,
            today_submitted,
            today_missing,
            pending_correction,
            re_correction,
            urgent_alerts,
            warn_alerts,
            watch_alerts,
        })
    }

    async fn assignment_page(
        &self,
        class_id: i32,
        after: Option<AssignmentCursor>,
        limit: u32,
    ) -> CoreResult<AssignmentPage> {
        let total = self.students(class_id).await?.len() as i32;

        let assigns = self.scan_json(ASSIGNMENTS)?;
        let mut class_assigns: Vec<AssignmentValue> = assigns
            .into_iter()
            .filter_map(|(_, v)| {
                let a: AssignmentValue = serde_json::from_str(&v).ok()?;
                if a.class_id == class_id {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        // `ORDER BY date DESC, id DESC`
        class_assigns.sort_by(|a, b| {
            (b.date.as_str(), b.id).cmp(&(a.date.as_str(), a.id))
        });

        let subs = self.scan_json(SUBMISSIONS)?;
        let mut sub_by_aid: HashMap<i32, Vec<SubmissionValue>> = HashMap::new();
        for (_, v) in subs {
            if let Ok(s) = serde_json::from_str::<SubmissionValue>(&v) {
                sub_by_aid.entry(s.assignment_id).or_default().push(s);
            }
        }

        let mut summaries = Vec::new();
        for a in &class_assigns {
            let mut submitted = 0i32;
            let mut exempt = 0i32;
            let mut corr_done = 0i32;
            let mut corr_pending = 0i32;
            let mut corr_re = 0i32;
            let mut needs = 0i32;
            if let Some(list) = sub_by_aid.get(&a.id) {
                for s in list {
                    match s.status.as_str() {
                        "已交" | "补交" => submitted += 1,
                        "免做" => exempt += 1,
                        _ => {}
                    }
                    match s.correction_status.as_str() {
                        "已订正" => corr_done += 1,
                        "待订正" => corr_pending += 1,
                        "二次订正" => corr_re += 1,
                        _ => {}
                    }
                    if s.correction_status != "无需订正" {
                        needs += 1;
                    }
                }
            }
            // 未交 = 总数 - 已交 - 免做（没建提交行的学生也算未交）
            let missing = (total - submitted - exempt).max(0);
            summaries.push(AssignmentSummary {
                id: a.id,
                date: a.date.clone(),
                title: a.title.clone(),
                subject: a.subject.clone(),
                exam_type: a.exam_type.clone(),
                total_students: total,
                submitted_count: submitted,
                missing_count: missing,
                correction_done: corr_done,
                correction_pending: corr_pending,
                correction_re: corr_re,
                needs_correction: needs,
            });
        }
        // AssignmentPage::build 负责游标过滤 + over-fetch-by-one
        Ok(AssignmentPage::build(summaries, limit, after))
    }

    async fn assignment_submissions(
        &self,
        class_id: i32,
        assignment_id: i32,
    ) -> CoreResult<Vec<SubmissionDetail>> {
        let subs = self.scan_json(SUBMISSIONS)?;
        let students = self.scan_json(STUDENTS)?;
        let smap: HashMap<i32, StudentValue> = students
            .into_iter()
            .filter_map(|(_, v)| {
                let s: StudentValue = serde_json::from_str(&v).ok()?;
                Some((s.id, s))
            })
            .collect();
        let mut out = Vec::new();
        for (_, v) in subs {
            let s: SubmissionValue = match serde_json::from_str(&v) {
                Ok(x) => x,
                Err(_) => continue,
            };
            if s.assignment_id != assignment_id {
                continue;
            }
            let st = match smap.get(&s.student_id) {
                Some(st) => st,
                None => continue,
            };
            if st.class_id != class_id {
                continue;
            }
            let top_severity = self.top_severity_for(s.student_id)?;
            out.push(SubmissionDetail {
                student_id: s.student_id,
                student_number: st.student_number.clone(),
                student_name: st.name.clone(),
                status: s.status.clone(),
                score: s.score.clone(),
                correction_status: s.correction_status.clone(),
                top_severity,
            });
        }
        // `ORDER BY st.student_number`（二进制序）
        out.sort_by(|a, b| a.student_number.cmp(&b.student_number));
        Ok(out)
    }

    async fn student_history(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> CoreResult<StudentHistory> {
        let st = match self.get_json(STUDENTS, &student_id.to_string())? {
            Some(v) => serde_json::from_str::<StudentValue>(&v).map_err(int_err)?,
            None => {
                return Ok(StudentHistory {
                    student_id,
                    student_number: String::new(),
                    student_name: String::new(),
                    top_severity: None,
                    total_assignments: 0,
                    submitted_count: 0,
                    correction_done: 0,
                    correction_total: 0,
                    records: vec![],
                });
            }
        };
        let top_severity = self.top_severity_for(student_id)?;

        let subs = self.scan_json(SUBMISSIONS)?;
        let assigns = self.scan_json(ASSIGNMENTS)?;
        let amap: HashMap<i32, AssignmentValue> = assigns
            .into_iter()
            .filter_map(|(_, v)| {
                let a: AssignmentValue = serde_json::from_str(&v).ok()?;
                Some((a.id, a))
            })
            .collect();

        let mut rows = Vec::new();
        let mut submitted = 0i32;
        let mut correction_done = 0i32;
        let mut correction_total = 0i32;
        for (_, v) in subs {
            let s: SubmissionValue = match serde_json::from_str(&v) {
                Ok(x) => x,
                Err(_) => continue,
            };
            if s.student_id != student_id {
                continue;
            }
            let a = match amap.get(&s.assignment_id) {
                Some(a) => a,
                None => continue,
            };
            if a.class_id != class_id {
                continue;
            }
            if matches!(s.status.as_str(), "已交" | "补交") {
                submitted += 1;
            }
            if s.correction_status == "已订正" {
                correction_done += 1;
            }
            if s.correction_status != "无需订正" {
                correction_total += 1;
            }
            rows.push((
                a.date.clone(),
                a.id,
                StudentRecord {
                    assignment_id: a.id,
                    date: a.date.clone(),
                    title: a.title.clone(),
                    subject: a.subject.clone(),
                    status: s.status.clone(),
                    score: s.score.clone(),
                    correction_status: s.correction_status.clone(),
                },
            ));
        }
        // `ORDER BY a.date DESC, a.id DESC`
        rows.sort_by(|a, b| (b.0.as_str(), b.1).cmp(&(a.0.as_str(), a.1)));
        let records: Vec<StudentRecord> = rows.into_iter().map(|(_, _, r)| r).collect();

        Ok(StudentHistory {
            student_id,
            student_number: st.student_number,
            student_name: st.name,
            top_severity,
            total_assignments: records.len() as i32,
            submitted_count: submitted,
            correction_done,
            correction_total,
            records,
        })
    }

    async fn insert_assignment(&self, a: &AssignmentWrite) -> CoreResult<i32> {
        // 自增 id = max(现有) + 1（fjall 无 autoincrement，移动端量小可接受）。
        // ⚠️ 「读 max → +1 → 写」必须原子：整段都在 serial executor 的锁内，
        // 且两张 keyspace（主表 + 二级索引）用同一个 WriteBatch 提交。
        let db = self.db()?;
        let ks_main = db.keyspace(ASSIGNMENTS, KeyspaceCreateOptions::default).map_err(map_err)?;
        let ks_idx = db
            .keyspace(ASSIGNMENTS_BY_CLASS, KeyspaceCreateOptions::default)
            .map_err(map_err)?;

        let mut ids: Vec<i32> = Vec::new();
        for g in ks_main.range::<&str, _>(..) {
            let kv = g.into_inner().map_err(map_err)?;
            if let Ok(id) = std::str::from_utf8(&kv.0)
                .map_err(int_err)?
                .parse::<i32>()
            {
                ids.push(id);
            }
        }
        let new_id = ids.into_iter().max().unwrap_or(0) + 1;
        let av = AssignmentValue {
            id: new_id,
            class_id: a.class_id,
            date: a.date.clone(),
            subject: a.subject.clone(),
            title: a.title.clone(),
            exam_type: a.exam_type.clone(),
        };

        let mut batch = db.batch();
        batch.insert(
            &ks_main,
            new_id.to_string(),
            serde_json::to_string(&av).map_err(int_err)?,
        );
        batch.insert(
            &ks_idx,
            format!("{0}:{1}:{2:010}", a.class_id, a.date, new_id),
            new_id.to_string(),
        );
        batch.commit().map_err(map_err)?;
        Ok(new_id)
    }

    async fn write_teacher_comment(&self, c: &TeacherCommentWrite) -> CoreResult<()> {
        let ks = self.ks(TEACHER_COMMENTS)?;
        let key = format!("{}:{}", c.student_id, c.semester);
        if c.text.is_empty() {
            // 清空 = 删整行（读时自然落回 None）。唯一键 (student_id, semester)
            // 不含 class_id —— 学生换班后评语跟着走。
            ks.remove(key.as_str()).map_err(map_err)?;
        } else {
            let tv = TeacherCommentValue {
                student_id: c.student_id,
                class_id: c.class_id,
                semester: c.semester.clone(),
                kind: "teacher".into(),
                text: c.text.clone(),
                author: c.author.clone(),
                created_at: c.now.clone(),
                updated_at: c.now.clone(),
            };
            ks.insert(key.as_str(), serde_json::to_string(&tv).map_err(int_err)?)
                .map_err(map_err)?;
        }
        Ok(())
    }

    /// 新建班级（首启用）。
    ///
    /// ⚠️ `teacher_id` **不来自参数**（提示词 §6）——单机单老师，取 `users` 表
    /// 第一个账号；库里还没有账号就先建一个本地默认老师。
    async fn add_class(&self, name: &str) -> CoreResult<i32> {
        // 1) 定班级归属：第一个账号，没有则建本地默认老师
        let teacher_id = match self.scan_json(USERS)?.into_iter().next() {
            Some((_, v)) => {
                let u: UserValue = serde_json::from_str(&v).map_err(int_err)?;
                u.id
            }
            None => {
                self.put_value(
                    USERS,
                    "1",
                    &UserValue {
                        id: 1,
                        username: "local-teacher".into(),
                        // 占位：单机无登录，密码哈希留空
                        password_hash: String::new(),
                        display_name: "本机教师".into(),
                    },
                )?;
                1
            }
        };

        // 2) 自增 class_id = max(现有) + 1（与 insert_assignment 同口径）
        let db = self.db()?;
        let ks = db
            .keyspace(CLASSES, KeyspaceCreateOptions::default)
            .map_err(map_err)?;
        let mut ids: Vec<i32> = Vec::new();
        for g in ks.range::<&str, _>(..) {
            let kv = g.into_inner().map_err(map_err)?;
            if let Ok(id) = std::str::from_utf8(&kv.0)
                .map_err(int_err)?
                .parse::<i32>()
            {
                ids.push(id);
            }
        }
        let new_id = ids.into_iter().max().unwrap_or(0) + 1;

        ks.insert(
            new_id.to_string(),
            serde_json::to_string(&ClassValue {
                id: new_id,
                teacher_id,
                name: name.to_string(),
                class_uid: String::new(),
                semester: String::new(),
            })
            .map_err(int_err)?,
        )
        .map_err(map_err)?;
        Ok(new_id)
    }

    /// 批量导入学生（学号, 姓名），返回导入条数。
    ///
    /// 班内学号唯一：撞了报 [`CoreError::Conflict`]，**不静默跳过**
    /// （静默会让老师以为导全了，实际少人 → 概览数字对不上）。
    async fn import_students(
        &self,
        class_id: i32,
        students: &[(String, String)],
    ) -> CoreResult<usize> {
        if students.is_empty() {
            return Ok(0);
        }
        let db = self.db()?;
        let ks = db
            .keyspace(STUDENTS, KeyspaceCreateOptions::default)
            .map_err(map_err)?;
        let ks_idx = db
            .keyspace(STUDENTS_BY_CLASS, KeyspaceCreateOptions::default)
            .map_err(map_err)?;

        // 1) 查重：既查库（已导入过的），也查本批次内部（同一批里有两个相同学号）
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (num, _) in students {
            if !seen.insert(num.clone()) {
                return Err(CoreError::Conflict(format!("学号 {num} 在导入名单里重复")));
            }
            let key = format!("{class_id}:{num}");
            if ks_idx.get(key.as_str()).map_err(map_err)?.is_some() {
                return Err(CoreError::Conflict(format!("学号 {num} 在本班已存在")));
            }
        }

        // 2) 自增 student_id = max(现有) + 1
        let mut ids: Vec<i32> = Vec::new();
        for g in ks.range::<&str, _>(..) {
            let kv = g.into_inner().map_err(map_err)?;
            if let Ok(id) = std::str::from_utf8(&kv.0)
                .map_err(int_err)?
                .parse::<i32>()
            {
                ids.push(id);
            }
        }
        let start_id = ids.into_iter().max().unwrap_or(0) + 1;

        // 3) 主表 + 二级索引用同一个 WriteBatch，保证原子
        // （id 从 max+1 起连续分配，用 enumerate 而不是手维护计数器——
        //  后者会被 clippy 的 explicit_counter_loop 拦下）
        let mut batch = db.batch();
        for (i, (num, name)) in students.iter().enumerate() {
            let id = start_id + i as i32;
            batch.insert(
                &ks,
                id.to_string(),
                serde_json::to_string(&StudentValue {
                    id,
                    class_id,
                    student_number: num.clone(),
                    name: name.clone(),
                })
                .map_err(int_err)?,
            );
            batch.insert(&ks_idx, format!("{class_id}:{num}"), id.to_string());
        }
        batch.commit().map_err(map_err)?;
        Ok(students.len())
    }

    async fn ensure_student_in_class(
        &self,
        student_id: i32,
        class_id: i32,
    ) -> CoreResult<()> {
        match self.get_json(STUDENTS, &student_id.to_string())? {
            Some(v) => {
                let s: StudentValue = serde_json::from_str(&v).map_err(int_err)?;
                if s.class_id == class_id {
                    Ok(())
                } else {
                    // ⚠️ 错误信息**不含**任何归属细节（提示词 §6）
                    Err(CoreError::Forbidden(format!(
                        "该学生不属于当前班级（student_id={student_id}）"
                    )))
                }
            }
            None => Err(CoreError::Forbidden(format!(
                "该学生不属于当前班级（student_id={student_id}）"
            ))),
        }
    }

    async fn save_submissions_bulk(
        &self,
        _class_id: i32,
        deltas: &[SubmissionDelta],
    ) -> CoreResult<()> {
        if deltas.is_empty() {
            return Ok(());
        }
        let db = self.db()?;
        let ks = db.keyspace(SUBMISSIONS, KeyspaceCreateOptions::default).map_err(map_err)?;
        let mut batch = db.batch();
        for (student_id, assignment_id, cell_deltas) in merge_deltas(deltas) {
            let key = format!("{assignment_id}:{student_id}");
            // 循环体严格照 SnapshotRepository 里那段伪代码的形状 —— 两端约定口径
            let cur: ExistingSubmission = match ks.get(key.as_str()).map_err(map_err)? {
                Some(v) => {
                    let sv: SubmissionValue =
                        serde_json::from_str(std::str::from_utf8(&v).map_err(int_err)?)
                            .map_err(int_err)?;
                    ExistingSubmission {
                        status: sv.status,
                        score: sv.score,
                        correction_status: sv.correction_status,
                        wrong_questions: sv.wrong_questions,
                        grade_level: sv.grade_level,
                    }
                }
                None => default_submission(),
            };
            let next = cell_deltas.iter().fold(cur, |acc, d| acc.apply_delta(d));
            // ⚠️ 全字段覆盖（与桌面端 upsert_one 逐字一致；hub_synced 置 FALSE）
            let sv = SubmissionValue {
                assignment_id,
                student_id,
                status: next.status,
                score: next.score,
                correction_status: next.correction_status,
                wrong_questions: next.wrong_questions,
                grade_level: next.grade_level,
                hub_synced: false,
            };
            batch.insert(&ks, key, serde_json::to_string(&sv).map_err(int_err)?);
        }
        batch.commit().map_err(map_err)
    }
}

#[cfg(test)]
mod read_tests {
    use super::*;
    use homework_ports::snapshot::SnapshotRepository;

    /// 种一份小数据，覆盖：两名学生、两次作业（其中一次是「今天」）、
    /// 四种状态/订正组合、一条 High 预警。专治「计数算错」。
    fn seed() -> FjallRepo {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        repo.seed_user(1, "t", "x", "t").unwrap();
        repo.seed_class(1, 1, "初三(2)班", "").unwrap();
        repo.seed_student(1, 1, "20260101", "张三").unwrap();
        repo.seed_student(2, 1, "20260102", "李四").unwrap();
        repo.seed_assignment(1, 1, "2026-10-06", "数学", "数学单元测试", "quiz").unwrap();
        repo.seed_assignment(2, 1, "2026-10-05", "语文", "语文练习", "homework").unwrap();
        repo.seed_submission_full(1, 1, "已交", Some("92"), "已订正").unwrap();
        repo.seed_submission_full(1, 2, "未交", None, "待订正").unwrap();
        repo.seed_submission_full(2, 1, "已交", Some("88"), "无需订正").unwrap();
        repo.seed_submission_full(2, 2, "补交", Some("85"), "二次订正").unwrap();
        repo.seed_warning(2, "w1", "缺交", "High", "Open").unwrap();
        repo
    }

    /// §8 生命线：迭代顺序必须**严格字典序**（含 "1" < "10" < "2" 陷阱）。
    /// 换存储引擎时先跑这个，顺序变了就别谈对拍了。
    #[test]
    fn keyspace_iteration_is_lexicographic() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        repo.seed_user(2, "b", "x", "b").unwrap();
        repo.seed_user(10, "c", "x", "c").unwrap();
        repo.seed_user(1, "a", "x", "a").unwrap();
        let keys: Vec<String> = repo.scan_json(USERS).unwrap().into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, vec!["1", "10", "2"], "必须字典序，不是数值序");
    }

    /// `table_names()` 必须**排序**：fjall 的 `list_keyspace_names()` 按登记
    /// 顺序返回（实测非字典序），不排会让 schema_parity 无故变红。
    #[test]
    fn table_names_is_sorted() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let names = backend.table_names().unwrap();
        let mut expect = ALL_KEYSPACES.to_vec();
        expect.sort();
        assert_eq!(names, expect);
    }

    // ─────────────────── 首启写路径：建班 + 导学生 ───────────────────

    /// 空库建班：应自增出 class_id=1，并顺带建一个本地默认老师。
    #[tokio::test]
    async fn add_class_on_empty_db_creates_default_teacher() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));

        let id = repo.add_class("初三（2）班").await.unwrap();
        assert_eq!(id, 1, "空库第一个班应是 1");

        let c = repo.class(1).await.unwrap().expect("班应存在");
        assert_eq!(c.name, "初三（2）班");

        // 默认老师应被建出，且班级归属指向它
        let users = repo.scan_json(USERS).unwrap();
        assert_eq!(users.len(), 1, "应建出且仅建出一个本地默认老师");
    }

    /// 建班是幂等自增的：第二次应拿到 2，不覆盖第一个。
    #[tokio::test]
    async fn add_class_auto_increments() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        assert_eq!(repo.add_class("A班").await.unwrap(), 1);
        assert_eq!(repo.add_class("B班").await.unwrap(), 2);
        assert_eq!(repo.class(1).await.unwrap().unwrap().name, "A班");
        assert_eq!(repo.class(2).await.unwrap().unwrap().name, "B班");
    }

    /// 导入后能按学号序读回（这条同时验证二级索引写对了）。
    #[tokio::test]
    async fn import_students_then_read_back_in_number_order() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let class_id = repo.add_class("初三（2）班").await.unwrap();

        let roster: Vec<(String, String)> = vec![
            ("20260103".into(), "王浩然".into()),
            ("20260101".into(), "张明轩".into()),
            ("20260102".into(), "李思琪".into()),
        ];
        assert_eq!(repo.import_students(class_id, &roster).await.unwrap(), 3);

        let rows = repo.students(class_id).await.unwrap();
        let nums: Vec<&str> = rows.iter().map(|r| r.student_number.as_str()).collect();
        // `students()` 的口径是 ORDER BY student_number（二进制序）
        assert_eq!(nums, vec!["20260101", "20260102", "20260103"]);
        assert_eq!(rows[0].name, "张明轩");
    }

    /// 学号查重：撞库报 Conflict，**不静默跳过**。
    #[tokio::test]
    async fn import_students_rejects_duplicate_number_in_db() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let class_id = repo.add_class("初三（2）班").await.unwrap();
        repo.import_students(class_id, &[("20260101".into(), "张明轩".into())])
            .await
            .unwrap();

        let dup: Vec<(String, String)> = vec![("20260101".into(), "重名".into())];
        let err = repo.import_students(class_id, &dup).await.unwrap_err();
        assert!(
            matches!(err, CoreError::Conflict(_)),
            "重学号应报 Conflict，实际 {err:?}"
        );
    }

    /// 同一批次内部有相同学号也要报 Conflict（不能只查库）。
    #[tokio::test]
    async fn import_students_rejects_duplicate_within_batch() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let class_id = repo.add_class("初三（2）班").await.unwrap();

        let batch: Vec<(String, String)> = vec![
            ("20260101".into(), "张明轩".into()),
            ("20260101".into(), "重名".into()),
        ];
        let err = repo.import_students(class_id, &batch).await.unwrap_err();
        assert!(
            matches!(err, CoreError::Conflict(_)),
            "批次内重学号应报 Conflict，实际 {err:?}"
        );
        // 报了错就应**整批都不进**（原子性）
        assert_eq!(repo.students(class_id).await.unwrap().len(), 0);
    }

    /// 空名单是 Ok(0)，不是错误（调用方可能是空表单）。
    #[tokio::test]
    async fn import_students_empty_is_ok() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let class_id = repo.add_class("初三（2）班").await.unwrap();
        assert_eq!(repo.import_students(class_id, &[]).await.unwrap(), 0);
    }

    /// **几百人量级**：一个班 300 名学生，单次导入必须成功且能按学号读回。
    ///
    /// 这条同时是「主线程同步调用会不会 ANR」的判据：fjall 的批量写是
    /// 单个 WriteBatch commit，若耗时在百毫秒级就没必要上 taskpool。
    /// 顺带打印耗时，超预期就加 `--nocapture` 看。
    #[tokio::test]
    async fn import_students_hundreds_scale() {
        let backend = FjallBackend::open_in_memory().unwrap();
        backend.migrate().unwrap();
        let repo = FjallRepo::new(Arc::new(backend));
        let class_id = repo.add_class("初三（2）班").await.unwrap();

        // 300 名：学号 20260001..20260300，姓名用序号生成
        let roster: Vec<(String, String)> = (1..=300)
            .map(|i: i32| (format!("2026{i:04}"), format!("学生{i:04}")))
            .collect();

        let t0 = std::time::Instant::now();
        let n = repo.import_students(class_id, &roster).await.unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(n, 300);

        let rows = repo.students(class_id).await.unwrap();
        assert_eq!(rows.len(), 300, "300 人应全部导入");
        assert_eq!(rows[0].student_number, "20260001", "首条应按学号序");
        assert_eq!(rows[299].student_number, "20260300", "末条应按学号序");

        // 主线程同步调用的可接受阈值：ANR 约 5s，留 100x 余量
        println!("[scale] 导入 300 名学生耗时 {elapsed:?}");
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "导入 300 人耗时 {elapsed:?}，超过 500ms —— 主线程同步调用会卡 UI，需要上 taskpool"
        );
    }

    #[tokio::test]
    async fn overview_counts_are_correct() {
        let repo = seed();
        let o = repo.class_overview(1, "2026-10-06".into()).await.unwrap();
        assert_eq!(o.class_name, "初三(2)班");
        assert_eq!(o.total_students, 2);
        assert_eq!(o.today_assignments, 1, "今天只有数学单元测试");
        assert_eq!(o.today_submitted, 1, "今天已交 1 人");
        assert_eq!(o.today_missing, 1, "今天未交 1 人");
        assert_eq!(o.pending_correction, 1, "待订正 1 条");
        assert_eq!(o.re_correction, 1, "二次订正 1 条");
        assert_eq!(o.urgent_alerts, 1, "High 待处理 1 条");
        assert_eq!(o.warn_alerts, 0);
        assert_eq!(o.watch_alerts, 0);
    }

    #[tokio::test]
    async fn assignment_page_derives_missing_from_total() {
        let repo = seed();
        let page = repo.assignment_page(1, None, 50).await.unwrap();
        assert_eq!(page.count, 2);
        let a1 = page.items.iter().find(|a| a.id == 1).unwrap();
        assert_eq!(a1.submitted_count, 1);
        // 2 人 - 1 已交 - 0 免做 = 1 未交（没行的学生也算未交）
        assert_eq!(a1.missing_count, 1);
        assert_eq!(a1.correction_done, 1);
        // a1 两人都需订正（张三已订正 + 李四待订正）→ 2 条待办
        assert_eq!(a1.needs_correction, 2);
        // 游标首页应返回全部（next=None）
        assert!(page.next.is_none());
    }

    #[tokio::test]
    async fn student_history_aggregates_and_top_severity() {
        let repo = seed();
        let s1 = repo.student_history(1, 1).await.unwrap();
        assert_eq!(s1.total_assignments, 2);
        assert_eq!(s1.submitted_count, 2);
        assert_eq!(s1.correction_done, 1);
        // 张三只有 a1 一条需订正（a2 无需订正）
        assert_eq!(s1.correction_total, 1);
        assert!(s1.top_severity.is_none(), "张三无预警");

        let s2 = repo.student_history(1, 2).await.unwrap();
        assert_eq!(s2.submitted_count, 1, "李四只有补交算已交");
        assert_eq!(s2.top_severity.as_deref(), Some("High"));
    }

    #[tokio::test]
    async fn assignment_submissions_carries_top_severity() {
        let repo = seed();
        let rows = repo.assignment_submissions(1, 1).await.unwrap();
        assert_eq!(rows.len(), 2);
        let li = rows.iter().find(|r| r.student_id == 2).unwrap();
        assert_eq!(li.status, "未交");
        assert_eq!(li.top_severity.as_deref(), Some("High"));
        let zhang = rows.iter().find(|r| r.student_id == 1).unwrap();
        assert_eq!(zhang.top_severity, None);
        assert_eq!(zhang.score.as_deref(), Some("92"));
    }
}
