//! # 认证：配对密钥 + 签名挑战（规格 §6）
//!
//! **同网段 = 任何设备都能连**，所以认证不是可选项。
//! 规格明确「不用明文密码：局域网抓包太容易」，改用 Ed25519 签名挑战。
//!
//! ## 流程（规格 §6「首次配对流程」）
//!
//! ```text
//! 1. 电脑端生成临时配对码 + 二维码（含 server 公钥与地址）     ← discovery/S3
//! 2. 手机端扫码 → 拿到地址
//! 3. 双方签名挑战（nonce 签名，防重放）                        ← 本模块
//! 4. 认证通过，双方持久化密钥，后续免确认                       ← PairingStore
//! ```
//!
//! 线上三步（`do_handshake` 负责编排）：
//!
//! ```text
//! Client ── Hello{version, pubkey} ──▶ Server
//!         ◀── Challenge{nonce} ──────      （服务端现生成，一次性）
//! Client ── Auth{sig = Sign(nonce)} ──▶    （客户端私钥签）
//!         ◀── AuthOk{teacher_id} ─────     或 AuthFail{reason}
//! ```
//!
//! ## 三条红线
//!
//! 1. **未配对设备只握手，不返回任何业务数据**（规格 §6）。
//!    服务端在 `AuthOk` 之前绝不吐 `SyncResp`。
//! 2. **`teacher_id` 由服务端从配对表查出**，绝不采信客户端传入的值
//!    （规格 §6；提示词 §6 同一条）。
//! 3. **nonce 一次性**：重复使用的 nonce 直接拒（防重放）。
//!    服务端用「已见 nonce 集合」判重，集合有上限，满了按插入序淘汰最旧的。

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use libp2p_identity::{Keypair, PublicKey};

/// 握手超时（规格 §5：10s，防半开连接占资源）。
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// nonce 长度（字节）。16 字节 = 128 bit，足够防重放。
pub const NONCE_LEN: usize = 16;

/// 已见 nonce 的记忆上限。够覆盖握手并发，又不会无限涨（规格 §12 的
/// 「30 分钟循环后内存/fd/连接数不增长」）。
const MAX_SEEN_NONCES: usize = 256;

/// 认证错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// 公钥未配对 —— 未配对设备，只握手不返数据。
    #[error("device not paired: {0}")]
    NotPaired(String),

    /// 签名校验失败（伪造 / 篡改 / 用错密钥）。
    #[error("signature verification failed")]
    BadSignature,

    /// nonce 重放（见过的一次性挑战又被提交）。
    #[error("nonce replay detected")]
    NonceReplay,

    /// 协议版本不匹配（规格 §10：致命，提示升级）。
    #[error("protocol version mismatch: client={client} server={server}")]
    VersionMismatch { client: u32, server: u32 },

    /// 持久化失败（配对表读写）。
    #[error("pairing store error: {0}")]
    Store(String),

    /// 超时（握手 10s 内没完成）。
    #[error("handshake timeout")]
    Timeout,
}

impl AuthError {
    /// 是否是**致命错误**（不重试，提示用户）。
    ///
    /// 规格 §4.1：「致命错误不重试：认证失败、协议版本不匹配、证书/签名错误」。
    /// `NotPaired` 也是致命的——重连不会让设备突然变成已配对，
    /// 只会无限重试浪费时间；应提示用户重新扫码配对。
    pub fn is_fatal(&self) -> bool {
        !matches!(self, AuthError::Timeout | AuthError::Store(_))
    }
}

// ───────────────────────────── 端口 ─────────────────────────────

/// 配对存储端口。
///
/// ⚠️ 刻意不引 rusqlite：那会拉 `libsqlite3-sys`，与桌面端 sqlx 的
/// `libsqlite3-sys 0.26` 符号冲突（同一二进制不能共存 `sqlite3` 符号，
/// 本项目历史上真实踩过）。实现方用 fjall（移动）或 sqlx（桌面）皆可。
///
/// ⚠️ 用 `#[async_trait]` 而非 native async fn：本 trait 的方法会在
/// `tokio::spawn` 的 task 里被 await（见 `server::handle_conn`），必须返回
/// `Send` future——native async fn in trait 不保证这一点。
#[async_trait]
pub trait PairingStore: Send + Sync {
    /// 按公钥查配对，返回归属的 `teacher_id`；未配对返回 `Ok(None)`。
    async fn teacher_of(&self, pubkey: &[u8]) -> Result<Option<i32>, AuthError>;

    /// 新增一条配对（首次扫码后调用，幂等）。
    async fn add_pairing(&self, pubkey: &[u8], teacher_id: i32) -> Result<(), AuthError>;

    /// 列出全部配对（诊断/「已配对设备」UI 用）。
    async fn list_pairings(&self) -> Result<Vec<(Vec<u8>, i32)>, AuthError>;
}

// ───────────────────────────── 服务端认证器 ─────────────────────────────

/// 服务端认证器：验挑战签名。
pub struct ServerAuthenticator<S: PairingStore> {
    store: S,
    /// 协议版本（不匹配即致命）。
    version: u32,
    /// 已见 nonce（判重放）。`Mutex` 足够：临界区极短，无 await。
    seen: Mutex<VecDeque<Vec<u8>>>,
}

impl<S: PairingStore> ServerAuthenticator<S> {
    pub fn new(store: S, version: u32) -> Self {
        Self {
            store,
            version,
            seen: Mutex::new(VecDeque::with_capacity(MAX_SEEN_NONCES)),
        }
    }

    /// 生成一个一次性 nonce（挑战）。
    ///
    /// 用 `rand` 填 16 字节；同时登记进「已见」集合，
    /// 客户端若拿旧 nonce 来签会被 [`ServerAuthenticator::verify`] 拒。
    pub fn new_nonce(&self) -> Vec<u8> {
        let mut nonce = vec![0u8; NONCE_LEN];
        rand::Rng::fill(&mut rand::thread_rng(), &mut nonce[..]);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= MAX_SEEN_NONCES {
            seen.pop_front(); // 淘汰最旧的，集合不无限涨
        }
        seen.push_back(nonce.clone());
        nonce
    }

    /// 校验 `Hello` 里的版本号。
    pub fn check_version(&self, client: u32) -> Result<(), AuthError> {
        if client != self.version {
            return Err(AuthError::VersionMismatch {
                client,
                server: self.version,
            });
        }
        Ok(())
    }

    /// 验一次挑战：公钥 → 是否配对 → nonce 是否重放 → 签名是否有效。
    ///
    /// 顺序有意如此：**先判配对再验签**。未配对设备的签名再对也不该放行
    /// （规格 §6：只握手，不返数据）。
    pub async fn verify(
        &self,
        pubkey_bytes: &[u8],
        nonce: &[u8],
        sig: &[u8],
    ) -> Result<i32, AuthError> {
        // 1) 配对查询 —— 未配对直接拒
        let teacher_id = self
            .store
            .teacher_of(pubkey_bytes)
            .await?
            .ok_or_else(|| AuthError::NotPaired("公钥不在配对表".into()))?;

        // 2) nonce 重放检查（必须是本服务端发过且未被消费的）
        {
            let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            if !seen.iter().any(|n| n.as_slice() == nonce) {
                return Err(AuthError::NonceReplay);
            }
            // 消费掉：一次性
            if let Some(pos) = seen.iter().position(|n| n.as_slice() == nonce) {
                seen.remove(pos);
            }
        }

        // 3) 还原公钥并验签
        let pubkey = PublicKey::try_decode_protobuf(pubkey_bytes)
            .map_err(|_| AuthError::BadSignature)?;
        if !pubkey.verify(nonce, sig) {
            return Err(AuthError::BadSignature);
        }

        Ok(teacher_id)
    }

    /// 注册新配对（首次扫码后由电脑端调用）。
    pub async fn register(&self, pubkey: &[u8], teacher_id: i32) -> Result<(), AuthError> {
        self.store.add_pairing(pubkey, teacher_id).await
    }
}

// ───────────────────────────── 客户端认证器 ─────────────────────────────

/// 客户端认证器：签挑战。
pub struct ClientAuthenticator {
    keypair: Keypair,
    version: u32,
}

impl ClientAuthenticator {
    pub fn new(keypair: Keypair, version: u32) -> Self {
        Self { keypair, version }
    }

    /// 从现有密钥对造（扫码配对时由调用方传入）。
    pub fn from_keypair(keypair: Keypair) -> Self {
        Self::new(keypair, crate::PROTOCOL_VERSION)
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// 自己的公钥（protobuf 编码，随 `Hello` 发出）。
    pub fn pubkey_bytes(&self) -> Vec<u8> {
        self.keypair.public().encode_protobuf()
    }

    /// 对 nonce 签名，返回 `(签名, 公钥)`。
    pub async fn sign_nonce(&self, nonce: &[u8]) -> Result<(Vec<u8>, Vec<u8>), AuthError> {
        let sig = self
            .keypair
            .sign(nonce)
            .map_err(|_| AuthError::BadSignature)?;
        Ok((sig, self.pubkey_bytes()))
    }
}

// ───────────────────────────── 握手编排（两端共用） ─────────────────────────────

/// 握手结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandshakeOutcome {
    /// 认证通过，`teacher_id` 由**服务端**从配对表查出。
    Authenticated { teacher_id: i32 },
}

/// 时间戳助手（心跳 `ts` 用；单调性不重要，对端只回显）。
pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 内存配对表（测试用）。
    struct MemStore {
        pairs: Mutex<Vec<(Vec<u8>, i32)>>,
    }

    impl MemStore {
        fn new() -> Self {
            Self {
                pairs: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl PairingStore for MemStore {
        async fn teacher_of(&self, pubkey: &[u8]) -> Result<Option<i32>, AuthError> {
            let g = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
            Ok(g.iter().find(|(p, _)| p == pubkey).map(|(_, t)| *t))
        }
        async fn add_pairing(&self, pubkey: &[u8], teacher_id: i32) -> Result<(), AuthError> {
            let mut g = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
            if !g.iter().any(|(p, _)| p == pubkey) {
                g.push((pubkey.to_vec(), teacher_id));
            }
            Ok(())
        }
        async fn list_pairings(&self) -> Result<Vec<(Vec<u8>, i32)>, AuthError> {
            Ok(self
                .pairs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone())
        }
    }

    fn kp() -> Keypair {
        Keypair::generate_ed25519()
    }

    #[tokio::test]
    async fn paired_device_authenticates() {
        let store = MemStore::new();
        let key = kp();
        let pubkey = key.public().encode_protobuf();
        store.add_pairing(&pubkey, 7).await.unwrap();

        let auth = ServerAuthenticator::new(store, crate::PROTOCOL_VERSION);
        let nonce = auth.new_nonce();
        let sig = key.sign(&nonce).unwrap();

        let tid = auth.verify(&pubkey, &nonce, &sig).await.unwrap();
        assert_eq!(tid, 7, "teacher_id 应由服务端从配对表查出");
    }

    #[tokio::test]
    async fn unpaired_device_is_rejected() {
        // 规格 §6：未配对设备只握手，不返回任何业务数据
        let auth = ServerAuthenticator::new(MemStore::new(), crate::PROTOCOL_VERSION);
        let key = kp();
        let pubkey = key.public().encode_protobuf();
        let nonce = auth.new_nonce();
        let sig = key.sign(&nonce).unwrap();

        let err = auth.verify(&pubkey, &nonce, &sig).await.unwrap_err();
        assert!(matches!(err, AuthError::NotPaired(_)), "实际 {err:?}");
        assert!(err.is_fatal(), "未配对是致命的——重连不会让它变已配对");
    }

    #[tokio::test]
    async fn wrong_signature_is_rejected() {
        let store = MemStore::new();
        let key = kp();
        let pubkey = key.public().encode_protobuf();
        store.add_pairing(&pubkey, 1).await.unwrap();

        let auth = ServerAuthenticator::new(store, crate::PROTOCOL_VERSION);
        let nonce = auth.new_nonce();
        // 用另一把钥匙签
        let other = kp();
        let bad_sig = other.sign(&nonce).unwrap();

        let err = auth.verify(&pubkey, &nonce, &bad_sig).await.unwrap_err();
        assert!(matches!(err, AuthError::BadSignature), "实际 {err:?}");
        assert!(err.is_fatal());
    }

    #[tokio::test]
    async fn nonce_replay_is_rejected() {
        let store = MemStore::new();
        let key = kp();
        let pubkey = key.public().encode_protobuf();
        store.add_pairing(&pubkey, 1).await.unwrap();

        let auth = ServerAuthenticator::new(store, crate::PROTOCOL_VERSION);
        let nonce = auth.new_nonce();
        let sig = key.sign(&nonce).unwrap();

        // 第一次成功
        assert!(auth.verify(&pubkey, &nonce, &sig).await.is_ok());
        // 同一个 nonce 再提交 → 重放
        let err = auth.verify(&pubkey, &nonce, &sig).await.unwrap_err();
        assert!(matches!(err, AuthError::NonceReplay), "实际 {err:?}");
        assert!(err.is_fatal());
    }

    #[tokio::test]
    async fn nonce_from_another_server_is_rejected() {
        // 攻击者拿 A 服务端发的 nonce 去问 B 服务端
        let store = MemStore::new();
        let key = kp();
        let pubkey = key.public().encode_protobuf();
        store.add_pairing(&pubkey, 1).await.unwrap();

        let a = ServerAuthenticator::new(store, crate::PROTOCOL_VERSION);
        let b = ServerAuthenticator::new(MemStore::new(), crate::PROTOCOL_VERSION);
        b.register(&pubkey, 1).await.unwrap();

        let nonce = a.new_nonce(); // A 发的
        let sig = key.sign(&nonce).unwrap();
        let err = b.verify(&pubkey, &nonce, &sig).await.unwrap_err();
        assert!(matches!(err, AuthError::NonceReplay), "实际 {err:?}");
    }

    #[tokio::test]
    async fn version_mismatch_is_fatal() {
        let auth = ServerAuthenticator::new(MemStore::new(), crate::PROTOCOL_VERSION);
        let err = auth.check_version(999).unwrap_err();
        assert!(
            matches!(err, AuthError::VersionMismatch { .. }),
            "实际 {err:?}"
        );
        assert!(err.is_fatal(), "版本不匹配致命，提示升级");
        assert!(auth.check_version(crate::PROTOCOL_VERSION).is_ok());
    }

    #[tokio::test]
    async fn client_signs_nonce_that_server_accepts() {
        // 端到端：客户端签 → 服务端验
        let store = MemStore::new();
        let key = kp();
        let pubkey = key.public().encode_protobuf();
        store.add_pairing(&pubkey, 42).await.unwrap();

        let server = ServerAuthenticator::new(store, crate::PROTOCOL_VERSION);
        let client = ClientAuthenticator::from_keypair(key);

        assert_eq!(client.version(), crate::PROTOCOL_VERSION);
        server.check_version(client.version()).unwrap();

        let nonce = server.new_nonce();
        let (sig, sent_pubkey) = client.sign_nonce(&nonce).await.unwrap();
        assert_eq!(sent_pubkey, pubkey, "Hello 带的公钥应与签名密钥一致");

        let tid = server.verify(&sent_pubkey, &nonce, &sig).await.unwrap();
        assert_eq!(tid, 42);
    }

    #[tokio::test]
    async fn seen_nonce_set_does_not_grow_unbounded() {
        // 规格 §12：长时间循环后内存不增长
        let auth = ServerAuthenticator::new(MemStore::new(), crate::PROTOCOL_VERSION);
        for _ in 0..(MAX_SEEN_NONCES * 3) {
            let _ = auth.new_nonce();
        }
        let len = auth.seen.lock().unwrap_or_else(|e| e.into_inner()).len();
        assert_eq!(len, MAX_SEEN_NONCES, "已见 nonce 集合应封顶，实际 {len}");
    }

    #[test]
    fn timeout_and_store_errors_are_retryable() {
        assert!(!AuthError::Timeout.is_fatal(), "超时可重试");
        assert!(!AuthError::Store("x".into()).is_fatal(), "存储抖动可重试");
    }

    #[test]
    fn now_millis_is_monotonic_ish() {
        let a = now_millis();
        std::thread::sleep(Duration::from_millis(2));
        let b = now_millis();
        assert!(b >= a, "时间戳不应倒退");
    }
}
