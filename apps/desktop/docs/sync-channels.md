# 同步双通道说明（通道 A：TCP 扫描在线 / 通道 B：离线事件包）

## 自适应总则

软件**不依赖预先诊断**，启动后两条通道同时工作、按可用性自动呈现：

| 现状 | 通道 A（在线 P2P） | 通道 B（离线事件包） | 状态栏 |
|------|------|------|------|
| 只拦 UDP/组播 | ✅ TCP 扫描发现 + gossipsub（Noise 加密） | 后台空转（未配置共享目录时） | `🔗 P2P 已连 N 位同事` |
| AP 隔离（TCP 也不通） | 发不出去（降级警告） | ✅ 共享文件夹交换事件包 | `📦 文件同步模式（上次同步…）` |
| 两者皆不可用 | 不可用 | 未配置共享目录 | `📱 单机模式（本地功能照常）` |

为什么"总是都走"而不是"探测失败才切"：同事刚好离线 ≠ AP 隔离，探测有误判；
导出离线包只是写两个小 JSON，交给 `p2p_remote_events` 幂等表（两通道共用同一个
`event_id`）收敛，比做通道切换器可靠得多。

## 通道 A：TCP 自研发现（替代 mDNS）

- **握手端口 4001**（明文 JSON，只说"我是谁"：node_id/昵称/班级/公钥，pubkey→PeerId
  自洽校验防假冒）；**数据端口 4002**（libp2p TCP + Noise，`HUB_P2P_TCP_PORT` 固定）。
- mDNS 在 hub-p2p 内用 `Toggle` 运行时彻底关闭（学校拦 UDP/组播）。
- 信任 = TOFU：`data/peers.json`（信任）/ `pending_peers.json`（待确认，状态栏
  `⚠️ N 位待确认`）/ `inactive_peers.json`（30 天归档）。信任闸门在 libp2p 层，
  名单外 PeerId 建连即断（入站也拦）。
- 启动直连 `last_addr`（毫秒级）→ 全网段扫描（Semaphore 64 / 300ms 超时）→
  每 5 分钟重扫 → 状态栏 `🔄 刷新` 手动触发。
- gossipsub 按班级隔离：`schoolhub/class-{班级key}`，只订阅本机教的班。

## 通道 B：离线事件包

### 目录

- 本机留档：`./data/outbox/{event_id}.json` —— **每次批改/缺交保存后必写**（同步
  没同步都留，也是"以后拷 U 盘"的凭证）；
- 共享交换目录 `sync_folder`（状态栏 `📁 设置同步文件夹` 配置，落 `config.json`）：
  - 导出 → `<sync_folder>/inbox/{event_id}.json`（所有老师共用一个目录即可）；
  - 导入 → 每 60 秒 + 手动 `🔄 刷新` 扫 `inbox/`：解析 → 版本检查 → **Ed25519 验签**
    → **只认 peers.json 已信任作者** → `event_id` 幂等 → 应用（含班级隔离）→
    成功（含重复）移入 `imported/` 归档；**失败留原地**并告警。

### 包格式

包 = `OutboxPackage{format, display_name, event}`，核心是 hub-p2p 的 `SignedEvent`
（与通道 A 同一套签名/验签/幂等代码）：Ed25519 签名覆盖 `event_id`、作者、时间戳、
负载（复合键学生 id、分数、`exam_type`/work_type）。**篡改任何字段都会验签失败**。

> 与任务书的差异：原文是"复制到 sync_folder/outbox/ 再由对方导入 inbox"——那需要
> 一个没人运维的搬运进程，故合并为直写 `inbox/`（幂等保证多人扫同一目录也安全）。

### 链路保证

- **两通道同一条事件**：`P2pSync` 在本地用同一把身份密钥签名，先导出离线包、
  再把**同一个** `SignedEvent` 交给 hub-p2p 的 `NodeReq::PublishSigned` 广播——
  同事走 A 或 B 收到的是同一条，幂等表去重，不会各算一次。
- **AP 隔离降级**：广播失败只是状态栏 ⚠️ + 降级警告，离线包已落盘；本地预警照算。

## 手动验证步骤

### 通道 A（双机 / 双进程）

```powershell
powershell -ExecutionPolicy Bypass -File .\p2p_two_node_smoke.ps1
```

脚本建两套运行目录（B 错开端口 4101/4102）、`HW_HEADLESS=1` 自动信任、
断言双方日志出现"已连同事数 = 1"。真双机则各跑一次 exe，放行防火墙 TCP 4001/4002，
互点"✅ 信任"后 A 批改 → B 圆点变色，B ack → A 变绿。

### 通道 B（AP 隔离模拟）

1. **造隔离环境**：把 A、B 两台电脑接在不同 VLAN / 开启 AP 隔离；或单机模拟——
   断开网络（拔网线/关 Wi-Fi），只保留一个双方都能写的共享目录。
2. **配置共享目录**：A、B 都在状态栏 `📁 设置同步文件夹` 填同一个目录
   （如 `\\fileserver\teacher-share\drafftink`；单机模拟就填两个不同的本地目录，
   再手动把 A 的 `inbox/*.json` 拷到 B 的 `inbox/`，等价于"人工共享盘"）。
3. **A 批改**：A 上给某学生录一次成绩 → 检查 `data/outbox/` 与
   `<sync_folder>/inbox/` 各出现一个 `{event_id}.json`。
4. **B 导入**：B 等 60 秒（或点 `🔄 刷新`）→ 状态栏出现
   `📦 文件同步模式（上次同步：…，收 1 条 / 发 0 条）`，对应学生圆点变色；
   包被移入 `imported/`。
5. **幂等**：把同一个包再拷回 `inbox/` → B 再扫一轮显示"收 0 条"，数据不重复。
6. **签名验证**：手工把包里 `"score":88.0` 改成 `98.0` → B 日志出现
   "离线包验签失败，疑似篡改或伪造"，文件留在原地不被应用。
7. **陌生作者**：用一台**没被 B 信任过**的电脑（新 identity）导出的包放进 inbox →
   B 拒绝并提示"作者不在信任名单"（先在 A/B 间完成 TOFU 信任后才会收）。
8. **恢复在线**：网络恢复后通道 A 自动接上（周期重传 + 幂等补齐），状态栏
   回到 `🔗 已连 N 位同事`。

## Release 冒烟

```
cargo build --release --offline
target\release\hw-tracker.exe
```

首启向导选模式 → `data/` 下生成 `identity.key`、`peers.json`（空列表）、
`config.json`；状态栏显示 `📱 单机模式（未发现同事，本地功能照常）`，不弹错误。
