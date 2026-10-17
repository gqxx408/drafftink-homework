# 任务：手机端与电脑端 TCP 同步（homework-sync）

## 0. 决策（已定，不得重新论证）

- **默认链路 = 同网段 TCP 长连接**。已实测：UDP 被运营商/路由器/省电策略拦截，
  TCP 同网段畅通。不再与 UDP 死磕（STUN/TURN/打洞 = 在路由器上撞墙）。
- **拓扑固定**：电脑端 = **TCP Server**（IP 稳定、不进休眠）；
  手机端 = **TCP Client**（IP 常变、会休眠、会被杀后台）。**不得反过来**。
- **同步语义，不是订阅语义**：手机不假设常驻后台监听，设计成
  「前台拉取增量 + outbox 重放」。Android Doze / 鸿蒙后台管控下 TCP 几分钟内即被系统杀。
- **协议演进路径**：`TCP 长连接（现在，先跑通）` → `WebSocket（稳定后升级，白送心跳与重连）`。
  先验证数据正确性与预警一致性，再换传输层，业务代码一行不动。
- **预警判定唯一源不变**：仍只走 `hub_core::warning_model`；手机端只消费
  `SyncResp` 里的预警快照，绝不自己算阈值。
- **复用已有资产**：事件签名（Ed25519）、`exam_type`、`hub_student_id` 复合键、
  P2P 事件结构全部沿用，不新造一套。

## 1. 已验证事实与推论（写进设计文档）

| 事实 | 推论 | 动作 |
|------|------|------|
| UDP 不通 | 运营商/路由默认拦 UDP，或手机省电掐 UDP socket | **弃用 UDP 为主链路** |
| TCP 同网段通 | TCP 有连接，走连接跟踪表，策略默认放行 | **作为唯一默认链路** |
| 手机切后台 | 系统回收 socket | 不做常驻订阅，改前台拉取 |
| 电脑可休眠/关机 | Server 会消失 | 客户端必须重连 + outbox 保活 |

## 2. workspace 目标结构

```
crates/
├── homework-core            # 领域模型/预警/状态机（不变）
├── homework-ports          # 新增：Transport / Clock 端口
│                             #   trait Transport { fn connect(addr) -> Stream; }
├── homework-sync           # ★ 本任务核心
│   ├── protocol.rs         # 消息枚举 + 编解码（见第 4 节）
│   ├── seq.rs              # 单调递增 seq / since_seq / 幂等判重
│   ├── state_machine.rs    # 客户端重连状态机（见第 5 节）
│   ├── server.rs           # 电脑端：接受连接 / 增量推送 / 认证
│   ├── client.rs           # 手机端：连接 / 拉取 / outbox 重放
│   ├── auth.rs             # 配对 / 密钥 / token（见第 6 节）
│   ├── discovery.rs       # 服务发现（见第 7 节）
│   └── tests/             # 协议单测 + 故障注入（见第 11 节）
└── homework-transport-tcp  # TCP 实现（tokio TcpStream + 帧编解码）
```

**分层红线**：`homework-sync` 不依赖 `homework-p2p` 的具体传输实现，
只依赖 `Transport` 端口。桌面端复用同一份 `homework-sync`，
Android / 鸿蒙通过 FFI 调用（见第 9 节）。

## 3. 消息协议（必须带 seq）

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Msg {
    /// 客户端：拉取增量。首次同步传 0。
    SyncReq   { since_seq: u64, teacher_id: HubId },
    /// 服务端：增量事件批次 + 当前最新 seq
    SyncResp  { events: Vec<Event>, last_seq: u64 },
    /// 服务端：在线时主动推送单条（可选，客户端可忽略并自行 SyncReq）
    EventPush { event: Event },
    /// 客户端：确认已消费到某 seq（服务端可据此裁剪历史）
    Ack       { seq: u64 },
    /// 心跳（双向）
    Ping      { ts: u64 },
    Pong      { ts: u64, echoed: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    seq: u64,                // 单调递增，全局唯一，幂等键
    teacher_id: HubId,        // 数据隔离
    kind: EventKind,          // 成绩 / 提交状态 / 等第 / 订正
    payload: Bytes,
    sig: Signature,           // Ed25519，复用已有签名，防篡改
    exam_type: Option<ExamType>,
}
```

**`seq` + `since_seq` 是断线重连不丢数据的关键**：断线重连后只拉
`seq > last_seen` 的增量，天然幂等。重复 `seq` 客户端静默丢弃。

### 3.1 帧编解码（防止粘包/半包）

```
[4 bytes: length: u32, big-endian][N bytes: bincode/serde_json 编码的 Msg]
```

- 长度字段防 TCP 粘包与半包；`length > MAX_FRAME`（如 4MB）直接断连并记错
- 编解码走 `tokio::codec::{Encoder, Decoder}`，两端同一套代码
- 断帧缓冲必须跨 `read` 调用保留，禁止每次新建 buffer

## 4. 客户端重连状态机（核心）

```
                    ┌─────────────┐
      启动/前台     │   Disconnected│
                    └──────┬──────┘
                           │ connect()
                    ┌──────▼──────┐
                    │  Connecting  │
                    └──────┬──────┘
                成功       │        失败
              ┌────────────┤        └─► 指数退避 ──► Connecting
              ▼            │
        ┌──────────┐       │
        │  Handshake│──────┘ 认证失败 → Fatal（不重试，提示用户重新配对）
        └────┬─────┘
             │ 认证通过
        ┌────▼─────┐   心跳超时/Ack 超时    ┌────────────┐
        │ Connected│ ──────────────────►    │Reconnecting│
        └────┬─────┘                        └─────┬──────┘
             │ 发 SyncReq                         │ 指数退避重连
             ▼                                   ▼
        ┌──────────┐                         Connecting
        │ Syncing  │
        └──────────┘
```

### 4.1 指数退避

```rust
fn backoff(attempt: u32) -> Duration {
    let base = Duration::from_secs(1);
    let cap  = Duration::from_secs(30);
    let d = base * 2u32.pow(attempt.min(4));   // 1s / 2s / 4s / 8s / 16s → 30s 封顶
    d + jitter(d / 4)                          // ±25% jitter 防惊群
}
```

- **心跳 20~30 秒一次**（NAT 超时通常 60~120s，必须比它短）
- **`SO_KEEPALIVE` 开启**（兜底，不替代应用层心跳）
- **读写设超时**：连接/读/写各自超时，避免永久阻塞
- **致命错误不重试**：认证失败、协议版本不匹配、证书/签名错误 → 直接报错提示用户

### 4.2 断线判定（重要，别踩坑）

```rust
// ❌ 错误：只靠 is_connected()
if stream.is_connected() { /* 认为还活着 —— 假阳性，连接早死了但状态仍"已连" */ }

// ✅ 正确：写心跳并等 Ack，Ack 超时即断线
select! {
    _ = timeout(HEARTBEAT_TIMEOUT, wait_pong()) => {
        warn!("heartbeat ack timeout, reconnecting");
        state.transition(Reconnecting);
    }
    _ = read_frame() => { /* 正常 */ }
}
```

手机锁屏 60 秒后 TCP 常成**僵尸连接**：读写都不报错，但数据不通。
`is_connected()` 在 TCP 上基本是谎言，**必须以心跳 + Ack 超时判定**。

## 5. 服务端（电脑端）

```rust
// server.rs
pub struct SyncServer {
    listener: TcpListener,
    store: Arc<dyn EventStore>,   // 按 seq 查询增量
    auth: Arc<dyn Authenticator>,
    connections: Arc<RwLock<HashMap<HubId, Sender<Event>>>>,
}

impl SyncServer {
    pub async fn run(self) -> Result<()> {
        loop {
            let (stream, addr) = self.listener.accept().await?;
            let (r, w) = tokio::io::split(stream);
            // 每连接独立 task，带连接数上限（防资源耗尽）
            tokio::spawn(handle_conn(r, w, self.store.clone(), self.auth.clone()));
        }
    }
}

async fn handle_conn(...) {
    // 1. 帧编解码握手 + 认证（超时 10s，防半开连接占资源）
    // 2. 验 seq 合法性、teacher_id 归属
    // 3. 进入循环：响应 SyncReq / 在线时 EventPush / 心跳
    // 4. 断开时从 connections 移除
}
```

- **连接数上限**（如 8），超出直接拒绝，防恶意占用
- **握手超时 10 秒**，半开连接不长期占用 task
- **不做广播风暴**：增量推送按 `teacher_id` 隔离，老师 A 的事件绝不推给老师 B
- 电脑休眠/关机时连接自然断开，客户端走重连状态机即可

## 6. 认证（同网段 = 任何设备都能连，必须做）

```rust
pub enum AuthMethod {
    /// 推荐：首次配对生成密钥对，扫码交换；后续用签名认证
    PairedKey { pubkey: PublicKey },
    /// 兜底：首次连接弹窗确认 → 签发 token，存本地
    Token    { token: String },
}
```

- **不用明文密码**：局域网抓包太容易
- 首次配对流程：
  1. 电脑端生成临时配对码 + 二维码（含 server 公钥与地址）
  2. 手机端扫码 → 拿到公钥 + 地址
  3. 双方签名挑战（nonce 签名，防重放）
  4. 认证通过，双方持久化密钥，后续免确认
- **`teacher_id` 绝不来自手机端传入**：服务端从已认证会话取，命令签名里不含
- 未配对设备连接 → 服务端**只接受握手，不返回任何业务数据**

## 7. 服务发现（三层兜底，必须全做）

| 层级 | 机制 | 兜底原因 |
|------|------|----------|
| 1 | **mDNS / DNS-SD** 服务通告（`_drafftink._tcp`） | 校园网可能过滤组播 |
| 2 | **扫码**（复用 PWA 已做的二维码方案） | mDNS 失败时老师手动也能连 |
| 3 | **手动填 IP:端口** | 扫码不可用时最后防线 |

- 电脑端启动后在局域网发 mDNS 通告 + 显示二维码
- 手机端：优先 mDNS 自动发现 → 失败则提示扫码/手动
- 端口可配，默认建议 `49152~65535` 之间固定一个（避免与常见服务冲突）

## 8. Outbox（断网/杀后台不丢数据）

```rust
pub struct Outbox {
    db: Arc<rusqlite::Connection>,   // 本地 SQLite 表 outbox(id, seq, payload, status)
}

impl Outbox {
    pub fn enqueue(&self, event: Event) -> Result<()> {
        // 本地先落库（状态 pending），再尝试发送
    }
    pub fn mark_sent(&self, id: i64) -> Result<()> { ... }
    pub fn pending(&self) -> Result<Vec<Pending>> { ... }
}
```

- **写本地优先**：手机标记「已交」→ 先写 outbox（pending）→ 有连接则发送
- **重连后重放**：`SyncReq` 前先重放 outbox 中 pending 项
- **幂等去重**：服务端按 `seq` 判重，重复投递不产生副作用
- **不重复不漏**：重放按 id 顺序，失败项保留；成功一批删一批
- **杀后台验证**：杀掉 App → 重启 → 应重连并自动重放 outbox

## 9. 移动端集成（Android Kotlin / 鸿蒙 ArkTS）

### 9.1 调用方式

```
手机端 App
   │
   ├── FFI 调用 homework-sync（Rust，走 UniFFI / ohos-rs，与 FFI 提示词一致）
   │      └── 内部用 tokio TcpStream 管理连接 + 重连状态机
   └── UI 层只订阅状态：Connected / Reconnecting / Syncing / Error
```

- **网络调用全部异步**，不阻塞 UI 线程
- UI 只关心状态枚举，不直接碰 socket

### 9.2 Android（Kotlin）

```kotlin
// 在 ViewModel / Repository 层
class SyncRepository(
    private val core: Core,          // UniFFI 导出的 Core
    private val scope: CoroutineScope
) {
    private var job: Job? = null

    fun start(addr: String) {
        job = scope.launch(Dispatchers.IO) {
            // 连接状态通过 Flow 暴露给 UI
            core.startSync(addr).collect { status ->
                when (status) {
                    SyncStatus.CONNECTED -> { /* 拉取增量 */ }
                    SyncStatus.RECONNECTING -> { /* 显示重连中 */ }
                    SyncStatus.ERROR -> { /* 提示 */ }
                }
            }
        }
    }

    fun stop() { job?.cancel() }     // onCleared / onDestroy 必须调
}
```

- 前台服务（`ForegroundService`）保活，但**不假设常驻**；被杀后靠 outbox
- 网络权限：`INTERNET` + `ACCESS_WIFI_STATE`（读取 WiFi 信息用于发现）
- 省电白名单提示：引导用户关闭本 App 的电池优化
- `onDestroy` / `onCleared` 必须取消协程并关闭连接

### 9.3 鸿蒙（ArkTS）

```typescript
// 用 taskpool / worker 跑同步，不阻塞 UI 线程
import { homework } from 'libhomework.so';   // ohos-rs 导出

class SyncManager {
  private core: homework.HomeworkCore;

  async start(addr: string): Promise<void> {
    // 回调走 ThreadsafeFunction，UI 更新在 ArkTS runtime 完成
    this.core.startSync(addr, (status: SyncStatus) => {
      // 更新 @State 状态
    });
  }
}
```

- 网络权限：`ohos.permission.INTERNET`（module.json5）
- 后台任务：`BackgroundTasksKit` 的短时任务，仅用于重放 outbox，**不保活长连接**
- 后台管控较严，以「前台拉取 + outbox」为准，不假设 socket 常驻

### 9.4 前台生命周期（两端一致）

```
App 进入前台 → 自动重连 → SyncReq(since_seq = last_seen)
           → 收到 SyncResp → 更新本地 DB + 刷新 UI
           → 断线 → 状态机退避重连
App 进入后台 → 取消网络请求，保留 outbox
App 被杀     → 重启后重连 + outbox 重放
```

## 10. 故障处理矩阵

| 故障 | 表现 | 处理 |
|------|------|------|
| NAT 超时掐死空闲连接 | 锁屏 60s 后读写不报错但数据不通 | 心跳 20~30s + `SO_KEEPALIVE` + 读写超时 |
| 电脑关机 | 连接 reset | 状态机重连，退避上限 30s |
| 手机杀后台 | socket 被回收 | outbox 保活，重启重放 |
| 网络切换（WiFi→蜂窝） | 连接全部失效 | 视为断线，状态机全量重连 |
| 服务端版本不匹配 | 握手失败 | `Fatal` 不重试，提示升级 |
| 消息超长 | 内存风险 | 长度上限 4MB，超限断连 |
| 重复 seq | 幂等判重 | 静默丢弃，不报错 |
| 未配对设备连接 | 安全红线 | 只接受握手，不返回业务数据 |

## 11. 测试策略（协议层必须自测）

### 11.1 协议单测（不依赖网络）

```rust
#[test]
fn test_frame_codec_roundtrip() {
    let msg = Msg::SyncReq { since_seq: 42, teacher_id: HubId::new() };
    let buf = encode(&msg);
    let decoded = decode(&buf).unwrap();
    assert_eq!(msg, decoded);
}

#[test]
fn test_duplicate_seq_ignored() {
    let mut sm = ClientStateMachine::new();
    sm.on_event(evt_with_seq(100));
    sm.on_event(evt_with_seq(100));   // 重复
    assert_eq!(sm.applied_count(), 1);
}

#[test]
fn test_out_of_order_buffered() {
    // 收到 seq 102 先于 101 → 缓存 102，等 101 到达后一起应用
}

#[test]
fn test_auth_reject_unpaired() {
    // 未配对连接只能握手，取不到业务数据
}
```

### 11.2 故障注入（用 tokio-test / 模拟 stream）

| 场景 | 验证 |
|------|------|
| 服务端中途消失 | 客户端进入 Reconnecting，不 panic |
| 心跳无 Ack | 判定断线并重连 |
| 乱序/重复 seq | 幂等去重正确 |
| 消息截断（半包） | 帧解码不崩溃，等剩余数据 |
| 粘包（两条合并） | 正确拆出两条 Msg |
| 超大消息 | 被拒绝并断连 |

### 11.3 集成测试

- 起一个 `SyncServer` + 两个 client，模拟：
  - 正常同步 → 两端数据一致
  - 客户端断线 5 次 → 重连后数据不丢
  - 客户端落后 100 个 seq → `SyncReq` 一次补齐

## 12. 验收门槛

### 功能
| 项 | 期望 |
|----|------|
| 手机连电脑 | 手机 App 扫码/手动连上电脑端，状态栏显示 🟢 已连 |
| 电脑改数据 | 电脑标记「已交」→ 手机 **30 秒内**刷新（推送或下次前台拉取） |
| 手机改数据 | 手机标记「已订正」→ 电脑端同步显示（含 P2P 广播） |
| **断线重连** | 手机锁屏 5 分钟 → 亮屏 → 自动重连并拉到最新数据 |
| **杀后台** | 杀掉 App → 重启 → 重连并同步（outbox 不丢） |
| **断网** | 关 WiFi → 标记操作进 outbox → 重连后自动重放，不重复不漏 |
| **未配对设备** | 隔壁老师手机连过来 → 被拒绝（认证生效） |
| 心跳 | 锁屏 60s 后不出现僵尸连接（读写会超时而非卡死） |

### 一致性（最重要）
**同一份 `hw.db`、同一份学生/作业/成绩数据**：
- Android App 显示的预警等级/圆点颜色
- 鸿蒙 App 显示的预警等级/圆点颜色
- 桌面端（Tauri/Vue）显示的预警等级/圆点颜色
- 电脑端（egui 过渡端）显示的预警等级/圆点颜色
**四者必须逐条一致** —— 这是「双判定源」是否复发的照妖镜。

### 健壮性
- 30 分钟循环 + 100 次断线重连后：内存、fd、连接数、DB 事务 **不增长**
- 心跳超时判定生效（用故障注入验证，不用 `is_connected()`）
- 服务端连接数上限生效，超出被拒
- 未配对设备无法拿到业务数据（抓包验证）

### 构建
- `cargo test -p homework-sync` 全绿（含故障注入）
- `CARGO_INCREMENTAL=0 cargo clippy --workspace --all-targets -- -D warnings` 0 warnings
- Android / 鸿蒙真机各跑一遍上述功能清单，模拟器结果**不计入**

## 13. 分阶段实施（不要一步到位）

| 阶段 | 内容 | 周期 |
|------|------|------|
| **S1** | `homework-sync` 协议层：`protocol.rs` + 帧编解码 + seq 幂等 + 状态机单测；**不写网络代码，用模拟 stream 测** | 3~5 天 |
| **S2** | 电脑端 `SyncServer` + 手机端 `SyncClient`（TCP 长连接）+ 认证 + outbox；真机验证「电脑改→手机看」 | 1 周 |
| **S3** | 服务发现（mDNS + 扫码 + 手动）+ 心跳调优 + 故障注入闭环 | 3~5 天 |
| **S4** | 接入 Android / 鸿蒙 UI（第 9 节），真机矩阵跑验收清单 | 1 周 |
| **S5** | 稳定后升级 WebSocket（替换传输层，业务代码不动） | 可选 |

**每阶段独立提交、独立验收**。S1 不依赖网络即可验证，是性价比最高的一步，先做。

## 14. 输出
- `homework-sync` crate 完整代码：`protocol.rs` / `seq.rs` / `state_machine.rs` /
  `server.rs` / `client.rs` / `auth.rs` / `discovery.rs`
- 帧编解码实现 + 粘包/半包/超长消息处理
- 重连状态机（含退避 + 心跳 + Ack 超时判定，**不用 `is_connected()`**）
- Outbox 本地持久化 + 重放 + 幂等
- 认证流程（配对密钥 / token）+ 未配对拒绝逻辑
- Android `SyncRepository`（Kotlin 协程）+ 鸿蒙 `SyncManager`（ArkTS + worker）
- 协议单测 + 故障注入用例 + 集成测试
- 真机实测结果：**四端预警一致性表**、心跳超时验证、杀后台 outbox 重放、
  未配对设备被拒的抓包证据
