# hub-p2p 测试：传输集成 + 拜占庭节点安全

| 文件 | 主题 | 说明 |
|---|---|---|
| `p2p_transport.rs` | 传输层集成（真实 swarm） | QUIC-only / TCP-only / 双栈优先 各自连通、落库、接入预警 |
| `byzantine.rs` | P2P 安全（拜占庭节点） | 签名伪造 / PeerId 冒充 / 篡改 / 幂等重放 / topic 隔离 / 超大负载 |

## D. 拜占庭节点安全（`byzantine.rs`）

全部为**确定性**测试（不依赖真实网络时序），在安全边界的强制点上验证不变式。

### 1. 身份认证（`SignedEvent::verify`）

> 链路加密（QUIC/Noise）≠ 身份认证。拜占庭节点能用**自己的**密钥签名任意事件；
> 真正的防线是「公钥 ⇔ 声明的 author(PeerId)」绑定 + 签名校验。
> 拒绝路径在 `node.rs::handle_incoming_verified` 强制：`if !ev.verify() { warn; return }`，
> **在 `persist` 之前返回**，故伪造/冒充事件永不落库。

| 测试 | 攻击 | 断言 |
|---|---|---|
| `test_attack_valid_event_verifies` | （正向对照）自签事件 | 验签通过，避免恒-false 假绿 |
| `test_attack_forged_signature_rejected_not_stored` | 攻击者密钥签名、冒充受害者 PeerId | 验签失败；store 无该 event_id 记录 |
| `test_attack_impersonated_peer_id_mismatch_rejected` | 公钥与声明的 PeerId 不一致 | 两个变体均拒绝 |
| `test_attack_tampered_payload_detected` | 篡改成绩等字面数据 | 验签失败；还原后重新通过 |

### 2. 幂等去重（`Store::upsert_signed_event`）

| 测试 | 场景 | 断言 |
|---|---|---|
| `test_attack_replay_idempotent_store_once` | 同一 `event_id` 重放两次 | 首写 true、重放 false；库中仅 1 行 → 不重复触发预警 |

### 3. 数据隔离（topic 映射） + 负载上限

| 测试 | 场景 | 断言 |
|---|---|---|
| `test_attack_topic_isolation_by_category` | 各类负载 `category()` | 成绩→grades、白板→whiteboard、批注→notes；跨域不串入他类主题 |
| `test_attack_oversized_payload_capped_no_oom` | >1MiB 负载 / 超限事件 | 发送侧 `max_transmit_size` = `MAX_TRANSMIT_SIZE`（256KiB）回读一致；上限 < 1MiB 有界；超限事件体积越过上限、本地往返不 panic |

## 待修清单

- ✅ **接收路径体积上限已修复**（原防御纵深缺口已闭合，`待修` 取消）：
  - 发送侧：`behaviour.rs` 显式 `.max_transmit_size(MAX_TRANSMIT_SIZE)`，不再依赖 libp2p 默认值；
  - 接收侧：`node.rs::on_swarm_event` 在 `serde_json::from_slice::<SignedEvent>` 之前先判
    `message.data.len() > MAX_TRANSMIT_SIZE`，超限直接 `warn` 并跳过解码/落库；
  - 两侧同用 `MAX_TRANSMIT_SIZE = 256KiB`，互为纵深。

> 说明：真实「伪造签名事件在网络上被对端丢弃」的端到端链路无法通过公开 API 注入封装报文
> （`HubNode::publish` 恒用本节点密钥签名），故伪造/冒充在 `verify()` 边界做等价验证；
> 落库侧用 store 查询印证「不落库」。