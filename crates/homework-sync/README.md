# homework-sync —— 手机端 ↔ 电脑端 TCP 同步（S1+S2）

规格：仓库根 `TCP同步协议实施提示词.md`。本 crate 当前完成 **S1（协议层）+ S2（真 TCP 网络层 + 认证 + outbox）**。

## S1 交付范围

| 项 | 状态 |
|---|---|
| `protocol.rs` 消息枚举 + 帧编解码 | ✅ |
| `seq.rs` 幂等判重 + 乱序缓冲 | ✅ |
| `state_machine.rs` 重连状态机 + 指数退避 | ✅ |
| 协议单测 + 故障注入（模拟 stream，不起真网络）| ✅ 14 个全绿 |
| `homework-ports` 的 `Transport` 端口 | ✅（S2 已补消费侧约束）|
| `discovery.rs`（mdns / 扫码配对）| ✅ S3 |

## S2 交付范围（真 TCP 端到端）

| 项 | 状态 |
|---|---|
| `homework-transport-tcp` 真 TCP 传输实现（`connect` / `connect_timeout` / `keepalive`）| ✅ |
| `auth.rs` Ed25519 签名挑战 + nonce 一次性 + 配对表（`#[async_trait]`）| ✅ |
| `outbox.rs` 写本地优先 + 按 id 重放 + 失败保留（`EventSink::send` 取 `&mut self`）| ✅ |
| `server.rs` accept 循环 + 连接数上限 + 按 `teacher_id` 隔离推送 | ✅ |
| `client.rs` `SyncClient` 主循环：握手 → outbox 重放 → SyncReq → 心跳判活 | ✅ |
| 真 TCP 集成测试（localhost socket 跑通主线）| ✅ 4 个全绿 |

```bash
cargo test -p homework-sync          # 54 单测 + 14 故障注入 + 4 集成 = 72 全绿
cargo clippy -p homework-sync --all-targets -- -D warnings   # 0 warning
```

## ⚠️ S2 集成测试暴露的两个真 bug（已修，根因在状态机接线）

写 `client.rs` 编译通过、单测全绿，但**真 TCP 集成测试一跑就现形**——证明
「编译过 + 单测过」≠「逻辑对」。两处都是「状态机事件没喂对」导致的静默错误：

### Bug A：初始 `Disconnected` 被提前 `return Ok(())`

`run()` 循环顶端有 `ConnState::Disconnected => return Ok(())`，而
`ClientStateMachine::new()` 的初始态就是 `Disconnected`，导致客户端**第一圈就直接退出、
永远不发起连接**（4 个集成测试全部超时收不到事件）。

修法：顶端只保留 `Fatal` 检查；把「`Disconnected → Ok(())」挪到**循环底部**——
那里才是 `stop()` 之后回到 `Disconnected` 的合法终态（初始 `Disconnected` 落在顶端会
继续走 `StartConnect`）。

### Bug B：`connected_once` 漏喂 `ConnectOk`，致命认证不生效

`connected_once` 建连成功后直接进入 `handshake()`，但状态机停留在 `Connecting`，
从未推进到 `Handshake`。而状态机里 `AuthFailed → Fatal` / `HandshakeOk → Connected`
**只在 `Handshake` 态成立**，`Connecting` 态下这些事件全是 no-op。结果：未配对设备
的致命认证被当 no-op，**客户端无限重连**而不停止（实测每 1s 重试一次，永不返回 Err）。

修法：建连成功后补一句 `self.sm.on_event(Ev::ConnectOk)`（`Connecting → Handshake`），
之后 `AuthFailed` 才正确进 `Fatal`、`HandshakeOk` 才进 `Connected`。

> 教训：**状态机驱动的流程，每个推进节点的事件都必须显式喂**。单测只验了状态机的
> 转移表，没验「调用方有没有真的喂事件」，所以编译/单测都绿，真连才炸。
> 以后写「状态机 + 驱动循环」时，应在驱动循环里对每个 `on_event` 调用点加断言或
> 注释说明「此时必须处于 X 态」。

```bash
cargo test -p homework-sync
cargo clippy -p homework-sync --all-targets -- -D warnings
```

## S3 交付范围（服务发现，规格 §7 / §13）

| 项 | 状态 |
|---|---|
| `discovery.rs` 统一令牌 `DiscoveryToken`（`host`/`port`/`pubkey`/`label`/`protover`）| ✅ |
| QR 编解码（`to_qr_payload` / `from_qr_payload`，JSON，跨平台友好）| ✅ |
| 手动 `host:port[#pubkey][#label]` 解析（`from_manual`，含 IPv6 `[::1]:port`）| ✅ |
| mDNS TXT 编解码（`to_txt` / `from_txt`，DNS-SD `key=value`）| ✅ |
| `MdnsTransport` 端口 + `NullMdnsTransport` 默认占位 | ✅ |
| `DiscoveryMethod` / `DiscoveredServer` 枚举与结构 | ✅ |
| discovery 单测 | ✅ 13 个全绿 |

```bash
cargo test -p homework-sync --lib discovery   # 只看 discovery 模块
```

### 三层兜底，统一到一个数据结构

规格 §7 要求 mDNS + 扫码 + 手动三层兜底。**三种方式最终都产出同一个
`DiscoveryToken`（地址 + 服务器 Ed25519 公钥）**——公钥在发现阶段就带上，手机端
扫码/手动拿到后可直接预置信任，省一次握手往返。QR 与手动都走 JSON / `host:port`
文本；mDNS 把同一份令牌塞进 `_drafftink._tcp` 的 TXT 记录。

### 为什么没「内置 mDNS 实现」

- 离线 cargo 缓存里**没有 standalone mDNS crate**（`libp2p-mdns` 是 libp2p 的
  `NetworkBehaviour`，和本 crate 的轻量 socket 模型不搭，强塞要引整个 Swarm）。
- **移动端 mDNS 本就用平台 API**：Android `NsdManager`、鸿蒙 `mdns`——纯 Rust
  实现在移动端也用不上。
- 桌面端若需要，联网后加 `mdns-sd` / `zeroconf` 即可。

所以 `discovery.rs` 只定义 `MdnsTransport` 端口（announce / browse）+ `NullMdnsTransport`
占位：平台/桌面把真实 mDNS 实现注进来，crate 本身**零新增网络依赖、离线可编译可测**。
真实的 mDNS 多播收发不在本 crate 范围内，由调用方（桌面 server / 移动端平台层）提供。

### 设计取舍

- 公钥用 **hex** 编码进 QR/TXT（零依赖，避免引 base64）；JSON 字段名保持简单
  （`host`/`port`/`pubkey`/`label`/`protover`），便于 Kotlin / ArkTS 端各自解析。
- `DiscoveryToken::validate` 只挡明显连不上的坏地址（host 非空、port 非 0、
  protover 非 0）；公钥对错交给握手阶段服务端判定，避免在本层做脆弱的长度假设。
- IPv6 地址 `endpoint()` 自动加方括号；`from_manual` 同时支持纯 `host:port`、
  带公钥、带标签、以及直接粘贴 QR 的 JSON 四种输入。

## S4 交付范围（移动端集成门面，规格 §9）

| 项 | 状态 |
|---|---|
| `ffi.rs`：`SyncStatus` 语义状态枚举 + `as_str()` | ✅ |
| `ffi.rs`：`SyncStatusCallback` 状态变化回调 trait | ✅ |
| `ffi.rs`：`SyncManager`（start/stop 生命周期 + tokio 任务封装）| ✅ |
| `SyncClient` 增加状态回调 + 停止令牌（`with_status_callback` / `with_stop_token` / `request_stop`）| ✅ |
| `ConnState → SyncStatus` 语义映射（只在变化时回调，UI 不抖）| ✅ |
| `ffi.rs` 单测（映射 / as_str / start→stop 报告 Idle / token 即时退出）| ✅ 4 个全绿 |
| 移动端接入模板（Kotlin `SyncRepository` + ArkTS `SyncManager`，见下方）| ✅ 模板 |

```bash
cargo test -p homework-sync          # 58 单测 + 14 故障注入 + 4 集成 = 76 全绿
cargo clippy -p homework-sync --all-targets -- -D warnings   # 0 warning
```

### 为什么 `SyncManager` 对传输层泛型

`SyncManager<T: Transport>` 不绑具体传输——具体的 `TcpTransport` 由移动端 binding 在
实例化时注入（`SyncManager::<TcpTransport>::new(...)`）。本 crate 自己只依赖
`homework_ports::Transport` 端口，呼应规格 §2「只依赖 Transport 端口，不依赖具体传输实现」
的分层红线。`homework-transport-tcp` 因此**只作 dev-dependency**（集成测试用），不进 lib 依赖。

> 顺带把 `Transport::connect` 的返回类型从 `async fn` 收紧为
> `-> impl Future + Send`：`SyncManager::start` 要把 `client.run()` spawn 到**多线** tokio
> runtime 上跑（移动端 binding 都是 `rt-multi-thread`），future 不 Send 编译不过。
> `DummyTransport` / `TcpTransport` 的 future 本就是 Send，改签名零行为变化。

### 状态映射（内部 ConnState → UI 语义状态）

| `ConnState` | `SyncStatus` | UI 表现 |
|---|---|---|
| `Disconnected`（停止后）| `Idle` | 空闲 |
| `Connecting` / `Handshake` | `Connecting` | 连接中 / 认证中 |
| `Connected` | `Connected` | 已连接 |
| `Syncing` | `Syncing` | 拉取增量中 |
| `Reconnecting` | `Reconnecting` | 重连中 |
| `Fatal(reason)` | `Error(reason)` | 致命错误，携带原因 |

`SyncClient` 的 `emit` 只在**语义状态变化**时回调一次（不重复刷同一状态），UI 不会闪烁。
`SyncStatus::Error` 携带原因字符串，便于移动端弹出「认证被拒 / 版本不匹配」等具体提示。

### 停止语义（规格 §9.4：App 进后台 → 取消网络请求）

- `request_stop()` / `SyncManager::stop()` 置位**共享停止令牌** → `run()` 循环顶端下一轮即退出，
  **对「退避中 / 建连中」同样即时生效**（避免旧 `stop()` 只在「下一次迭代」才停、退避中反而重连）。
- `SyncManager::stop()` 还会 `JoinHandle::abort()` 杀掉后台任务（即便正阻塞在建连 / 读帧），
  并**直接 emit `Idle`** 让 UI 确定归位（abort 的任务来不及自己发终态）。
- `SyncClient::stop()`（状态机 `Ev::Stop`）保留向后兼容，现也会一并置位令牌。

### 移动端接入（模板，binding 层加 `#[uniffi::export]` / `#[napi]`）

本 crate 的 `SyncManager` **不含任何 uniffi / napi 依赖**——FFI 框架包裹放在
`bindings/android-uniffi` 与 `bindings/harmony-napi`。各端只需：

1. 持有一个 `Arc<SyncManager<TcpTransport>>`（用本端单例 tokio `Handle` 构造）；
2. 把 `SyncStatus` 镜像成各自的枚举（`SyncStatus.as_str()` 给出稳定字符串）；
3. 实现 `SyncStatusCallback`：回调在 tokio worker 线程触发，**必须自己切回主线程**再刷新 UI。

Rust 包裹骨架 + Kotlin `SyncRepository` + ArkTS `SyncManager` 的**可复制模板**见：

- `bindings/android/SyncRepository.kt.example`（规格 §9.2）
- `bindings/harmony-app/entry/src/main/ets/sync/SyncManager.ets.example`（规格 §9.3）

> ⚠️ 这些 `*.*.example` 文件**不被** gradle / DevEco 编译（避免离线环境下 uniffi-sys /
> napi 依赖拉不到而破坏移动端构建）。真正接线时把它们去掉 `.example` 后缀、按本端门面
> （`Core` / `HomeworkCore`）接进各自的命令/订阅体系即可。

### 设计取舍

- **状态回调是同步 trait 方法**（`on_status(&self, SyncStatus)`）：`SyncManager` 在 tokio worker
  上调它，不阻塞同步循环；切 UI 线程的责任明确交给 binding 层（Kotlin 用 `withContext(Main)`，
  ArkTS 用 `taskpool` / `@State` 更新）。
- **`SyncManager` 不自己 `new` runtime**：持有调用方传入的 `tokio::runtime::Handle`，避免与移动端
  已有的单例 tokio 冲突（多 runtime 会导致任务调度割裂）。
- **错误只在 `Err` 与 `Fatal` 两种路径出**：正常 `stop()` 走 `Idle` 终态，致命错误走 `Error(reason)`，
  二者不重复（§9.2 的 `on_error` / `on_event` 二分在本门面合并为 `on_status` 的 `Error` 变体）。

## 复用而非新造（规格 §0）

- **事件体**直接用 `hub_p2p::SignedEvent` / `EventPayload`：Ed25519 签名、
  作者身份绑定、`work_type`（= 规格说的 `exam_type`）全在里面。
  所以同步协议不需要自己定义事件结构，也不必依赖重量级的 `homework-core`。
- 同步层只加两个信封字段：`seq`（幂等键）+ `teacher_id`（数据隔离）。
- 预警判定唯一源不变：本 crate **只传事件，绝不自己算阈值**。

## ⚠️ 与规格的两处偏差（有意，已记入代码注释）

### 1. `HubId` 不存在

规格写 `teacher_id: HubId`，但代码库里**没有 `HubId` 这个类型**
（`homework_ports::HubStudentId` 是*学生*复合键 `class_id + 学号索引`，不是老师 id）。
现有约定是 `teacher_id: i32`（见 `homework-core` 的 `DbCommand::AddClass`）。
本 crate 沿用 `i32`；将来若真有 `HubId`，只改 `SyncEvent`/`Msg::SyncReq` 两个字段。

### 2. 退避曲线按规格**注释**而非公式实现

规格 §4.1 注释写「1s / 2s / 4s / 8s / 16s → 30s 封顶」，但它给的公式
`base * 2u32.pow(attempt.min(4))` 最大只到 **16s，永远撞不到 30s 封顶**——
规格自身公式与注释矛盾。这里按**注释意图**实现（16s 后再翻倍到 32s，被 30s 截断），
因为封顶值才是「避免重连风暴」的关键。已用 `checked_mul` 逐次翻倍，
避免大 attempt 下 `1u32 << attempt` 的 shift overflow panic。

## 设计决策

### 退避是纯函数，随机性外置

`backoff(attempt, rand01)` 的 `rand01 ∈ [0,1)` 由调用方注入，而不是函数内部用 RNG。
这样同样输入必然同样输出，单测能**逐档精确断言**曲线，而不是只断言「落在某区间」。
曲线本体另有 `backoff_base()`，jitter 另有 `apply_jitter()`，三者都可单独测。

### `Msg` 的两个大变体装箱

`SyncResp.events` 与 `EventPush.event` 都用 `Box<...>`：`SyncEvent` 内含
`SignedEvent`（Uuid + 两个 String + 两个 Vec<u8> + payload），轻松破百字节；
不装箱 `clippy::large_enum_variant` 会拿它和 8 字节的 `Ping` 对比而报错
（`-D warnings` 下直接失败）。装箱只多一次分配，换来所有变体都小巧。

### `homework-ports` 不引 tokio

`Transport` 端口只用 `std`：`async fn` in trait（rustc 1.99 已稳定）+ `type Stream: Send`。
**不给** `Stream` 绑 `AsyncRead`/`AsyncWrite`/`split`——那些是消费侧需求，
由 `homework-sync` 在 S2 用自己的 `where` 子句加。原因：`homework-ports` 是 FFI
边界 crate，被 Android（uniffi）与鸿蒙（napi）共用，挂 tokio 会把它胖进每一端的 `.so`，
且违背它自己「不得做 I/O」的红线。

### 首个事件直接作基线

`SeqTracker` 的 `applied_count == 0` 时，无论 seq 是多少都收下当基线
（规格 §11.1 的 `test_duplicate_seq_ignored` 就是先喂 `seq=100` 也期望 `Applied`）。
理由：客户端刚连上时并不知道服务端 seq 从几开始——可能是全新同步，也可能是接了条
被裁剪过的历史。基线之后才按 `applied + 1` 严格判（乱序缓冲 / 重复丢弃）。

## 故障注入覆盖（规格 §11.2）

| 场景 | 测试 |
|---|---|
| 半包（只到长度字段 / 只到一半 body）| `half_packet_waits_for_rest` / `half_packet_completes_when_rest_arrives` |
| 逐字节喂入（最苛刻半包）| `byte_by_byte_feed_still_decodes` |
| 粘包（两条合并一次写）| `sticky_packet_splits_into_two` |
| 超大消息 | `oversized_frame_is_rejected` |
| 长度字段为 0 | `zero_length_frame_is_rejected` |
| 乱序 + 重复混合 | `duplicate_and_out_of_order_are_idempotent` |
| SyncResp 混入旧事件（服务端重发）| `sync_resp_with_stale_events_is_deduped` |
| 心跳无 Ack | `heartbeat_ack_timeout_drives_reconnect` |
| 服务端中途消失（电脑关机）| `server_vanishing_mid_stream_reconnects_no_panic` |
| 未配对设备 | `unpaired_device_is_fatal_and_gets_no_data` |
| 协议版本不匹配 | `protocol_mismatch_is_fatal` |
| 含签名事件往返 | `sync_resp_with_signed_events_roundtrips`（往返后仍验签通过）|

半包测试用 `tokio::io::duplex` 造对，`timeout` 断言「200ms 内不该有输出」——
半包必须挂起等剩余数据，而不是报错或消费。
