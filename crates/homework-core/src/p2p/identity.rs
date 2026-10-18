//! 教师身份：本机长期 Ed25519 密钥 + 事件签名/验签。
//!
//! 为什么必须有它：P2P 链路的 QUIC/Noise 只保证**链路**加密，保证不了**身份**——
//! 同一个局域网里任何人都能连上、都能广播。事件用作者私钥签名，配合事件内嵌公钥与
//! `author`(PeerId) 的绑定，别人才无法伪造"这是张老师发的成绩"。
//!
//! 密钥落盘在 `./data/identity.key`（首次启动生成，之后复用），重启后 PeerId 不变：
//! 否则每次重启都换一个新身份，对端眼里的"同事"就断了，离线补齐与名册都对不上。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hub_p2p::{EventPayload, SignedEvent};

/// 身份密钥文件名（相对数据目录）。
pub const IDENTITY_FILE: &str = "identity.key";
/// hub-core 的 JWT 密钥文件名（release 构建下 hub-core 要求必须显式提供）。
pub const SECRET_FILE: &str = "hub_secret";

/// 本机老师身份。
///
/// 私钥只在结构体内部，不提供 getter；对外只暴露公钥、PeerId 与签名能力。
pub struct TeacherIdentity {
    keypair: libp2p_identity::Keypair,
    pub_key: Vec<u8>,
    peer_id: String,
    /// 密钥文件路径（用于日志与轮换提示）。
    path: PathBuf,
}

impl TeacherIdentity {
    /// 读取 `dir/identity.key`；不存在则生成一份并落盘（0600）。
    ///
    /// 文件内容是 protobuf 编码的 Ed25519 keypair 的 hex（与 hub-p2p 的
    /// `HUB_P2P_KEY_HEX` 同一编码，便于排障时手工注入）。
    ///
    /// 文件坏了（半截写入、被文本编辑器改过、hex 长度奇数……）**不报错**：
    /// 备份成 `identity.key.corrupt` 后重新生成——宁可换一个新身份，
    /// 也不能让老师双击 exe 打不开软件。
    pub fn load_or_create(dir: &Path) -> Result<Self> {
        let path = dir.join(IDENTITY_FILE);
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let hex_key = raw.trim();
            if !hex_key.is_empty() {
                let parsed = hex::decode(hex_key)
                    .ok()
                    .and_then(|bytes| libp2p_identity::Keypair::from_protobuf_encoding(&bytes).ok());
                match parsed {
                    Some(kp) => {
                        tracing::info!(
                            peer = %kp.public().to_peer_id(),
                            path = %path.display(),
                            "已加载本机 P2P 身份"
                        );
                        return Ok(Self::from_keypair(kp, path));
                    }
                    None => {
                        let bak = path.with_extension("key.corrupt");
                        let _ = std::fs::rename(&path, &bak);
                        tracing::warn!(
                            path = %path.display(),
                            backup = %bak.display(),
                            "identity.key 损坏（不是合法 hex 或不是 Ed25519 密钥），已备份并重新生成"
                        );
                    }
                }
            }
        }

        let kp = libp2p_identity::Keypair::generate_ed25519();
        write_secret_file(&path, &hex::encode(kp.to_protobuf_encoding()?))
            .with_context(|| format!("写入身份密钥失败：{}", path.display()))?;
        tracing::info!(
            peer = %kp.public().to_peer_id(),
            path = %path.display(),
            "首次启动：已生成并保存本机 P2P 身份"
        );
        Ok(Self::from_keypair(kp, path))
    }

    fn from_keypair(keypair: libp2p_identity::Keypair, path: PathBuf) -> Self {
        let pub_key = keypair.public().encode_protobuf();
        let peer_id = keypair.public().to_peer_id().to_string();
        Self {
            keypair,
            pub_key,
            peer_id,
            path,
        }
    }

    /// 交给 hub-p2p 组装 swarm 用的密钥。
    pub fn keypair(&self) -> libp2p_identity::Keypair {
        self.keypair.clone()
    }

    /// 作者公钥（protobuf 编码，随 `SignedEvent` 一起广播供对端验签）。
    pub fn pub_key(&self) -> &[u8] {
        &self.pub_key
    }

    /// 本机 PeerId（身份标识，记日志/名册用）。
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// 密钥文件位置。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 短指纹（状态栏/日志里认人用，取 PeerId 前 12 位）。
    pub fn fingerprint(&self) -> String {
        self.peer_id.chars().take(12).collect()
    }

    /// 构造并签名一条事件。
    pub fn sign_event(&self, payload: EventPayload) -> Result<SignedEvent> {
        // `SignedEvent::new` 现在返回 `hub_p2p_types::Result`（轻量错误类型），
        // 经 `anyhow::Error::from`（blanket impl）转成本 crate 的 `anyhow::Result`。
        SignedEvent::new(payload, &self.keypair).map_err(anyhow::Error::from)
    }

    /// 验签：任何节点都能校验（公钥与签名都在事件里）。
    ///
    /// 与本人身份无关，所以是关联函数而非方法。失败一律返回 false，不 panic。
    pub fn verify_event(ev: &SignedEvent) -> bool {
        ev.verify()
    }
}

/// 保证 hub-core 的 JWT 密钥存在：`dir/hub_secret`，缺则生成并落盘。
///
/// release 构建下 `hub_core::auth::jwt_secret()` 在环境变量缺失时会直接报错；
/// 本机 P2P 场景没人会去配环境变量，所以由程序首启生成一份并注入。
/// 已有环境变量（正式部署）优先，不覆盖。
pub fn ensure_hub_secret(dir: &Path) -> Result<String> {
    if let Ok(v) = std::env::var("HUB_JWT_SECRET") {
        if !v.trim().is_empty() {
            return Ok(v);
        }
    }
    let path = dir.join(SECRET_FILE);
    let secret = match std::fs::read_to_string(&path) {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => {
            // 两个 UUIDv4（OS 随机源）拼成 64 位 hex，做本机 JWT 密钥足够。
            let s = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            write_secret_file(&path, &s)?;
            tracing::info!(path = %path.display(), "首次启动：已生成本机 hub_secret");
            s
        }
    };
    // edition 2021 下 set_var 是安全的（2024 才变 unsafe）。
    std::env::set_var("HUB_JWT_SECRET", &secret);
    Ok(secret)
}

/// 写文件并尽量收紧权限。
///
/// - Unix：`0600`（仅属主可读写），密钥不该给同机其他用户看；
/// - Windows：NTFS 走 `./data` 目录继承的 ACL（默认只有本用户可访问），
///   这里额外标记为隐藏 + 提示，避免误同步到网盘/群里。
fn write_secret_file(path: &Path, content: &str) -> Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建数据目录失败：{}", parent.display()))?;
    }
    let mut f = std::fs::File::create(path)
        .with_context(|| format!("创建密钥文件失败：{}", path.display()))?;
    f.write_all(content.as_bytes())?;
    f.write_all(b"\n")?;
    f.flush()?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perm = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(path, perm)
            .with_context(|| format!("设置 0600 权限失败：{}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        // Windows：NTFS 没有 0600，访问控制走 `./data` 目录继承的 ACL
        // （默认仅本用户可读写）。这里不做无效的 set_permissions，
        // 只提示一句，避免"以为设了权限其实没设"。
        tracing::debug!(
            path = %path.display(),
            "Windows 下密钥依赖目录 ACL 保护，请勿把 data 目录同步到网盘或分享给他人"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_identity_roundtrip_and_stable_peer_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = TeacherIdentity::load_or_create(dir.path()).expect("create");
        // 二次加载必须复用同一身份（重启后 PeerId 不变）。
        let b = TeacherIdentity::load_or_create(dir.path()).expect("reload");
        assert_eq!(a.peer_id(), b.peer_id(), "重复加载应得到同一 PeerId");
        assert!(dir.path().join(IDENTITY_FILE).exists());

        // 签名可被任何人验签通过。
        let ev = a
            .sign_event(EventPayload::Grade {
                student_id: "hw-五(3)-001".into(),
                assignment_id: "12".into(),
                score: 88.0,
                max_score: 100.0,
                subject: "Math".into(),
                work_type: "regular".into(),
            })
            .expect("sign");
        assert!(TeacherIdentity::verify_event(&ev));

        // 篡改分数 → 验签失败。
        let mut tampered = ev.clone();
        tampered.payload = EventPayload::Grade {
            student_id: "hw-五(3)-001".into(),
            assignment_id: "12".into(),
            score: 100.0,
            max_score: 100.0,
            subject: "Math".into(),
            work_type: "regular".into(),
        };
        assert!(!TeacherIdentity::verify_event(&tampered), "篡改必须被拒");
    }

    #[test]
    fn test_corrupt_key_file_regenerates_without_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(IDENTITY_FILE);
        std::fs::write(&path, "not-a-hex-key").expect("write junk");
        let id = TeacherIdentity::load_or_create(dir.path()).expect("应自愈");
        assert!(path.exists(), "损坏文件应被替换为新密钥");
        assert!(dir.path().join("identity.key.corrupt").exists(), "损坏文件应留档");
        // 覆盖后再次加载仍是稳定身份。
        let again = TeacherIdentity::load_or_create(dir.path()).expect("reload");
        assert_eq!(id.peer_id(), again.peer_id());
    }

    #[test]
    fn test_hub_secret_generated_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::env::remove_var("HUB_JWT_SECRET");
        let s1 = ensure_hub_secret(dir.path()).expect("gen");
        let s2 = ensure_hub_secret(dir.path()).expect("reuse");
        assert_eq!(s1, s2, "同一台机器上 hub_secret 必须稳定");
        assert!(s1.len() >= 32, "密钥长度不足：{}", s1.len());
    }
}
