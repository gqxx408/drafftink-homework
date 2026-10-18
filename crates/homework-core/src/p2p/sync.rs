//! # P2P 事件与同步
//!
//! 这一层把「本机 hw.db 里发生的事」变成「局域网内同事能收到的事」，反过来也一样。
//!
//! ## 数据流向
//! ```text
//!  老师批改/记缺交
//!        │  publish_grade / publish_missing
//!        ▼
//!  SignedEvent(Ed25519 签名) ──gossipsub──► class-{班级key} 主题
//!        │                                        │
//!     (本机 hub.db 落库)                    对端收到
//!                                                 │ 验签（hub-p2p 内做）
//!                                                 ▼
//!                                       p2p_seen_events 幂等闸门
//!                                                 │ 首次才继续
//!                                                 ▼
//!                                       p2p_remote_events 本地投影
//!                                                 │
//!                                                 ▼
//!                                          触发本班预警重算 → UI 圆点
//! ```
//!
//! ## 三条硬规矩
//! 1. **班级隔离**：只订阅 `class-{自己教的班}`，别人的班既收不到也发不出去；
//! 2. **幂等**：`event_id` 是主键，重复收到的事件第二次直接被闸门拦下；
//! 3. **离线自治**：收不到同事的数据时，本机自己的数据照样算预警（见 local_engine），
//!    联网后再靠 hub-p2p 的周期重传补齐（对方按 event_id 幂等，重传无害）。

use std::sync::Arc;

use anyhow::{Context, Result};
use hub_p2p::{EventPayload, SignedEvent};
use sqlx::{Row, SqlitePool};
use tokio::sync::mpsc;

use crate::commands::HubEvent;
use crate::db::models::ExamType;
use crate::hub::local_engine::LocalWarningEngine;
use crate::p2p::node::P2pNode;

// ===================== 班级标识（跨机器稳定键） =====================

/// 本机班级 → 跨机器稳定的班级标识。
///
/// `class_id` 只在**本机**有意义（自增主键），`key` 才是给同事看的那个。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassKey {
    /// 本机 `classes.id`
    pub class_id: i32,
    /// 班级名（如「五(3)」）
    pub name: String,
    /// 归一化后的同步键（topic 与学号复合键都用它）
    pub key: String,
}

/// 归一化班级标识：去空白（含全角空格）、全角括号转半角、ASCII 转小写。
///
/// 目的：让「五(3)」「五（3）」「五 (3) 」在同事之间算同一个班。
/// 不做拼音/繁简转换——校内的班级命名本来就统一，过度猜测反而会误并班。
pub fn normalize_class_key(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{3000}')
        .map(|c| match c {
            '（' => '(',
            '）' => ')',
            '　' => ' ',
            other => other,
        })
        .filter(|c| *c != ' ')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 从班级行算出同步键：优先 `class_uid`（同事之间可手工对齐），
/// 其次班级名，最后退化为 `local-{class_id}`（只在单机内有意义）。
pub fn class_key_of(class_id: i32, name: &str, class_uid: &str) -> String {
    let uid = normalize_class_key(class_uid);
    if !uid.is_empty() {
        return uid;
    }
    let n = normalize_class_key(name);
    if !n.is_empty() {
        return n;
    }
    format!("local-{class_id}")
}

/// **学号复合键（防跨班串档）**：本机维度上用 `hw-{本机班级id}-{学号}`。
///
/// 为什么必须带班级：学号只在班内唯一，同一个学号出现在不同班是允许的
/// （见 `students` 表的 `UNIQUE (class_id, student_number)`）。如果直接拿学号当
/// 中枢/事件里的学生标识，两个班的 20230012 会被当成同一个人，预警与成绩互相污染。
///
/// ⚠️ 跨机器同步请用 [`wire_student_id`]：本机自增 `class_id` 两台电脑上对不上号。
pub fn hub_student_id(class_id: i32, student_number: &str) -> String {
    format!("hw-{class_id}-{student_number}")
}

/// 反解**本机维度**复合键 `hw-{班级id}-{学号}` → `(class_id, student_number)`。
///
/// 用于解析本机自产的中枢 id（如 local_warnings 的 warning_id 里嵌的键、
/// 旧版本事件）。⚠️ 班级 id 是本机自增的，**跨机器事件不要用这个函数**——
/// 那种场景请用 [`parse_wire_student_id`]（班级键可能含 `-`，要最长前缀匹配）。
pub fn parse_hub_student_id(id: &str) -> Option<(i32, String)> {
    let rest = id.strip_prefix("hw-")?;
    let (class_str, number) = rest.split_once('-')?;
    let class_id = class_str.parse().ok()?;
    if number.is_empty() {
        return None;
    }
    Some((class_id, number.to_string()))
}

/// **跨机器作业归一化键**：`{date}|{title}`（#83）。
///
/// 同一份作业（同日期同标题）在任何一台电脑上算出的键都相同，随 Grade/Missing
/// 事件的 `assignment_id` 字段广播（字段复用，wire 零改动）；接收端预警引擎拿它
/// 跟本机作业对账，同一份作业两端都录只算一次。
pub fn assignment_key(date: &str, title: &str) -> String {
    format!("{}|{}", date.trim(), title.trim())
}

/// **跨机器学号复合键**：`hw-{班级同步键}-{学号}`。
///
/// 班级同步键取归一化后的 `class_uid`/班级名，两台电脑上对同一个班得到同一个键。
pub fn wire_student_id(class_key: &str, student_number: &str) -> String {
    format!("hw-{class_key}-{student_number}")
}

/// 反解复合键 → `(班级同步键, 学号)`。
///
/// `known_keys` 是本机已知的班级键集合：用它做前缀匹配，而不是简单按 `-` 切分——
/// 班级键里可能自带连字符（例如同事把班级名写成「五(3)-数学」）。
pub fn parse_wire_student_id(sid: &str, known_keys: &[String]) -> Option<(String, String)> {
    let rest = sid.strip_prefix("hw-")?;
    // 先匹配最长的键，避免 "a" 误吃 "a-b"。
    let mut best: Option<&String> = None;
    for k in known_keys {
        if let Some(tail) = rest.strip_prefix(k.as_str()) {
            if tail.starts_with('-') && best.map(|b| b.len() < k.len()).unwrap_or(true) {
                best = Some(k);
            }
        }
    }
    let key = best?;
    let number = rest.strip_prefix(key.as_str())?.strip_prefix('-')?;
    if number.is_empty() {
        return None;
    }
    Some((key.clone(), number.to_string()))
}

/// 从班级名猜年级（1-12），供预警模型选学段/冷启动窗口。
///
/// hw.db 里没有年级列，班级名是唯一的线索。上海 5+4 学制：
/// 小学 1-5、初中 6-9（预备班/预初 = 6）、高中 10-12。
/// 认不出来返回 None（模型按"未知年级"保守处理，不会误触发学段冷启动）。
pub fn grade_from_class_name(name: &str) -> Option<u8> {
    let n = normalize_class_key(name);
    // 明确的学段词优先。
    const WORDS: [(&str, u8); 12] = [
        ("预备班", 6),
        ("预初", 6),
        ("初一", 7),
        ("初二", 8),
        ("初三", 9),
        ("高一", 10),
        ("高二", 11),
        ("高三", 12),
        ("一年级", 1),
        ("二年级", 2),
        ("三年级", 3),
        ("四年级", 4),
    ];
    for (w, g) in WORDS {
        if n.contains(w) {
            return Some(g);
        }
    }
    // 中文数字（「五(3)」「五年级」）与阿拉伯数字（「5年级」「grade5」）。
    const CN: [char; 10] = ['一', '二', '三', '四', '五', '六', '七', '八', '九', '十'];
    for c in n.chars() {
        if let Some(pos) = CN.iter().position(|x| *x == c) {
            let g = pos as u8 + 1;
            if (1..=10).contains(&g) {
                return Some(g);
            }
        }
    }
    for c in n.chars() {
        if let Some(d) = c.to_digit(10) {
            // 「五(3)」里的 3 是班序号，不是年级：只有在出现"年级/grade"上下文时才认。
            if n.contains("年级") || n.contains("grade") {
                let g = d as u8;
                if (1..=12).contains(&g) {
                    return Some(g);
                }
            }
        }
    }
    None
}

// ===================== 本机班级键加载 =====================

/// 读出本机全部班级的同步键（启动时一次，之后班级增删再刷）。
pub async fn load_class_keys(pool: &SqlitePool) -> Result<Vec<ClassKey>> {
    let rows = sqlx::query("SELECT id, name, COALESCE(class_uid, '') AS class_uid FROM classes")
        .fetch_all(pool)
        .await
        .context("读取班级列表失败")?;
    let keys = rows
        .into_iter()
        .map(|r| {
            let id: i32 = r.get("id");
            let name: String = r.get("name");
            let uid: String = r.get("class_uid");
            let key = class_key_of(id, &name, &uid);
            ClassKey {
                class_id: id,
                name,
                key,
            }
        })
        .collect();
    Ok(keys)
}

// ===================== 同步运行时 =====================

/// P2P 同步运行时：持有本机身份、班级键与节点句柄，负责发/收事件。
///
/// `Clone` 是廉价的（内部都是 Arc 或连接池句柄）。班级列表由 [`P2pNode`] 统一持有
/// （它还要拿来做订阅），这里只转发查询，不另存一份，避免两处不一致。
#[derive(Clone)]
pub struct P2pSync {
    pool: SqlitePool,
    node: Arc<P2pNode>,
    /// 本机身份（签名离线事件包用；与 runner 的 keypair 是同一把）。
    identity: Arc<crate::p2p::identity::TeacherIdentity>,
    /// 数据目录（离线包本地留档 `data/outbox/`）。
    data_dir: std::path::PathBuf,
    /// 老师昵称（离线包元数据，展示用）。
    display_name: String,
    /// 共享交换目录（通道 B；运行时可改，worker 通过 [`P2pSync::set_sync_folder`] 更新）。
    sync_folder: Arc<std::sync::RwLock<Option<String>>>,
    /// 自上次状态栏汇报以来导出的离线包数（"发 N 条"）。
    sent_count: Arc<std::sync::atomic::AtomicU64>,
    /// 本机的学科（决定事件里带哪个 Subject）；hw.db 的 assignments.subject 一直是空，
    /// 沿用原实现的 HUB_SUBJECT 约定。
    subject: String,
    /// 本机 PeerId：读远端投影时要排除自己发的事件，避免同一笔成绩被算两遍。
    peer_id: String,
    /// 本地事件 → seq 日志的落库通道：publish_dual_channel 同步投递（不阻塞广播），
    /// 由独立 drain 任务串行 INSERT，保证 FIFO → AUTOINCREMENT seq 与发布顺序一致。
    event_log_tx: tokio::sync::mpsc::Sender<SignedEvent>,
}

impl P2pSync {
    pub fn new(
        pool: SqlitePool,
        node: Arc<P2pNode>,
        identity: Arc<crate::p2p::identity::TeacherIdentity>,
        data_dir: std::path::PathBuf,
        display_name: String,
        subject: String,
        teacher_id: i32,
    ) -> Self {
        let peer_id = node.peer_id().to_string();
        // seq 日志落库通道：容量足够大（教师常规发布量远小于此），满则丢弃并告警，
        // 绝不阻塞广播主路径（数据已在本机库，断网也能重算预警）。
        let (event_log_tx, event_log_rx) = tokio::sync::mpsc::channel::<SignedEvent>(1024);
        let drain_pool = pool.clone();
        tokio::spawn(drain_event_log(drain_pool, teacher_id, event_log_rx));
        Self {
            pool,
            node,
            identity,
            data_dir,
            display_name,
            sync_folder: Arc::new(std::sync::RwLock::new(None)),
            sent_count: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            subject,
            peer_id,
            event_log_tx,
        }
    }

    /// 设置共享交换目录（通道 B）；传空串/空白 = 关闭文件同步。
    pub fn set_sync_folder(&self, folder: impl Into<String>) {
        let v = folder.into();
        let trimmed = v.trim().to_string();
        let mut guard = self.sync_folder.write().expect("sync_folder lock");
        *guard = if trimmed.is_empty() { None } else { Some(trimmed) };
    }

    /// 当前共享交换目录（`None` = 未配置文件同步）。
    pub fn sync_folder(&self) -> Option<String> {
        self.sync_folder
            .read()
            .expect("sync_folder lock")
            .clone()
    }

    /// 取走自上次汇报以来导出的离线包数（状态栏"发 N 条"），并清零。
    pub fn take_sent_delta(&self) -> u64 {
        self.sent_count.swap(0, std::sync::atomic::Ordering::Relaxed)
    }

    /// 本机已知的班级同步键。
    pub fn class_keys(&self) -> Vec<String> {
        self.node.class_keys()
    }

    /// 节点句柄（状态栏查同事数）。
    pub fn node(&self) -> &Arc<P2pNode> {
        &self.node
    }

    /// 信任闸门句柄（TOFU 确认后放行）；未启用闸门时为 None。
    pub fn trusted_gate(&self) -> Option<hub_p2p::TrustedPeers> {
        self.node.trusted_gate()
    }

    /// 本机 `class_id` → 班级同步键。
    pub fn key_of(&self, class_id: i32) -> Option<String> {
        self.node.key_of(class_id)
    }

    /// 本机 `班级同步键` → 本机 `class_id`（收到远端事件时反查）。
    pub fn class_id_of_key(&self, key: &str) -> Option<i32> {
        self.node.class_id_of_key(key)
    }

    /// 重新读 hw.db 的班级列表并补订阅新班（老师随时会开班，不用重启软件）。
    ///
    /// 返回新订阅的班级键。读库失败只记日志、保留原列表，不影响已有同步。
    pub async fn refresh_classes(&self) -> Vec<String> {
        match load_class_keys(&self.pool).await {
            Ok(latest) => self.node.refresh_classes(latest),
            Err(e) => {
                tracing::warn!("刷新班级列表失败：{e:#}");
                Vec::new()
            }
        }
    }

    /// 事件里该用的学生标识：有班级键用跨机器键，否则退回 [`hub_student_id`]。
    pub fn student_id_for(&self, class_id: i32, student_number: &str) -> String {
        match self.key_of(class_id) {
            Some(key) => wire_student_id(&key, student_number),
            None => hub_student_id(class_id, student_number),
        }
    }

    /// 发布一条成绩（只发到本班 topic；同时导出离线事件包兜底）。
    ///
    /// `assignment_id` 参数传**归一化键** `{date}|{title}`（见 [`assignment_key`]），
    /// 接收端靠它跟本机作业对账去重（#83）；字段名保持 `assignment_id` 是 wire 兼容。
    pub fn publish_grade(
        &self,
        class_id: i32,
        student_number: &str,
        assignment_id: &str,
        score: f32,
        max_score: f32,
        exam_type: ExamType,
    ) -> Result<()> {
        let key = self
            .key_of(class_id)
            .with_context(|| format!("班级 {class_id} 不在本机班级表里，无法同步"))?;
        let payload = EventPayload::Grade {
            student_id: wire_student_id(&key, student_number),
            assignment_id: assignment_id.to_string(),
            score,
            max_score,
            subject: self.subject.clone(),
            // 唯一转换点：ExamType → WorkType → 标准字符串（见 hub::exam_type_to_work_type）。
            work_type: crate::hub::exam_type_to_work_type(exam_type)
                .as_str()
                .to_string(),
        };
        self.publish_dual_channel(&key, payload)
    }

    /// 发布一条缺交（只发到本班 topic）。`assignment_id` 传归一化键，同上。
    pub fn publish_missing(
        &self,
        class_id: i32,
        student_number: &str,
        assignment_id: &str,
        exam_type: ExamType,
    ) -> Result<()> {
        let key = self
            .key_of(class_id)
            .with_context(|| format!("班级 {class_id} 不在本机班级表里，无法同步"))?;
        let payload = EventPayload::Missing {
            student_id: wire_student_id(&key, student_number),
            assignment_id: assignment_id.to_string(),
            subject: self.subject.clone(),
            // 同上：走唯一转换点，保证收端难度归一化拿到的是标准字面量。
            work_type: Some(
                crate::hub::exam_type_to_work_type(exam_type)
                    .as_str()
                    .to_string(),
            ),
        };
        self.publish_dual_channel(&key, payload)
    }

    /// **双通道发布**（同一签名事件走两条路，`event_id` 相同 → 幂等表保证不重复计数）：
    ///
    /// - 通道 A：gossipsub 在线广播（AP 隔离时发不出去，无所谓）；
    /// - 通道 B：离线事件包落 `./data/outbox/` + `sync_folder/inbox/`（配了才有）。
    ///
    /// 为什么两条路**总是都走**而不是"探测失败才切"：探测有误判（同事刚好离线
    /// ≠ AP 隔离），而导出离线包只是写两个小 JSON，成本可以忽略；交给幂等表
    /// 收敛，比做通道切换器可靠得多。离线包导出失败只 `warn`，绝不拦广播/保存。
    fn publish_dual_channel(&self, class_key: &str, payload: EventPayload) -> Result<()> {
        // 本地签名（与 hub-p2p runner 用同一把身份密钥，author = 本机 PeerId）。
        let ev = self.identity.sign_event(payload)?;
        // 落 seq 日志（手机增量拉取的源）：同步、非阻塞投递；drain 任务串行 INSERT
        // 保证 FIFO → AUTOINCREMENT seq 与发布顺序一致。满则告警丢弃（绝不阻塞广播）。
        if self.event_log_tx.try_send(ev.clone()).is_err() {
            tracing::warn!("seq 日志通道已满，本地事件未能入日志（手机拉取可能缺此条）");
        }
        // 通道 B：先落离线包（广播失败时数据也已经"寄出"了）。
        match crate::p2p::outbox::export_event(
            &self.data_dir,
            self.sync_folder().as_deref(),
            &ev,
            &self.display_name,
        ) {
            Ok(_) => {
                self.sent_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Err(e) => tracing::warn!("离线事件包导出失败（{e:#}），在线广播不受影响"),
        }
        // 通道 A：gossipsub 广播（同一条事件）。
        self.node.publish_class_signed(class_key, ev)?;
        Ok(())
    }

    /// 广播"我是谁、教哪些班"（状态栏/名册用；不含学生数据）。
    pub fn publish_presence(&self, teacher_name: &str) -> Result<()> {
        let payload = EventPayload::Presence {
            teacher_name: teacher_name.to_string(),
            class_keys: self.class_keys(),
            sent_at: chrono::Utc::now().to_rfc3339(),
        };
        self.node
            .publish(crate::p2p::node::TOPIC_PRESENCE, payload)?;
        Ok(())
    }

    // ---------- 收到事件：幂等 → 投影 → 报出受影响的班 ----------

    /// 处理一条收到的远端事件，返回"被影响的本机班级 id"（None = 与本机无关/重复/非数据事件）。
    ///
    /// 顺序很关键：先验签（hub-p2p 已做，这里再兜一层）→ 幂等闸门 → 投影 → 交给调用方重算预警。
    pub async fn apply_incoming(&self, ev: &SignedEvent) -> Result<Option<i32>> {
        if !SignedEvent::verify(ev) {
            tracing::warn!(event = %ev.event_id, author = %ev.author, "丢弃：验签失败");
            return Ok(None);
        }

        // 上线宣告是元数据：记名册，不进数据、不触发预警。
        if let EventPayload::Presence {
            teacher_name,
            class_keys,
            ..
        } = &ev.payload
        {
            self.upsert_peer(&ev.author, teacher_name, class_keys).await?;
            let _ = self.mark_seen(&ev.event_id.to_string()).await?;
            tracing::info!(peer = %ev.author, teacher = %teacher_name, "同事上线");
            return Ok(None);
        }

        // 幂等闸门：同一条事件第二次到达直接返回。
        if !self.mark_seen(&ev.event_id.to_string()).await? {
            tracing::debug!(event = %ev.event_id, "重复事件，跳过（幂等）");
            return Ok(None);
        }

        let known = self.class_keys();
        match &ev.payload {
            // 同事确认了一条预警：warning_id 跨机器稳定，直接翻本机状态即可。
            // 返回受影响的班级，让调用方重算（圆点变绿）。
            EventPayload::AckWarning { warning_id, by } => {
                let Some(class_id) = self.apply_ack(warning_id, by).await? else {
                    return Ok(None);
                };
                Ok(Some(class_id))
            }
            EventPayload::Grade {
                student_id,
                assignment_id,
                score,
                max_score,
                subject,
                work_type,
            } => {
                let Some((key, number)) = parse_wire_student_id(student_id, &known) else {
                    tracing::debug!(student = %student_id, "不属于本机班级的成绩事件，忽略（班级隔离）");
                    return Ok(None);
                };
                let Some(class_id) = self.class_id_of_key(&key) else {
                    return Ok(None);
                };
                let teacher = self.peer_name(&ev.author).await;
                self.insert_remote_event(
                    &ev.event_id.to_string(),
                    &key,
                    &number,
                    assignment_id,
                    subject,
                    work_type,
                    "grade",
                    Some(*score),
                    Some(*max_score),
                    &ev.author,
                    &teacher,
                    &ev.timestamp.to_rfc3339(),
                )
                .await?;
                tracing::info!(
                    class = %key, student = %number, score = %score,
                    teacher = %teacher, event = %ev.event_id,
                    "收到远端成绩"
                );
                Ok(Some(class_id))
            }
            EventPayload::Missing {
                student_id,
                assignment_id,
                subject,
                work_type,
            } => {
                let Some((key, number)) = parse_wire_student_id(student_id, &known) else {
                    tracing::debug!(student = %student_id, "不属于本机班级的缺交事件，忽略（班级隔离）");
                    return Ok(None);
                };
                let Some(class_id) = self.class_id_of_key(&key) else {
                    return Ok(None);
                };
                let teacher = self.peer_name(&ev.author).await;
                let wt = work_type.clone().unwrap_or_else(|| "regular".to_string());
                self.insert_remote_event(
                    &ev.event_id.to_string(),
                    &key,
                    &number,
                    assignment_id,
                    subject,
                    &wt,
                    "missing",
                    None,
                    None,
                    &ev.author,
                    &teacher,
                    &ev.timestamp.to_rfc3339(),
                )
                .await?;
                tracing::info!(
                    class = %key, student = %number, teacher = %teacher,
                    event = %ev.event_id, "收到远端缺交"
                );
                Ok(Some(class_id))
            }
            // 批注/白板本版本不进 homework 的数据模型：闸门已记，不做本地动作。
            other => {
                tracing::debug!(category = other.category(), "该类别事件本机不消费");
                Ok(None)
            }
        }
    }

    /// 应用一条远端确认：把本机同一条预警翻成 Acknowledged。
    ///
    /// 返回受影响的本机班级 id；本机没有这条预警（比如那个班不是本机的）就返回 None。
    /// ⚠️ 这里不重新评估预警（ack 不改变事实数据），只翻状态——这正是"确认"的语义。
    async fn apply_ack(&self, warning_id: &str, by: &str) -> Result<Option<i32>> {
        let affected = sqlx::query(
            "UPDATE local_warnings SET status = 'Acknowledged'
             WHERE warning_id = ? AND status = 'Open'",
        )
        .bind(warning_id)
        .execute(&self.pool)
        .await
        .context("应用远端确认失败")?;

        if affected.rows_affected() == 0 {
            tracing::debug!(warning_id, teacher = %by, "本机没有这条 Open 预警，忽略远端确认");
            return Ok(None);
        }
        // 反查该预警属于哪个本机班级（借 students 表的归属）。
        let class_id: Option<i32> = sqlx::query_scalar(
            "SELECT s.class_id FROM local_warnings lw
             JOIN students s ON s.id = lw.student_id
             WHERE lw.warning_id = ? LIMIT 1",
        )
        .bind(warning_id)
        .fetch_optional(&self.pool)
        .await
        .context("反查预警所属班级失败")?;
        tracing::info!(warning_id, teacher = %by, "同事确认了一条预警，本机同步变绿");
        Ok(class_id)
    }

    /// 广播"我确认了一条预警"（B ack → A 也变绿）。
    ///
    /// 预警 id 形如 `p2p-{班级key}-{学号}-{类型}`，班级从 id 里解析；认不出班级
    /// （旧格式/本地 id）就不广播——宁可不发，也别把确认撒到全局主题去。
    pub fn publish_ack(&self, warning_id: &str, by: &str) -> Result<()> {
        let known = self.class_keys();
        let Some(class_key) = crate::p2p::node::parse_class_key_from_warning_id(warning_id, &known)
        else {
            tracing::debug!(warning_id, "预警 id 不含班级键，不广播确认");
            return Ok(());
        };
        let payload = EventPayload::AckWarning {
            warning_id: warning_id.to_string(),
            by: by.to_string(),
        };
        self.node.publish_class(&class_key, payload)?;
        Ok(())
    }

    /// 幂等闸门：返回 `true` 表示首次见到（可以继续应用），`false` 表示重复。
    pub async fn mark_seen(&self, event_id: &str) -> Result<bool> {
        let r = sqlx::query(
            "INSERT INTO p2p_seen_events (event_id, applied_at)
             VALUES (?, ?)
             ON CONFLICT (event_id) DO NOTHING",
        )
        .bind(event_id)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await
        .context("写入幂等表失败")?;
        Ok(r.rows_affected() > 0)
    }

    #[allow(clippy::too_many_arguments)]
    async fn insert_remote_event(
        &self,
        event_id: &str,
        class_key: &str,
        student_number: &str,
        assignment_id: &str,
        subject: &str,
        work_type: &str,
        kind: &str,
        score: Option<f32>,
        max_score: Option<f32>,
        author: &str,
        teacher_name: &str,
        occurred_at: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO p2p_remote_events
                (event_id, class_key, student_number, assignment_id, subject, work_type,
                 kind, score, max_score, author, teacher_name, occurred_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (event_id) DO NOTHING",
        )
        .bind(event_id)
        .bind(class_key)
        .bind(student_number)
        .bind(assignment_id)
        .bind(subject)
        .bind(work_type)
        .bind(kind)
        .bind(score)
        .bind(max_score)
        .bind(author)
        .bind(teacher_name)
        .bind(occurred_at)
        .execute(&self.pool)
        .await
        .context("写入远端事件投影失败")?;
        Ok(())
    }

    /// 记一条同事名册（上线宣告）。
    async fn upsert_peer(
        &self,
        peer_id: &str,
        teacher_name: &str,
        class_keys: &[String],
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO p2p_peers (peer_id, teacher_name, class_keys, last_seen)
             VALUES (?, ?, ?, ?)
             ON CONFLICT (peer_id) DO UPDATE SET
                teacher_name = excluded.teacher_name,
                class_keys   = excluded.class_keys,
                last_seen    = excluded.last_seen",
        )
        .bind(peer_id)
        .bind(teacher_name)
        .bind(class_keys.join(","))
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await
        .context("写入同事名册失败")?;
        Ok(())
    }

    /// 查同事昵称（没收到上线宣告时为空串，UI 侧用 PeerId 前几位兜底）。
    pub async fn peer_name(&self, peer_id: &str) -> String {
        sqlx::query("SELECT teacher_name FROM p2p_peers WHERE peer_id = ?")
            .bind(peer_id)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten()
            .map(|r| r.get::<String, _>(0))
            .unwrap_or_default()
    }

    /// 本机 PeerId（排除自己发的事件时用）。
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }
}

// ===================== 后台接收循环 =====================

/// 后台消费 P2P 事件：幂等 → 投影 → 触发该班预警重算 → 把结果丢回 UI。
///
/// `events` 是给 UI 的那条通道，UI 只认 `HubEvent::WarningsUpdated`，所以界面代码零改动。
pub async fn run_p2p_sync(
    sync: P2pSync,
    mut rx: mpsc::Receiver<SignedEvent>,
    engine: LocalWarningEngine,
    events: mpsc::Sender<HubEvent>,
) {
    // 启动即宣告在线，让同事的状态栏能显示人名。
    if let Err(e) = sync.publish_presence("") {
        tracing::debug!("初次上线宣告入队失败（可忽略）：{e}");
    }

    while let Some(ev) = rx.recv().await {
        match sync.apply_incoming(&ev).await {
            // None = 本班各科都重算：远端事件只告诉我们班级，不保证学科。
            Ok(Some(class_id)) => match engine.evaluate_all(class_id, None).await {
                Ok(list) => {
                    if events
                        .send(HubEvent::WarningsUpdated { warnings: list })
                        .await
                        .is_err()
                    {
                        tracing::debug!("UI 预警通道已关闭，P2P 接收循环退出");
                        return;
                    }
                }
                Err(e) => tracing::warn!(class_id, "远端事件触发的预警重算失败：{e:#}"),
            },
            Ok(None) => {}
            Err(e) => tracing::warn!(event = %ev.event_id, "处理远端事件失败：{e:#}"),
        }
    }
    tracing::info!("P2P 接收通道关闭");
}

/// 把本地发布的 `SignedEvent` 串行落进 `sync_event_log`。
///
/// 单消费者、FIFO：发布方在 `publish_dual_channel` 里 `try_send` 的顺序即此处接收顺序，
/// 而 `seq` 是 `AUTOINCREMENT`（INSERT 时赋值），故 seq 顺序 = 发布顺序，手机增量拉取
/// 才不会出现"先发的事件 seq 反而更大"的乱序。失败只告警（数据已在本机库，不算致命）。
async fn drain_event_log(
    pool: SqlitePool,
    teacher_id: i32,
    mut rx: tokio::sync::mpsc::Receiver<SignedEvent>,
) {
    while let Some(ev) = rx.recv().await {
        let json = match serde_json::to_string(&ev) {
            Ok(j) => j,
            Err(e) => {
                tracing::warn!(event = %ev.event_id, "序列化本地事件失败：{e}");
                continue;
            }
        };
        if let Err(e) = sqlx::query(
            "INSERT OR IGNORE INTO sync_event_log \
             (teacher_id, event_id, payload_json, author, ts) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(teacher_id)
        .bind(ev.event_id.to_string())
        .bind(json)
        .bind(&ev.author)
        .bind(ev.timestamp.to_rfc3339())
        .execute(&pool)
        .await
        {
            tracing::warn!(event = %ev.event_id, "本地事件落 seq 日志失败：{e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_class_key() {
        assert_eq!(normalize_class_key("五(3)"), "五(3)");
        assert_eq!(normalize_class_key(" 五（3） "), "五(3)");
        assert_eq!(normalize_class_key("五(3)班"), "五(3)班");
        assert_eq!(normalize_class_key("Class-5A"), "class-5a");
        assert_eq!(normalize_class_key("   "), "");
    }

    #[test]
    fn test_parse_hub_student_id_roundtrip() {
        // 正常往返。
        let id = hub_student_id(3, "20240101");
        assert_eq!(id, "hw-3-20240101");
        assert_eq!(
            parse_hub_student_id(&id),
            Some((3, "20240101".to_string()))
        );
        // 非法输入一律 None，不 panic。
        assert_eq!(parse_hub_student_id("20240101"), None, "裸学号不是合法 id");
        assert_eq!(parse_hub_student_id("hw-3-"), None, "缺学号");
        assert_eq!(parse_hub_student_id("hw-x-20240101"), None, "班级非数字");
        assert_eq!(parse_hub_student_id(""), None);
    }

    #[test]
    fn test_class_key_prefers_uid_then_name_then_local() {
        assert_eq!(class_key_of(3, "五(3)", "五(3)"), "五(3)");
        // uid 为空 → 用班级名
        assert_eq!(class_key_of(3, "五(3)", ""), "五(3)");
        // 都空 → 本机兜底键
        assert_eq!(class_key_of(7, "", ""), "local-7");
    }

    #[test]
    fn test_student_id_composite_prevents_cross_class_bleed() {
        // 同一个学号在两个班必须得到不同标识（防跨班串档）。
        let a = hub_student_id(3, "20230012");
        let b = hub_student_id(4, "20230012");
        assert_ne!(a, b, "不同班的同学号必须区分");
        assert_eq!(a, "hw-3-20230012");
        assert_eq!(b, "hw-4-20230012");

        // 验收"两条独立档案"：五(3)的张三与四(2)的李四（同学号 20240101）各自提交
        // 成绩时，事件层面从标识到路由完全分开——中枢侧（hub-core 按 student_id
        // 聚合画像）不可能把两人合并成一条档案。
        let a = wire_student_id("五(3)", "20240101"); // 张三
        let b = wire_student_id("四(2)", "20240101"); // 李四
        assert_ne!(a, b, "同学号不同班 → 事件标识必须不同");
        assert_ne!(a, "20240101", "禁止裸学号当标识（P1-3）");
        // 路由也按班级隔离：各自走各自班的 gossipsub 主题，互不可见。
        assert_ne!(
            hub_p2p::class_topic("五(3)").to_string(),
            hub_p2p::class_topic("四(2)").to_string()
        );
        // 两班各自反解，拿回的是各自的学号——档案归属不会串。
        let keys = vec!["五(3)".to_string(), "四(2)".to_string()];
        assert_eq!(
            parse_wire_student_id(&a, &keys),
            Some(("五(3)".to_string(), "20240101".to_string()))
        );
        assert_eq!(
            parse_wire_student_id(&b, &keys),
            Some(("四(2)".to_string(), "20240101".to_string()))
        );
    }

    #[test]
    fn test_wire_student_id_roundtrip_with_dashed_key() {
        let keys = vec!["五(3)".to_string(), "五(3)-数学".to_string()];
        let sid = wire_student_id("五(3)-数学", "20230012");
        // 必须匹配最长的键，否则会把 "五(3)" 当班级、"-数学-20230012" 当学号。
        let (key, number) = parse_wire_student_id(&sid, &keys).expect("应能反解");
        assert_eq!(key, "五(3)-数学");
        assert_eq!(number, "20230012");

        // 不属于本机班级的学号 → None（班级隔离）。
        assert!(parse_wire_student_id("hw-四(2)-20230012", &keys).is_none());
        // 缺学号、非 hw- 前缀 → None。
        assert!(parse_wire_student_id("hw-五(3)-", &keys).is_none());
        assert!(parse_wire_student_id("20230012", &keys).is_none());
    }

    #[test]
    fn test_grade_from_class_name() {
        assert_eq!(grade_from_class_name("五(3)"), Some(5));
        assert_eq!(grade_from_class_name("五（3）班"), Some(5));
        assert_eq!(grade_from_class_name("三年级2班"), Some(3));
        assert_eq!(grade_from_class_name("预备班"), Some(6));
        assert_eq!(grade_from_class_name("初一(4)"), Some(7));
        assert_eq!(grade_from_class_name("5年级"), Some(5));
        assert_eq!(grade_from_class_name("兴趣小组"), None);
    }

    /// 验收（P1-3）：同学号在两个班分别提交成绩 → 中枢（hub.db）里必须是
    /// **两条独立档案**，绝不合并。
    ///
    /// hub-core 按 `student_id` 字符串聚合档案——所以"不串档"的全部保证就在
    /// 复合键上：两人事件里的 id 不同，档案就必然分开。这个测试用真实的
    /// hub-core Store（SQLite 落盘 + 迁移）把链路走通，防的就是"将来有人把
    /// 事件 student_id 又改回裸学号"。
    #[tokio::test]
    async fn test_same_number_two_classes_are_distinct_hub_profiles() {
        use hub_core::store::{SqliteStore, Store};
        use hub_core::{StudentId, models::StudentProfile};

        let dir = tempfile::tempdir().expect("tempdir");
        // sqlx 的 SQLite URL：正斜杠 + mode=rwc（文件不存在则创建——connect 里
        // 用的 SqlitePool::connect 不会自动建文件）。
        let db_path = dir
            .path()
            .join("hub-test.db")
            .to_string_lossy()
            .replace('\\', "/");
        let url = format!("sqlite://{db_path}?mode=rwc");
        // SharedStore 是 Arc<dyn Store> 别名；测试直接用具体实现 SqliteStore。
        let store = SqliteStore::connect(&url).await.expect("hub.db 建库");

        // 五(3) 张三 / 四(2) 李四：同学号 20240101，复合键不同。
        let zhang = wire_student_id("五(3)", "20240101");
        let li = wire_student_id("四(2)", "20240101");
        assert_ne!(zhang, li);

        let p1 = StudentProfile {
            student_id: StudentId(zhang.clone()),
            class_id: Some("五(3)".to_string()),
            ..Default::default()
        };
        let p2 = StudentProfile {
            student_id: StudentId(li.clone()),
            class_id: Some("四(2)".to_string()),
            ..Default::default()
        };
        store.save_profile(&p1).await.expect("保存张三档案");
        store.save_profile(&p2).await.expect("保存李四档案");

        // 各自按各自的 id 取回，档案内容互不沾染。
        let got_zhang = store
            .get_profile(&zhang)
            .await
            .expect("查张三")
            .expect("张三档案必须存在");
        assert_eq!(got_zhang.class_id.as_deref(), Some("五(3)"));
        let got_li = store
            .get_profile(&li)
            .await
            .expect("查李四")
            .expect("李四档案必须存在");
        assert_eq!(got_li.class_id.as_deref(), Some("四(2)"));

        // 班级维度再验一遍：每班恰好 1 条档案，没有谁被合并/串档。
        assert_eq!(
            store
                .get_students_in_class("五(3)")
                .await
                .expect("列五(3)")
                .len(),
            1
        );
        assert_eq!(
            store
                .get_students_in_class("四(2)")
                .await
                .expect("列四(2)")
                .len(),
            1
        );
    }
}
