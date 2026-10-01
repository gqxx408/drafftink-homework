//! 运行模式：**Standalone（单机）** 或 **P2P（局域网同步）**。
//!
//! 学校的现实是没有集中服务器、也没有常开的机器，所以原来那套
//! Local / Host / Client（谁当服务器、谁连谁）根本不成立。现在只剩两种：
//!   - **Standalone**：不组网，数据与预警全在本机（等同原来的 Local）；
//!   - **P2P**：参与局域网同步（默认）。每台老师电脑都是对等节点，
//!     mDNS 自动发现、按班级隔离同步，不用填任何 IP。
//!
//! 模式写在 `./data/config.json`，老师改这份文件重启即可切换。
//!
//! ## 旧配置怎么办
//! 老版本写的是 `"Local"` / `{"Host":{"port":8080}}` / `{"Client":{...}}`。
//! 读取时一律**容错迁移**：Local → Standalone；Host/Client → P2P
//! （它们本来就是"想和同事共享数据"的意愿，P2P 是这条路的正确实现）。

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 两种运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubMode {
    /// 单机：不组网，数据与预警全在本机。
    Standalone,
    /// 局域网 P2P：自动发现同事、按班级同步事件（默认）。
    P2P,
}

impl HubMode {
    /// 是否参与组网。
    pub fn is_p2p(&self) -> bool {
        matches!(self, HubMode::P2P)
    }

    /// 配置文件里的字面值。
    pub fn as_str(&self) -> &'static str {
        match self {
            HubMode::Standalone => "Standalone",
            HubMode::P2P => "P2P",
        }
    }

    /// 状态栏文案。`peers` = 已连同事数，`pending` = 待确认（TOFU）同事数。
    ///
    /// 图标语义：
    /// - `📱 单机模式（未发现同事，本地功能照常）`：没连上任何人——**不是故障**，
    ///   数据与预警全在本机；
    /// - `🔗 P2P 已连 N 位同事`：正在同步；
    /// - `⚠️ 发现 N 位待确认同事`：扫描/握手发现了新同事，等老师确认后才同步。
    pub fn label(&self, peers: usize, pending: usize) -> String {
        match self {
            HubMode::Standalone => "📱 单机模式".to_string(),
            HubMode::P2P => {
                if peers > 0 {
                    format!("🔗 P2P 已连 {peers} 位同事")
                } else if pending > 0 {
                    format!("⚠️ 发现 {pending} 位待确认同事")
                } else {
                    "📱 单机模式（未发现同事，本地功能照常）".to_string()
                }
            }
        }
    }
}

impl Serialize for HubMode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for HubMode {
    /// 容错反序列化：认字符串，也认旧版的 `{"Host":{"port":8080}}` 这类对象。
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(match &v {
            serde_json::Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "standalone" | "local" => HubMode::Standalone,
                // 旧的 Host/Client 都表达"要和同事共享"，迁移到 P2P。
                "p2p" | "host" | "client" => HubMode::P2P,
                other => {
                    eprintln!("[Config] 未知模式 {other:?}，按默认 P2P 处理");
                    HubMode::P2P
                }
            },
            serde_json::Value::Object(map) => {
                if map.contains_key("Local") {
                    HubMode::Standalone
                } else {
                    if map.contains_key("Host") || map.contains_key("Client") {
                        eprintln!("[Config] 旧版 Host/Client 模式已迁移为 P2P（局域网自动发现）");
                    }
                    HubMode::P2P
                }
            }
            _ => HubMode::P2P,
        })
    }
}

/// 持久化到 `./data/config.json` 的配置。
///
/// 只留模式一项：P2P 不需要地址/账号/密码（mDNS 自动发现 + 事件签名认身份），
/// 端口也交给 libp2p 选（随机端口即可，mDNS 广播只在局域网内）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// 运行模式（"Standalone" / "P2P"）
    pub hub_mode: HubMode,
    /// 共享交换目录（通道 B：离线事件包）。`None` = 未配置文件同步。
    ///
    /// 典型值：学校共享盘上的目录（`\\fileserver\teacher-share\drafftink`）、
    /// 网盘同步目录、甚至 U 盘路径——只要"老师们的电脑都能读写同一个目录"就行。
    /// 事件包会写进 `<该目录>/inbox/`，导入成功的归档到 `imported/`。
    #[serde(default)]
    pub sync_folder: Option<String>,
    /// 等第阈值：百分制分数落入区间 → 等第文字（优/良/及格/待及格）。
    #[serde(default)]
    pub grade_thresholds: GradeThresholds,
}

/// 等第阈值：百分制分数落入区间 → 等第文字。
///
/// 默认值对应常见的「90 优 / 80 良 / 60 及格 / 其余待及格」；老师可在
/// `./data/config.json` 里改成自己学校的划线（如 85 良）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GradeThresholds {
    /// ≥ 此分 → 优
    pub excellent: f32,
    /// ≥ 此分 → 良
    pub good: f32,
    /// ≥ 此分 → 及格
    pub pass: f32,
}

impl Default for GradeThresholds {
    fn default() -> Self {
        Self {
            excellent: 90.0,
            good: 80.0,
            pass: 60.0,
        }
    }
}

impl Config {
    /// `./data/config.json` 相对程序运行目录：让老师把整个文件夹拷走时"零配置"一起带过去。
    pub fn default_path() -> PathBuf {
        PathBuf::from("./data/config.json")
    }

    /// 默认配置：首次启动向导出现前就是这个值（P2P 是主线方案）。
    pub fn default_config() -> Self {
        Self {
            hub_mode: HubMode::P2P,
            sync_folder: None,
            grade_thresholds: GradeThresholds::default(),
        }
    }

    /// 读配置；文件不存在返回 None（由 UI 弹向导）。文件坏了回退默认并告警，不崩。
    pub fn load() -> Option<Self> {
        let path = Self::default_path();
        let raw = std::fs::read_to_string(&path).ok()?;
        match serde_json::from_str::<Config>(&raw) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("[Config] 配置解析失败：{e}（回退默认值）");
                Some(Self::default_config())
            }
        }
    }

    /// 写回 `./data/config.json`，目录不存在就自动建。
    pub fn save(&self) -> Result<(), String> {
        let path = Self::default_path();
        if let Err(e) = std::fs::create_dir_all(Path::new("./data")) {
            return Err(format!("创建数据目录失败：{e}"));
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        file.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 首次启动：配置文件还不存在。
    pub fn is_first_run() -> bool {
        !Self::default_path().exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_label_states() {
        assert_eq!(HubMode::Standalone.label(0, 0), "📱 单机模式");
        assert_eq!(
            HubMode::P2P.label(0, 0),
            "📱 单机模式（未发现同事，本地功能照常）"
        );
        assert_eq!(HubMode::P2P.label(3, 0), "🔗 P2P 已连 3 位同事");
        assert_eq!(HubMode::P2P.label(0, 2), "⚠️ 发现 2 位待确认同事");
    }

    #[test]
    fn test_roundtrip_serialization() {
        for m in [HubMode::Standalone, HubMode::P2P] {
            let j = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<HubMode>(&j).unwrap(), m);
        }
        assert_eq!(
            serde_json::to_string(&HubMode::P2P).unwrap(),
            "\"P2P\"",
            "配置里应是可读字符串"
        );
    }

    #[test]
    fn test_legacy_config_migrates() {
        // 老的 Local → 单机。
        let c: Config = serde_json::from_str(r#"{"hub_mode":"Local","hub_port":8080}"#).unwrap();
        assert_eq!(c.hub_mode, HubMode::Standalone);
        // 老的 Host（对象形式）→ P2P。
        let c: Config = serde_json::from_str(r#"{"hub_mode":{"Host":{"port":8080}}}"#).unwrap();
        assert_eq!(c.hub_mode, HubMode::P2P);
        // 老的 Client → P2P。
        let c: Config = serde_json::from_str(
            r#"{"hub_mode":{"Client":{"addr":"http://1.2.3.4:8080","user":"a","pass":"b"}}}"#,
        )
        .unwrap();
        assert_eq!(c.hub_mode, HubMode::P2P);
        // 认不出的值不 panic，按默认 P2P。
        let c: Config = serde_json::from_str(r#"{"hub_mode":"火星"}"#).unwrap();
        assert_eq!(c.hub_mode, HubMode::P2P);
    }
}
