//! # 通道 B：离线事件包（AP 隔离 / 断网兜底）
//!
//! 学校网络有两种可能：只拦 UDP/组播（→ 通道 A：TCP 扫描 + gossipsub 在线同步），
//! 或 **AP 隔离**（客户端互相不可达，TCP 也不通 → 只能走文件交换）。
//!
//! ## 包格式与签名
//! 包 = [`OutboxPackage`] JSON，核心是 hub-p2p 的 [`SignedEvent`]：
//! Ed25519 签名覆盖除 `signature`/`public_key`/`trace_id` 外的全部字段（含
//! `event_id`、负载里的复合键学生 id、分数）。**篡改任何事实数据都会验签失败**，
//! 与通道 A 用的是同一套签名/验签代码——两条通道的信任模型完全一致。
//!
//! ## 目录约定（与任务书的差异说明）
//! - 本机留档：`./data/outbox/{event_id}.json`（**每次导出必写**，同步没同步都留）；
//! - 交换目录 `sync_folder`（老师可配，默认未配置）：
//!   - **导出** → `sync_folder/inbox/`：所有老师共用同一个共享文件夹时，
//!     同事直接从 `inbox/` 导入。任务书原文是"复制到 sync_folder/outbox/"再由
//!     对方导入 inbox——那需要一个"搬运进程"，在学校里没人运维它，故合并为
//!     直写 `inbox/`（幂等去重保证多人扫同一目录也安全）；
//!   - **导入** → 扫描 `sync_folder/inbox/*.json`：验签 → 只认已信任公钥 →
//!     `event_id` 幂等 → 应用 → 成功（含重复）移入 `imported/`，失败**留原地**
//!     并告警，绝不静默丢数据。
//!
//! ## 幂等
//! 与通道 A 共用同一张 `p2p_remote_events` 去重表、同一个 `event_id`：
//! 一笔成绩"在线广播 + 离线包"两条路都到，也只应用一次。

use std::path::Path;

use anyhow::{Context, Result};
use hub_p2p::SignedEvent;
use serde::{Deserialize, Serialize};

use crate::p2p::peers::PeerStore;

/// 包格式版本（结构不兼容时递增；导入端拒绝更高版本）。
pub const PACKAGE_FORMAT: u32 = 1;

/// 一份离线事件包。
///
/// `display_name` 是作者昵称（展示用元数据，**不参与签名**——签名在 `event`
/// 里，防伪完全靠它）。文件名 = `{event_id}.json`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxPackage {
    pub format: u32,
    pub display_name: String,
    pub event: SignedEvent,
}

impl OutboxPackage {
    pub fn new(event: SignedEvent, display_name: &str) -> Self {
        Self {
            format: PACKAGE_FORMAT,
            display_name: display_name.to_string(),
            event,
        }
    }
}

/// 一次导入的统计（状态栏"📦 收 N 条"用）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    /// 新应用的事件数（同事的数据第一次到达）。
    pub imported: usize,
    /// 幂等跳过的事件数（之前收到过——包括走通道 A 已同步的）。
    pub duplicates: usize,
    /// 被拒绝的事件数（验签失败 / 陌生作者 / 格式坏）。文件留在原地。
    pub rejected: usize,
}

impl ImportReport {
    pub fn total_seen(&self) -> usize {
        self.imported + self.duplicates + self.rejected
    }
}

/// 导出一条已签名事件：
///
/// 1. 本机留档 `data_dir/outbox/{event_id}.json`（**必写**——这是"发过的凭证"，
///    也是未配置共享目录时的暂存）；
/// 2. 复制到 `sync_folder/inbox/{event_id}.json`（配置了才写）。
///
/// 返回成功写入的份数（0/1/2）。单边失败不拦另一边：共享盘可能掉线，
/// 本地留档还发挥着"以后手动拷 U 盘"的作用。
pub fn export_event(
    data_dir: &Path,
    sync_folder: Option<&str>,
    ev: &SignedEvent,
    display_name: &str,
) -> Result<usize> {
    let pkg = OutboxPackage::new(ev.clone(), display_name);
    let body = serde_json::to_vec_pretty(&pkg).context("离线事件包序列化失败")?;
    let file_name = format!("{}.json", ev.event_id);
    let mut written = 0usize;

    let local = data_dir.join("outbox");
    std::fs::create_dir_all(&local).with_context(|| format!("建目录失败：{}", local.display()))?;
    std::fs::write(local.join(&file_name), &body)
        .with_context(|| format!("写本地 outbox 失败：{file_name}"))?;
    written += 1;

    if let Some(folder) = sync_folder.map(str::trim).filter(|s| !s.is_empty()) {
        let inbox = Path::new(folder).join("inbox");
        if std::fs::create_dir_all(&inbox).is_ok() {
            match std::fs::write(inbox.join(&file_name), &body) {
                Ok(()) => written += 1,
                // 共享盘写失败很常见（断网/权限）：只降级，不报错拦保存。
                Err(e) => tracing::warn!("写共享目录失败（{e}），事件仍在本机 outbox 留档"),
            }
        } else {
            tracing::warn!("共享目录不可达：{folder}（本机 outbox 已留档）");
        }
    }
    Ok(written)
}

/// 从 `sync_folder/inbox/` 导入同事的离线事件包。
///
/// - `trusted`：只认 `peers.json` 里已信任的作者（TOFU——陌生人放进来的包
///   **拒绝并留原**，防止有人往共享盘里塞伪造数据）；
/// - `apply`：应用回调（worker 传 `P2pSync::apply_incoming`：内含幂等去重、
///   班级隔离、远端投影与预警重算触发）。`Ok(Some(_))`=新应用，`Ok(None)`=重复。
///
/// 成功与重复的文件移入 `imported/` 归档；失败（格式坏/验签不过/陌生作者/
/// 应用出错）**留在原地**等人工排查，绝不删除别人的数据。
pub async fn import_from_folder<F, Fut>(sync_folder: &Path, trusted: &PeerStore, mut apply: F) -> ImportReport
where
    F: FnMut(SignedEvent) -> Fut,
    Fut: std::future::Future<Output = Result<Option<i32>>>,
{
    let mut report = ImportReport::default();
    let inbox = sync_folder.join("inbox");
    let entries = match std::fs::read_dir(&inbox) {
        Ok(e) => e,
        // 共享目录不可达 = 通道 B 暂不可用：静默降级（本地照常），不打扰老师。
        Err(_) => return report,
    };

    let imported_dir = sync_folder.join("imported");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();

        // ── 1. 解析 ──
        let pkg: OutboxPackage = match std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            Some(p) => p,
            None => {
                report.rejected += 1;
                tracing::warn!(file = %name, "离线包不是合法 JSON，已留在原地待人工排查");
                continue;
            }
        };
        let ev = pkg.event;

        // ── 2. 版本 ──
        if pkg.format > PACKAGE_FORMAT {
            report.rejected += 1;
            tracing::warn!(file = %name, version = pkg.format, "离线包版本更新，请升级软件后重试");
            continue;
        }

        // ── 3. 验签（篡改/伪造在这里现形）──
        if !ev.verify() {
            report.rejected += 1;
            tracing::warn!(file = %name, author = %ev.author, "离线包验签失败，疑似篡改或伪造，已拒绝并留原地");
            continue;
        }

        // ── 4. 信任（TOFU：只认老师确认过的同事）──
        if !trusted.is_trusted(&ev.author) {
            report.rejected += 1;
            tracing::warn!(file = %name, author = %ev.author, "离线包作者不在信任名单，已拒绝（先在状态栏确认该同事）");
            continue;
        }

        // ── 5. 幂等应用 ──
        match apply(ev).await {
            Ok(Some(_)) => report.imported += 1,
            Ok(None) => report.duplicates += 1,
            Err(e) => {
                report.rejected += 1;
                tracing::warn!(file = %name, "离线包应用失败（{e:#}），已留在原地");
                continue;
            }
        }

        // ── 6. 归档（成功 + 重复都移走；同一目录树内 rename，不会跨盘）──
        if std::fs::create_dir_all(&imported_dir).is_ok() {
            if let Err(e) = std::fs::rename(&path, imported_dir.join(&name)) {
                tracing::warn!(file = %name, "归档离线包失败（{e}），下次会按幂等再处理一遍");
            }
        }
    }
    if report.total_seen() > 0 {
        tracing::info!(
            imported = report.imported,
            duplicates = report.duplicates,
            rejected = report.rejected,
            "离线事件包导入完成"
        );
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::p2p::identity::TeacherIdentity;
    use hub_p2p::EventPayload;
    use std::path::PathBuf;

    fn identity_in(dir: &Path) -> TeacherIdentity {
        TeacherIdentity::load_or_create(dir).expect("identity")
    }

    fn grade_payload(number: &str) -> EventPayload {
        EventPayload::Grade {
            student_id: format!("hw-五(3)-{number}"),
            assignment_id: "5".to_string(),
            score: 88.0,
            max_score: 100.0,
            subject: "Math".to_string(),
            work_type: "homework".to_string(),
        }
    }

    struct Env {
        _dir: tempfile::TempDir,
        data_dir: PathBuf,
        folder: PathBuf,
        store: PeerStore,
        alice: TeacherIdentity,
    }

    fn env() -> Env {
        let dir = tempfile::tempdir().expect("tmp");
        let data_dir = dir.path().join("data");
        let folder = dir.path().join("share");
        std::fs::create_dir_all(&folder).unwrap();
        let store = PeerStore::open(&data_dir);
        let alice = identity_in(&dir.path().join("alice"));
        // 张老师（alice）进信任名单。
        store
            .trust(&crate::p2p::peers::PeerRecord {
                node_id: alice.peer_id().to_string(),
                pubkey: hex::encode(alice.pub_key()),
                display_name: "张老师".to_string(),
                last_addr: String::new(),
                last_seen: chrono::Utc::now().to_rfc3339(),
                class_keys: vec!["五(3)".to_string()],
            })
            .unwrap();
        Env {
            _dir: dir,
            data_dir,
            folder,
            store,
            alice,
        }
    }

    /// 导出→导入往返：包能被验签、应用、归档。
    #[tokio::test]
    async fn test_export_then_import_roundtrip() {
        let e = env();
        let ev = e
            .alice
            .sign_event(grade_payload("20240101"))
            .expect("sign");

        // 未配置共享目录：只写本地留档。
        let n = export_event(&e.data_dir, None, &ev, "张老师").expect("export");
        assert_eq!(n, 1);
        assert!(e.data_dir.join("outbox").join(format!("{}.json", ev.event_id)).exists());

        // 配置共享目录：本地 + inbox 各一份。
        let n = export_event(&e.data_dir, Some(e.folder.to_str().unwrap()), &ev, "张老师")
            .expect("export");
        assert_eq!(n, 2);
        assert!(e.folder.join("inbox").join(format!("{}.json", ev.event_id)).exists());

        // 导入：新应用 1 条，文件归档。
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let mut run = move |ev: SignedEvent| {
            let seen = seen2.clone();
            async move {
                seen.lock().unwrap().push(ev.event_id);
                Ok(Some(3))
            }
        };
        let report = import_from_folder(&e.folder, &e.store, &mut run).await;
        assert_eq!(report.imported, 1);
        assert_eq!(report.duplicates, 0);
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(!e.folder.join("inbox").join(format!("{}.json", ev.event_id)).exists());
        assert!(e.folder.join("imported").join(format!("{}.json", ev.event_id)).exists());
    }

    /// 幂等：同一包导入两遍，第二遍全是重复、事件只应用一次。
    #[tokio::test]
    async fn test_import_is_idempotent() {
        let e = env();
        let ev = e.alice.sign_event(grade_payload("20240101")).expect("sign");
        export_event(&e.data_dir, Some(e.folder.to_str().unwrap()), &ev, "张老师").unwrap();

        let applies = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        // 闭包捕获 Arc 计数器（不借引用，绕开 HRTB 生命周期问题）。
        let counter = applies.clone();
        let mut run = move |_ev: SignedEvent| {
            let counter = counter.clone();
            async move {
                // 模拟 apply_incoming 的幂等闸门：第二次起返回 None。
                let n = {
                    let mut a = counter.lock().unwrap();
                    *a += 1;
                    *a
                };
                Ok(if n == 1 { Some(1) } else { None })
            }
        };
        let first = import_from_folder(&e.folder, &e.store, &mut run).await;
        assert_eq!(first.imported, 1);
        // 包已归档 → 再扫没有东西；就算有人把包又放回 inbox，幂等也会拦住。
        std::fs::rename(
            e.folder.join("imported").join(format!("{}.json", ev.event_id)),
            e.folder.join("inbox").join(format!("{}.json", ev.event_id)),
        )
        .unwrap();
        let second = import_from_folder(&e.folder, &e.store, &mut run).await;
        assert_eq!(second.imported, 0);
        assert_eq!(second.duplicates, 1);
        assert_eq!(*applies.lock().unwrap(), 2, "应用函数被调两次，但只有第一次生效");
    }

    /// 篡改检测：改了分数 → 验签失败 → 拒绝且**文件留在原地**（不销毁证据）。
    #[tokio::test]
    async fn test_tampered_package_rejected() {
        let e = env();
        let ev = e.alice.sign_event(grade_payload("20240101")).expect("sign");
        export_event(&e.data_dir, Some(e.folder.to_str().unwrap()), &ev, "张老师").unwrap();

        let inbox_file = e.folder.join("inbox").join(format!("{}.json", ev.event_id));
        // 恶意把 88 分改成 98 分。
        let raw = std::fs::read_to_string(&inbox_file).unwrap();
        let tampered = raw.replace("88.0", "98.0");
        std::fs::write(&inbox_file, tampered).unwrap();

        let report = import_from_folder(&e.folder, &e.store, |_| async { Ok(Some(1)) }).await;
        assert_eq!(report.rejected, 1, "篡改包必须被拒绝");
        assert_eq!(report.imported, 0);
        assert!(inbox_file.exists(), "被拒的包必须留在原地");
    }

    /// 陌生作者：签名自洽但不在信任名单 → 拒绝（TOFU 闸门对文件通道同样有效）。
    #[tokio::test]
    async fn test_untrusted_author_rejected() {
        let e = env();
        let mallory = identity_in(&e._dir.path().join("mallory"));
        let ev = mallory.sign_event(grade_payload("20240101")).expect("sign");
        export_event(&e.data_dir, Some(e.folder.to_str().unwrap()), &ev, "不认识的人").unwrap();

        let report = import_from_folder(&e.folder, &e.store, |_| async { Ok(Some(1)) }).await;
        assert_eq!(report.rejected, 1, "陌生作者的包必须拒绝");
        assert_eq!(report.imported, 0);
        assert!(
            e.folder.join("inbox").join(format!("{}.json", ev.event_id)).exists(),
            "拒收的包留在原地，等老师信任该同事后再试"
        );
    }
}
