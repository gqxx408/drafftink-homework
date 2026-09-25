//! # 网络行为：gossipsub + mDNS（可关） + identify
//!
//! - `gossipsub`：事件广播主力（跑在 TCP/Noise/Yamux 之上），按 topic 隔离数据；
//! - `mdns`：同网段零配置发现。**可用 [`Toggle`] 运行时关掉**——学校的防火墙普遍拦截
//!   UDP/组播（mDNS 走 UDP 5353），homework 主线已改为自研 TCP 扫描发现，这里保留
//!   开关以便其它部署（不限网、家庭办公）继续零配置；
//! - `identify`：交换协议信息，帮助判定对端实际走的传输协议。
//!
//! ⚠️ 为什么 mDNS 不从依赖里删掉：`HubBehaviour` 是共享资产，白板等产品仍在用它；
//! homework 侧通过 `use_mdns=false` 关闭（`Toggle` 包裹后不产生任何事件、不发包）。

use std::time::Duration;

use libp2p::gossipsub::{self, IdentTopic, MessageAuthenticity, ValidationMode};
use libp2p::identify;
use libp2p::identity::Keypair;
use libp2p::mdns;
use libp2p::swarm::NetworkBehaviour;
use libp2p::swarm::behaviour::toggle::Toggle;

/// 广播主题（可按班级细分，如 `schoolhub/grades/class-3-2`）。
pub const TOPIC_GRADES: &str = "schoolhub/grades";
pub const TOPIC_WHITEBOARD: &str = "schoolhub/whiteboard";
pub const TOPIC_NOTES: &str = "schoolhub/notes";
/// 教师上线宣告主题（跨班公共，所有人订阅；只承载"谁在线"，不含学生数据）。
pub const TOPIC_PRESENCE: &str = "schoolhub/presence";
/// 预警确认主题（默认路由；班级隔离的接入方会用自己的 resolver 把确认送到班级主题）。
pub const TOPIC_ACKS: &str = "schoolhub/acks";

/// 班级主题前缀。班级隔离靠它：只订阅自己教的班，别人的班收不到也发不出去。
///
/// 命名形如 `schoolhub/class-{class_key}`。`class_key` 是**跨机器稳定**的班级标识
/// （见 homework 侧 `class_uid`：默认由班级名归一化而来），不是本机自增 `class_id`
/// ——后者每台电脑各自递增，两台机器上同一个班往往不是同一个数字。
pub const TOPIC_CLASS_PREFIX: &str = "schoolhub/class-";

/// 单个 gossipsub 消息的体积上限（应用层兜底，防巨型广播打爆内存）。
///
/// libp2p 默认 64KiB；这里显式抬到 256KiB 以容纳较大的白板快照，
/// 同时仍然远低于"能被拿来 OOM 攻击"的量级。接收路径另有一道长度检查。
pub const MAX_TRANSMIT_SIZE: usize = 256 * 1024;

/// 班级成绩/缺交主题：`schoolhub/class-{class_key}`。
pub fn class_topic(class_key: &str) -> IdentTopic {
    IdentTopic::new(format!("{TOPIC_CLASS_PREFIX}{class_key}"))
}

/// 班级批注主题：`schoolhub/class-{class_key}/notes`（与成绩分域，互不串扰）。
pub fn class_notes_topic(class_key: &str) -> IdentTopic {
    IdentTopic::new(format!("{TOPIC_CLASS_PREFIX}{class_key}/notes"))
}

/// P2P 网络行为集合。
#[derive(NetworkBehaviour)]
pub struct HubBehaviour {
    pub gossipsub: gossipsub::Behaviour,
    /// mDNS 发现：`Toggle` 包裹，`use_mdns=false` 时完全不启用（不监听、不组播、无事件）。
    pub mdns: Toggle<mdns::tokio::Behaviour>,
    pub identify: identify::Behaviour,
}

impl HubBehaviour {
    /// 以给定身份密钥构建各行为；返回 (`HubBehaviour`, 默认订阅的主题列表)。
    ///
    /// `use_mdns=false`：跳过 mDNS（学校网络拦 UDP/组播时的主线形态）。
    ///
    /// 错误类型用 `Box<dyn std::error::Error + Send + Sync>`：`anyhow::Error` 故意不实现
    /// `std::error::Error`，无法被 `SwarmBuilder::with_behaviour` 的 `TryIntoBehaviour` 接受。
    pub fn new(
        keypair: &Keypair,
        use_mdns: bool,
    ) -> Result<(Self, Vec<IdentTopic>), Box<dyn std::error::Error + Send + Sync>> {
        // gossipsub：身份签名发布，宽松验证（应用层另有 SignedEvent::verify）。
        // `max_transmit_size` 显式设定：不再依赖 libp2p 默认值（byzantine 测试记录的
        // 防御纵深缺口），超大消息在传输层就被拒，接收路径另有一道长度兜底。
        let gs_config = gossipsub::ConfigBuilder::default()
            .heartbeat_interval(Duration::from_secs(5))
            .validation_mode(ValidationMode::Permissive)
            .max_transmit_size(MAX_TRANSMIT_SIZE)
            .build()
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
        let gossipsub = gossipsub::Behaviour::new(
            MessageAuthenticity::Signed(keypair.clone()),
            gs_config,
        )
        // `Behaviour::new` 的错误是 `&'static str`，借 `std::io::Error` 装箱成 std 错误。
        .map_err(std::io::Error::other)?;

        // mDNS：零配置局域网发现（可关）。`Toggle::from(Option<_>)`，None = 完全关闭。
        let mdns = if use_mdns {
            Some(
                mdns::tokio::Behaviour::new(
                    mdns::Config::default(),
                    keypair.public().to_peer_id(),
                )
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?,
            )
        } else {
            None
        };

        // identify：交换并打印对端实际使用传输协议。
        let identify = identify::Behaviour::new(
            identify::Config::new("schoolhub-p2p/0.1".to_string(), keypair.public())
                .with_interval(Duration::from_secs(30)),
        );

        // 订阅主题（topic 隔离数据，只有订阅了对应主题的节点才收到该主题事件）。
        let topics: Vec<IdentTopic> = [TOPIC_GRADES, TOPIC_WHITEBOARD, TOPIC_NOTES]
            .iter()
            .map(|t| IdentTopic::new(*t))
            .collect();

        Ok((
            Self {
                gossipsub,
                mdns: Toggle::from(mdns),
                identify,
            },
            topics,
        ))
    }
}
