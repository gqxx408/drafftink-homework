//! # 服务发现（规格 §7 / §13，S3）
//!
//! 三层兜底，**统一收敛到一个数据结构 [`DiscoveryToken`]**：
//!
//! | 层级 | 机制 | 本模块怎么表达 |
//! |------|------|----------------|
//! | 1 | mDNS / DNS-SD 通告 `_drafftink._tcp` | 由平台/桌面 mDNS Transport 把 TXT 记录解成 `DiscoveryToken` |
//! | 2 | 扫码（二维码）| [`DiscoveryToken::to_qr_payload`] / [`DiscoveryToken::from_qr_payload`]（JSON）|
//! | 3 | 手动填 `IP:端口` | [`DiscoveryToken::from_manual`]（`host:port[#pubkey][#label]`）|
//!
//! 三种方式最终都产出同一个 `host:port + 服务器 Ed25519 公钥`——
//! 公钥用于握手阶段的签名挑战（规格 §6），所以发现阶段就把它带上，
//! 手机端扫码/手动拿到后可直接预置信任，省一次握手往返。
//!
//! ## 为什么没有「内置 mDNS 实现」
//!
//! - 离线 cargo 缓存里没有 standalone mDNS crate（`libp2p-mdns` 是 libp2p 的
//!   `NetworkBehaviour`，和本 crate 的轻量 socket 模型不搭，强塞要引整个 Swarm）。
//! - **移动端 mDNS 本就用平台 API**：Android `NsdManager`、鸿蒙 `mdns`——
//!   纯 Rust 实现在移动端也用不上。
//! - 桌面端若需要，联网后加 `mdns-sd` / `zeroconf` 即可。
//!
//! 所以这里只定义 `MdnsTransport` 端口 + 一个 `NullMdnsTransport` 默认占位：
//! 平台/桌面把真实 mDNS 实现注进来，crate 本身零新增网络依赖、离线可编译可测。

use std::collections::HashMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// mDNS / DNS-SD 服务类型（规格 §7）。
pub const SERVICE_TYPE: &str = "_drafftink._tcp.local.";

/// 发现令牌的 schema 版本（与协议 `PROTOCOL_VERSION` 解耦：令牌可能跨协议版本显示）。
pub const DISCOVERY_TOKEN_VERSION: u32 = 1;

/// 服务发现错误。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DiscoveryError {
    /// 端点格式非法（`host:port` 解析失败、端口为 0 等）。
    #[error("invalid endpoint: {0}")]
    BadEndpoint(String),
    /// 公钥 hex 非法或长度异常。
    #[error("invalid pubkey: {0}")]
    BadPubkey(String),
    /// mDNS TXT / JSON 缺必填字段。
    #[error("missing field: {0}")]
    MissingField(&'static str),
    /// JSON 解析失败（QR payload / 手动粘贴的 JSON）。
    #[error("json parse: {0}")]
    Json(String),
    /// 本构建未接入真实 mDNS 传输（移动端走平台 API、桌面端待加 mDNS crate）。
    #[error("mDNS transport unavailable in this build (use platform mDNS on mobile / a desktop mDNS crate)")]
    MdnsUnavailable,
}

/// 发现方式（用于 UI 提示「是怎么找到这台电脑的」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryMethod {
    /// mDNS 自动发现。
    Mdns,
    /// 扫码。
    Qr,
    /// 手动填 `IP:端口`。
    Manual,
}

/// 一台被发现的同步服务器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredServer {
    /// 通过哪种方式发现。
    pub method: DiscoveryMethod,
    /// 统一令牌：含地址与服务器公钥。
    pub token: DiscoveryToken,
}

/// 服务发现令牌——三层兜底的统一数据载体。
///
/// 字段与手机端（Kotlin / ArkTS）解析端约定为简单 JSON，便于跨平台：
/// `{"host","port","pubkey"(hex,可省),"label"(可省),"protover"}`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryToken {
    /// 服务器 IP 或主机名（不含端口）。
    pub host: String,
    /// 监听端口。
    pub port: u16,
    /// 服务器 Ed25519 公钥（protobuf 编码，与握手 `Hello.pubkey` 同一个字节）。
    /// 空 = 「发现时未带公钥」，握手阶段服务端仍会在 `Hello` 里下发，不影响连接。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pubkey: Vec<u8>,
    /// 给人看的名字（如「王老师电脑」），可省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// 令牌 schema 版本。
    pub protover: u32,
}

impl DiscoveryToken {
    /// 构造一个最小令牌（无公钥、无标签，默认 schema 版本）。
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            pubkey: Vec::new(),
            label: None,
            protover: DISCOVERY_TOKEN_VERSION,
        }
    }

    /// 带公钥的构造（扫码/手动把公钥一并带上的情况）。
    pub fn with_pubkey(mut self, pubkey: Vec<u8>) -> Self {
        self.pubkey = pubkey;
        self
    }

    /// 带标签的构造。
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// `host:port` 形式的连接地址（IPv6 自动加方括号）。
    pub fn endpoint(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// 校验字段合法性（host 非空、port 非 0、protover 非 0）。
    ///
    /// 公钥长度不做强制校验——错误的公钥会在握手阶段被服务端拒绝，
    /// 这里只挡住明显会连不上的坏地址。
    pub fn validate(&self) -> Result<(), DiscoveryError> {
        if self.host.is_empty() {
            return Err(DiscoveryError::BadEndpoint("empty host".into()));
        }
        if self.port == 0 {
            return Err(DiscoveryError::BadEndpoint("port is 0".into()));
        }
        if self.protover == 0 {
            return Err(DiscoveryError::BadEndpoint("protover is 0".into()));
        }
        Ok(())
    }

    /// 生成二维码 payload（JSON 字符串，跨平台友好）。
    pub fn to_qr_payload(&self) -> String {
        // unwrap 安全：字段都是可序列化基本类型，不会失败
        serde_json::to_string(self).expect("DiscoveryToken 序列化不应失败")
    }

    /// 从二维码 payload 解析令牌。
    pub fn from_qr_payload(s: &str) -> Result<Self, DiscoveryError> {
        let tok: DiscoveryToken =
            serde_json::from_str(s).map_err(|e| DiscoveryError::Json(e.to_string()))?;
        tok.validate()?;
        Ok(tok)
    }

    /// 从「手动输入」解析令牌。支持三种形式：
    ///
    /// 1. 纯 `host:port`（最简，兜底用）
    /// 2. `host:port#<pubkey-hex>`（带公钥）
    /// 3. `host:port#<pubkey-hex>#<label>`（带公钥 + 名字）
    /// 4. 直接粘贴 QR 的 JSON（方便从别处复制）
    pub fn from_manual(s: &str) -> Result<Self, DiscoveryError> {
        let s = s.trim();
        // 形式 4：看起来像 JSON（被 `{}` 包住），直接走 QR 解析
        if s.starts_with('{') && s.ends_with('}') {
            return Self::from_qr_payload(s);
        }

        // 形式 1~3：以 `#` 把 `host:port` 与可选 pubkey/label 切开
        let mut parts = s.splitn(3, '#');
        let endpoint = parts.next().unwrap_or("").trim();
        let pubkey_hex = parts.next();
        let label = parts.next();

        let (host, port) = parse_host_port(endpoint)?;
        let pubkey = match pubkey_hex {
            Some(h) if !h.trim().is_empty() => hex_decode(h.trim())?,
            _ => Vec::new(),
        };
        let label = match label {
            Some(l) if !l.trim().is_empty() => Some(l.trim().to_string()),
            _ => None,
        };
        let token = DiscoveryToken {
            host,
            port,
            pubkey,
            label,
            protover: DISCOVERY_TOKEN_VERSION,
        };
        token.validate()?;
        Ok(token)
    }

    /// 编码成 mDNS TXT 记录（`key=value` 列表，DNS-SD 格式）。
    ///
    /// 真实 mDNS 传输把这段 TXT 塞进 `_drafftink._tcp` 的 SRV/TXT 应答；
    /// 空公钥/空标签不写，保持记录紧凑（TXT 单条 255 字节上限）。
    pub fn to_txt(&self) -> Vec<(String, String)> {
        let mut v = vec![
            ("host".to_string(), self.host.clone()),
            ("port".to_string(), self.port.to_string()),
            ("protover".to_string(), self.protover.to_string()),
        ];
        if !self.pubkey.is_empty() {
            v.push(("pubkey".to_string(), hex_encode(&self.pubkey)));
        }
        if let Some(l) = &self.label {
            v.push(("label".to_string(), l.clone()));
        }
        v
    }

    /// 从 mDNS TXT 记录（`key=value`）解析令牌。
    pub fn from_txt(records: &[(String, String)]) -> Result<Self, DiscoveryError> {
        let map: HashMap<&str, &str> = records
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let host = map
            .get("host")
            .ok_or(DiscoveryError::MissingField("host"))?
            .to_string();
        let port = map
            .get("port")
            .ok_or(DiscoveryError::MissingField("port"))?
            .parse::<u16>()
            .map_err(|_| DiscoveryError::BadEndpoint("port 不是合法 u16".into()))?;
        let pubkey = match map.get("pubkey") {
            Some(h) if !h.is_empty() => hex_decode(h)?,
            _ => Vec::new(),
        };
        let label = match map.get("label") {
            Some(l) if !l.is_empty() => Some(l.to_string()),
            _ => None,
        };
        let protover = match map.get("protover") {
            Some(v) => v
                .parse::<u32>()
                .map_err(|_| DiscoveryError::BadEndpoint("protover 不是合法 u32".into()))?,
            None => DISCOVERY_TOKEN_VERSION,
        };
        let token = DiscoveryToken {
            host,
            port,
            pubkey,
            label,
            protover,
        };
        token.validate()?;
        Ok(token)
    }
}

impl DiscoveredServer {
    /// 便捷构造。
    pub fn new(method: DiscoveryMethod, token: DiscoveryToken) -> Self {
        Self { method, token }
    }
}

/// mDNS 传输端口：把「平台/桌面 mDNS 能力」抽象出来，避免 crate 直接依赖某个
/// mDNS 实现（移动端用平台 API、桌面端待接独立 crate）。
///
/// 实现方负责：在局域网通告 `_drafftink._tcp`、把 TXT 记录解成 [`DiscoveryToken`]，
/// 以及浏览局域网内同名服务。
#[async_trait]
pub trait MdnsTransport: Send + Sync {
    /// 浏览局域网内的 drafftink 服务，返回发现的服务器（按发现顺序）。
    async fn browse(&self) -> Result<Vec<DiscoveredServer>, DiscoveryError>;

    /// 在局域网通告本机服务（server 端启动后调用）。
    async fn announce(&self, token: &DiscoveryToken) -> Result<(), DiscoveryError>;
}

/// 无 mDNS 传输的占位实现。
///
/// 本 crate 不内置 mDNS（见模块文档的「为什么没有内置 mDNS」）：移动端用平台 API，
/// 桌面端联网后可接独立 mDNS crate。此占位让 crate 离线可编译、单测可跑，
/// 调用方（如桌面 server）在确实有 mDNS 能力时换成真实实现即可。
pub struct NullMdnsTransport;

#[async_trait]
impl MdnsTransport for NullMdnsTransport {
    async fn browse(&self) -> Result<Vec<DiscoveredServer>, DiscoveryError> {
        Err(DiscoveryError::MdnsUnavailable)
    }

    async fn announce(&self, _token: &DiscoveryToken) -> Result<(), DiscoveryError> {
        Err(DiscoveryError::MdnsUnavailable)
    }
}

/// 解析 `host:port`（支持 IPv4 / 主机名 / IPv6 `[::1]:port`）。
fn parse_host_port(s: &str) -> Result<(String, u16), DiscoveryError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(DiscoveryError::BadEndpoint("empty".into()));
    }
    // IPv6：`[host]:port`
    if let Some(rest) = s.strip_prefix('[') {
        let (host, portpart) = rest
            .split_once("]:")
            .ok_or_else(|| DiscoveryError::BadEndpoint(s.to_string()))?;
        let port = portpart
            .trim()
            .parse::<u16>()
            .map_err(|_| DiscoveryError::BadEndpoint(s.to_string()))?;
        return Ok((host.to_string(), port));
    }
    // IPv4 / 主机名：从右往左按第一个 `:` 切（host 内不含 `:`）
    let (host, port) = s
        .rsplit_once(':')
        .ok_or_else(|| DiscoveryError::BadEndpoint(s.to_string()))?;
    let host = host.trim();
    if host.is_empty() {
        return Err(DiscoveryError::BadEndpoint(s.to_string()));
    }
    let port = port
        .trim()
        .parse::<u16>()
        .map_err(|_| DiscoveryError::BadEndpoint(s.to_string()))?;
    Ok((host.to_string(), port))
}

/// 字节 → 十六进制（小写，零依赖，避免引入 base64）。
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// 十六进制 → 字节（零依赖）。
fn hex_decode(s: &str) -> Result<Vec<u8>, DiscoveryError> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return Err(DiscoveryError::BadPubkey(format!("odd length {}", s.len())));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = (bytes[i] as char)
            .to_digit(16)
            .ok_or_else(|| DiscoveryError::BadPubkey("非 hex 字符".into()))?;
        let lo = (bytes[i + 1] as char)
            .to_digit(16)
            .ok_or_else(|| DiscoveryError::BadPubkey("非 hex 字符".into()))?;
        out.push(((hi << 4) | lo) as u8);
        i += 2;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DiscoveryToken {
        DiscoveryToken {
            host: "192.168.1.20".into(),
            port: 49152,
            pubkey: vec![0xab; 32],
            label: Some("王老师电脑".into()),
            protover: DISCOVERY_TOKEN_VERSION,
        }
    }

    #[test]
    fn qr_payload_roundtrip() {
        let t = sample();
        let payload = t.to_qr_payload();
        assert!(payload.contains("\"host\""));
        let back = DiscoveryToken::from_qr_payload(&payload).unwrap();
        assert_eq!(t, back);
    }

    #[test]
    fn manual_host_port_only() {
        let t = DiscoveryToken::from_manual("192.168.1.20:49152").unwrap();
        assert_eq!(t.host, "192.168.1.20");
        assert_eq!(t.port, 49152);
        assert!(t.pubkey.is_empty());
        assert!(t.label.is_none());
        assert_eq!(t.protover, DISCOVERY_TOKEN_VERSION);
        assert_eq!(t.endpoint(), "192.168.1.20:49152");
    }

    #[test]
    fn manual_with_pubkey_and_label() {
        let inp = format!("10.0.0.5:5000#{}#机房电脑", hex_encode(&[0xcd; 32]));
        let t = DiscoveryToken::from_manual(&inp).unwrap();
        assert_eq!(t.host, "10.0.0.5");
        assert_eq!(t.port, 5000);
        assert_eq!(t.pubkey, vec![0xcd; 32]);
        assert_eq!(t.label.as_deref(), Some("机房电脑"));
    }

    #[test]
    fn manual_accepts_pasted_json() {
        let t = sample();
        let json = t.to_qr_payload();
        let back = DiscoveryToken::from_manual(&json).unwrap();
        assert_eq!(t, back);
    }

    #[test]
    fn manual_ipv6_endpoint() {
        let t = DiscoveryToken::from_manual("[fe80::1]:49152").unwrap();
        assert_eq!(t.host, "fe80::1");
        assert_eq!(t.port, 49152);
        assert_eq!(t.endpoint(), "[fe80::1]:49152");
    }

    #[test]
    fn txt_roundtrip() {
        let t = sample();
        let txt = t.to_txt();
        let back = DiscoveryToken::from_txt(&txt).unwrap();
        assert_eq!(t, back);
    }

    #[test]
    fn txt_missing_required_field_is_error() {
        let recs = vec![("host".to_string(), "1.2.3.4".to_string())];
        assert!(matches!(
            DiscoveryToken::from_txt(&recs),
            Err(DiscoveryError::MissingField("port"))
        ));
    }

    #[test]
    fn manual_rejects_bad_port() {
        assert!(matches!(
            DiscoveryToken::from_manual("192.168.1.1:notaport"),
            Err(DiscoveryError::BadEndpoint(_))
        ));
    }

    #[test]
    fn manual_rejects_empty_host() {
        assert!(matches!(
            DiscoveryToken::from_manual(":49152"),
            Err(DiscoveryError::BadEndpoint(_))
        ));
    }

    #[test]
    fn manual_rejects_port_zero() {
        assert!(matches!(
            DiscoveryToken::from_manual("192.168.1.1:0"),
            Err(DiscoveryError::BadEndpoint(_))
        ));
    }

    #[test]
    fn bad_hex_pubkey_is_error() {
        assert!(matches!(
            DiscoveryToken::from_manual("1.2.3.4:5000#zzzz"),
            Err(DiscoveryError::BadPubkey(_))
        ));
    }

    #[test]
    fn pubkey_roundtrip_hex() {
        let bytes = vec![0xde, 0xad, 0xbe, 0xef];
        assert_eq!(hex_decode(&hex_encode(&bytes)).unwrap(), bytes);
    }

    #[tokio::test]
    async fn null_mdns_transport_is_unavailable() {
        let rt = NullMdnsTransport;
        assert!(matches!(
            rt.browse().await,
            Err(DiscoveryError::MdnsUnavailable)
        ));
        let token = DiscoveryToken::new("192.168.1.1", 49152);
        assert!(matches!(
            rt.announce(&token).await,
            Err(DiscoveryError::MdnsUnavailable)
        ));
    }
}
