//! # 同事信任列表：`peers.json`（信任）/ `pending_peers.json`（待确认）
//!
//! 学校没有 CA、没有管理员，同事之间的信任只能靠 **TOFU**（Trust On First Use，
//! 和 SSH 的 `known_hosts` 一个思路）：
//!
//! 1. 扫描/握手发现一位同事 → 用它的 Ed25519 公钥（`node_id` = PeerId，由公钥自认证导出）
//!    查本机信任列表；
//! 2. **已信任** → 直接连，开始同步；
//! 3. **陌生** → 不自动信任，记入 `pending_peers.json`，状态栏提示"发现新同事，是否信任？"；
//!    老师点确认 → 移入 `peers.json`，下次见面直接同步；
//! 4. 超过 30 天没见的信任记录 → 归档到 `inactive_peers.json`（名单不无限膨胀）。
//!
//! ## 安全边界（务必清楚）
//! - 握手通道（TCP 4001）是**明文 JSON**：它只承载"我是谁"的元数据，不承载学生数据；
//! - 学生数据走 libp2p Noise 加密 + Ed25519 事件签名，任何人伪造不了别人的成绩；
//! - TOFU 首次接触即钉住公钥：之后有人冒名（换了密钥）会表现为"陌生 peer"，需重新确认
//!   ——老师看到不认识的同事名就应拒绝。真正的防线是**老师的确认动作**，不是网络。

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// 信任列表文件（相对数据目录）。
pub const PEERS_FILE: &str = "peers.json";
/// 待确认名单（TOFU）。
pub const PENDING_FILE: &str = "pending_peers.json";
/// 长期未见的信任记录归档。
pub const INACTIVE_FILE: &str = "inactive_peers.json";
/// 超过这么多天没见，就归档。
pub const PRUNE_DAYS: i64 = 30;

/// 一条同事记录（信任列表与待确认名单共用同一结构）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerRecord {
    /// PeerId（由 Ed25519 公钥自认证导出，跨机器稳定，也是 libp2p 层的信任主键）。
    pub node_id: String,
    /// Ed25519 公钥（protobuf 编码的 hex）。
    pub pubkey: String,
    /// 老师昵称（握手时对方自报）。
    #[serde(default)]
    pub display_name: String,
    /// 最后一次见到的 libp2p 地址（multiaddr），启动时先直连它，快于全网扫描。
    #[serde(default)]
    pub last_addr: String,
    /// 最后一次见到的时间（RFC3339）。
    #[serde(default)]
    pub last_seen: String,
    /// 对方教哪些班（班级同步键）。
    #[serde(default)]
    pub class_keys: Vec<String>,
}

/// 同事名册：`peers.json`（信任）+ `pending_peers.json`（待确认）。
///
/// 所有写操作都是 **读全量 → 改 → 原子替换**（临时文件 + rename），
/// 中途断电不会留下半份 JSON。
#[derive(Debug, Clone)]
pub struct PeerStore {
    trusted_path: PathBuf,
    pending_path: PathBuf,
    inactive_path: PathBuf,
}

impl PeerStore {
    /// 打开名册（文件不存在就是空名单，首次使用合法）。
    pub fn open(dir: &Path) -> Self {
        Self {
            trusted_path: dir.join(PEERS_FILE),
            pending_path: dir.join(PENDING_FILE),
            inactive_path: dir.join(INACTIVE_FILE),
        }
    }

    // ---------- 读 ----------

    /// 全部已信任同事。
    pub fn trusted(&self) -> Vec<PeerRecord> {
        self.read_list(&self.trusted_path)
    }

    /// 全部待确认（TOFU）同事。
    pub fn pending(&self) -> Vec<PeerRecord> {
        self.read_list(&self.pending_path)
    }

    /// 某个 node_id 是否已信任。
    pub fn is_trusted(&self, node_id: &str) -> bool {
        self.trusted().iter().any(|p| p.node_id == node_id)
    }

    /// 已信任同事的 PeerId 集合（喂给 libp2p 的信任闸门）。
    pub fn trusted_peer_ids(&self) -> BTreeSet<String> {
        self.trusted().into_iter().map(|p| p.node_id).collect()
    }

    // ---------- 写 ----------

    /// **信任**一位待确认同事：从 pending 移除、写入 trusted。
    ///
    /// 返回 `true` 表示这次调用真的改变了名单（幂等：重复确认返回 false）。
    pub fn trust(&self, rec: &PeerRecord) -> Result<bool> {
        let mut pending = self.pending();
        let before = pending.len();
        pending.retain(|p| p.node_id != rec.node_id);
        if pending.len() == before && self.is_trusted(&rec.node_id) {
            return Ok(false);
        }
        self.write_list(&self.pending_path, &pending)?;

        let mut trusted = self.trusted();
        trusted.retain(|p| p.node_id != rec.node_id);
        trusted.push(rec.clone());
        self.write_list(&self.trusted_path, &trusted)?;
        Ok(true)
    }

    /// 记录/刷新一位已信任同事的"最后一次见到"（地址变了就跟着更新）。
    pub fn touch_trusted(&self, rec: &PeerRecord) -> Result<()> {
        let mut trusted = self.trusted();
        match trusted.iter_mut().find(|p| p.node_id == rec.node_id) {
            Some(p) => {
                p.last_seen = rec.last_seen.clone();
                p.display_name = rec.display_name.clone();
                p.class_keys = rec.class_keys.clone();
                if !rec.last_addr.is_empty() {
                    p.last_addr = rec.last_addr.clone();
                }
            }
            // 还不在名单里（比如对方先拨号连上了我们）→ 直接收编。
            None => trusted.push(rec.clone()),
        }
        self.write_list(&self.trusted_path, &trusted)
    }

    /// 把一位陌生同事记入待确认名单（TOFU 第一步）。
    ///
    /// 返回 `true` 表示这是**第一次**见到它（UI 该弹提示）；重复见到只刷新字段。
    pub fn record_pending(&self, rec: &PeerRecord) -> Result<bool> {
        if self.is_trusted(&rec.node_id) {
            return Ok(false);
        }
        let mut pending = self.pending();
        let is_new = !pending.iter().any(|p| p.node_id == rec.node_id);
        pending.retain(|p| p.node_id != rec.node_id);
        pending.push(rec.clone());
        self.write_list(&self.pending_path, &pending)?;
        Ok(is_new)
    }

    /// 老师拒绝了一位待确认同事：从 pending 移除（下次见到会再次询问）。
    pub fn dismiss_pending(&self, node_id: &str) -> Result<()> {
        let mut pending = self.pending();
        pending.retain(|p| p.node_id != node_id);
        self.write_list(&self.pending_path, &pending)
    }

    /// 把超过 [`PRUNE_DAYS`] 天没见的信任记录归档到 `inactive_peers.json`。
    ///
    /// 归档不是删除：同事休完长假回来，老师重新确认一次即可。
    /// 时间戳解析不了的记录不归档（宁可多留，不误删）。
    pub fn prune(&self) -> Result<usize> {
        let mut trusted = self.trusted();
        let cutoff = chrono::Utc::now() - chrono::Duration::days(PRUNE_DAYS);
        let mut archived = self.read_list(&self.inactive_path);
        let mut moved = 0usize;
        trusted.retain(|p| {
            let stale = chrono::DateTime::parse_from_rfc3339(&p.last_seen)
                .map(|t| t.with_timezone(&chrono::Utc) < cutoff)
                .unwrap_or(false);
            if stale {
                archived.push(p.clone());
                moved += 1;
            }
            !stale
        });
        if moved > 0 {
            self.write_list(&self.trusted_path, &trusted)?;
            self.write_list(&self.inactive_path, &archived)?;
        }
        Ok(moved)
    }

    // ---------- 内部 ----------

    fn read_list(&self, path: &Path) -> Vec<PeerRecord> {
        match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|e| {
                tracing::warn!(path = %path.display(), err = %e, "同事名单解析失败（按空名单处理）");
                Vec::new()
            }),
            Err(_) => Vec::new(), // 文件不存在 = 空名单（首次使用合法）
        }
    }

    /// 原子写：先写 `*.tmp` 再 rename，避免半份 JSON。
    fn write_list(&self, path: &Path, list: &[PeerRecord]) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("创建目录失败：{}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(list).context("序列化同事名单失败")?;
        let tmp = path.with_extension("json.tmp");
        {
            let mut f = std::fs::File::create(&tmp)
                .with_context(|| format!("创建临时文件失败：{}", tmp.display()))?;
            f.write_all(json.as_bytes())?;
            f.flush()?;
        }
        std::fs::rename(&tmp, path)
            .with_context(|| format!("替换名单失败：{}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(node_id: &str, name: &str, seen_days_ago: i64) -> PeerRecord {
        PeerRecord {
            node_id: node_id.to_string(),
            pubkey: format!("pub-{node_id}"),
            display_name: name.to_string(),
            last_addr: "/ip4/192.168.1.50/tcp/4002".to_string(),
            last_seen: (chrono::Utc::now() - chrono::Duration::days(seen_days_ago)).to_rfc3339(),
            class_keys: vec!["五(3)".to_string()],
        }
    }

    #[test]
    fn test_tofu_flow_pending_then_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let store = PeerStore::open(dir.path());
        let r = rec("12D3KooA", "张老师", 0);

        // 首次见到：进 pending，返回 true（UI 该提示）。
        assert!(store.record_pending(&r).unwrap());
        assert!(!store.is_trusted("12D3KooA"));
        assert_eq!(store.pending().len(), 1);

        // 重复见到：不重复提示。
        assert!(!store.record_pending(&r).unwrap());

        // 老师确认：进 trusted、退出 pending。
        assert!(store.trust(&r).unwrap());
        assert!(store.is_trusted("12D3KooA"));
        assert!(store.pending().is_empty());
        // 幂等确认。
        assert!(!store.trust(&r).unwrap());

        // 拒绝：从 pending 移除。
        let other = rec("12D3KooB", "陌生人", 0);
        assert!(store.record_pending(&other).unwrap());
        store.dismiss_pending("12D3KooB").unwrap();
        assert!(store.pending().is_empty());
    }

    #[test]
    fn test_touch_updates_last_seen_and_addr() {
        let dir = tempfile::tempdir().unwrap();
        let store = PeerStore::open(dir.path());
        store.trust(&rec("12D3KooA", "张老师", 10)).unwrap();

        // 同事换了 IP：touch 之后 last_addr 跟着走。
        let mut moved = rec("12D3KooA", "张老师", 0);
        moved.last_addr = "/ip4/192.168.1.99/tcp/4002".to_string();
        store.touch_trusted(&moved).unwrap();

        let listed = store.trusted();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].last_addr, "/ip4/192.168.1.99/tcp/4002");
        assert_eq!(listed[0].display_name, "张老师");
    }

    #[test]
    fn test_prune_archives_stale_peers() {
        let dir = tempfile::tempdir().unwrap();
        let store = PeerStore::open(dir.path());
        store.trust(&rec("12D3KooOld", "退休老师", 40)).unwrap();
        store.trust(&rec("12D3KooNew", "在职老师", 1)).unwrap();

        assert_eq!(store.prune().unwrap(), 1);
        let left = store.trusted();
        assert_eq!(left.len(), 1, "只归档超 30 天没见的");
        assert_eq!(left[0].node_id, "12D3KooNew");
        assert_eq!(store.read_list(&dir.path().join(INACTIVE_FILE)).len(), 1);

        // 没有过期的再次 prune 是 no-op。
        assert_eq!(store.prune().unwrap(), 0);
    }

    #[test]
    fn test_trusted_peer_ids_for_gate() {
        let dir = tempfile::tempdir().unwrap();
        let store = PeerStore::open(dir.path());
        store.trust(&rec("12D3KooA", "张老师", 0)).unwrap();
        store.trust(&rec("12D3KooB", "李老师", 0)).unwrap();
        let ids = store.trusted_peer_ids();
        assert!(ids.contains("12D3KooA") && ids.contains("12D3KooB"));
        assert_eq!(ids.len(), 2);
    }

    #[test]
    fn test_broken_json_is_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PEERS_FILE), "{这不是json").unwrap();
        let store = PeerStore::open(dir.path());
        assert!(store.trusted().is_empty(), "坏文件按空名单处理，不 panic");
        // 而且下一次写会把它修复成合法 JSON。
        store.trust(&rec("12D3KooA", "张老师", 0)).unwrap();
        assert_eq!(store.trusted().len(), 1);
    }
}
