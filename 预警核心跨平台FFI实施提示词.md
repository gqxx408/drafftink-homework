# 任务：将预警核心编译为 Android / 鸿蒙原生共享库（FFI）

## 0. 决策（已定，不得重新论证）

- **目标不是把 `homework-core` 原样塞进 `.so`**，而是建立
  「平台无关 domain/状态机 + 可替换 I/O 端口 + 双桥接适配器」：
  - Android：`cdylib` + **uniffi-rs**（生成 Kotlin/JNA 绑定，Mozilla 官方路径）
  - 鸿蒙 NEXT：`cdylib` + **ohos-rs / napi-ohos**（`#[napi]` → `.so` + `index.d.ts`，ArkTS 直接 `import`）
- **共享代码比例 >80%**：只有 `bindings/` 两个薄适配层不同，`homework-core` 一份共用。
- **绝不**在同一 `.so` 中混用 UniFFI 与 napi 两套 FFI 体系（攻击面、符号冲突、审计成本）。
- **不做**把 P2P/SQLite 全量搬到移动端的假设；按第 5、7 节裁剪。
- **预警判定唯一源不变**：仍只走 `hub_core::warning_model`，Kotlin/ArkTS 端绝不自己算阈值。

## 1. workspace 目标结构

```
crates/
├── homework-core            # 领域模型/预警规则/状态机/迁移SQL/错误码
│                             # ❌ 禁止依赖 android / ohos / jni / napi
├── homework-ports          # trait：Storage / Transport / Clock / Crypto / Logger
├── homework-storage-sqlite # 默认 rusqlite(bundled)；sqlx 仅桌面/测试
├── homework-transport-rustls# WebSocket/relay；P2P 实验性 feature 门控
└── bindings/
    ├── android-uniffi      # cdylib + uniffi scaffolding → Kotlin
    └── harmony-napi        # cdylib + napi-ohos scaffolding → index.d.ts
```

**分层红线**：core 不得出现 `#[no_mangle]`、不得调用 `JNIEnv*`、不得调用 `napi_env*`。
所有 I/O、文件路径、时钟、随机、日志、网络、密钥均通过 `Arc<dyn Trait + Send + Sync>` 端口注入。

验收命令（依赖树除 bridge crate 外必须为空）：
```bash
cargo tree --target aarch64-linux-android  | grep -E "android|jni"  | wc -l
cargo tree --target aarch64-unknown-linux-ohos | grep -E "napi|ohos" | wc -l
```

## 2. 依赖裁剪（决定成败）

### 2.1 SQLite：移动端默认 rusqlite，不用 sqlx
SQLx 的 SQLite 驱动本身运行时无关，但 `SqlitePool` 需要运行时做超时与内部管理任务；
移动端没必要让每个查询进 tokio 线程池。
- 默认：`rusqlite = { version = "0.31", features = ["bundled"] }`
  （bundled 消除系统 SQLite 版本/API 不一致，代价 +数百KB~几MB）
- 桌面/CLI/测试：保留 `sqlx` 做离线宏与连接池
- `homework-core` 只看到 `trait Repository`，不关心 driver
- **线程模型**：每 Core 一个 serial native executor 串行提交 SQL；
  大结果集**分页** `query_page(offset, limit)`，绝不跨 FFI 返回千行
- 必须实测：`PRAGMA journal_mode=WAL`、`busy_timeout`、savepoint、中断恢复、加密扩展、大小写排序

### 2.2 Tokio：单例，不每次调用新建 runtime
```rust
pub fn new_runtime() -> RuntimeHandle {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2).max_blocking_threads(16)
        .thread_name("homework-rt").enable_all().build()?;
    RuntimeHandle { handle: rt.handle().clone() }
}
```
- runtime 存为 `Box::leak` 或长期 `Arc`，返回 `Handle`；不跨 FFI 保存 `EnterGuard`
- 关闭顺序：取消任务 → 关 listener/P2P → flush & 关 DB → drop runtime
- JNI 线程回调 Java **必须 attach**：`JavaVM::attach_current_thread_permanently()`
  （在 tokio `on_thread_start` 调用）

### 2.3 TLS：rustls + ring，不 vendor OpenSSL
Android/鸿蒙用 `rustls` + `webpki-roots`；`native-tls` 依赖系统 OpenSSL，NDK sysroot 里强编风险高。
许可证与 SBOM 必须登记：`ring`、`aws-lc-rs`、SQLite、zlib。

### 2.4 P2P：编译 ≠ 可用，必须分层 + relay 兜底
按四层处理：应用协议 → 传输 → 系统网络能力 → 打洞。
- 可用：TCP/TLS WebSocket（Android 易、鸿蒙需权限验证）
- 能力门控：UDP 发送、mDNS/DNS-SD、NAT 打洞、UPnP/ICE、长连接后台保活
- **必须**：服务端 relay fallback；对称 NAT / UDP 封锁 / 后台省电下自动降级
- 鸿蒙先证明 `DatagramSocket/UDP` 可用，再启用 UDP 打洞 feature
- STUN/TURN、本地区域探测、relay 地址由原生 App 通过普通 API 传入，**不让 Rust 读 `android.net.wifi` / `ohos.net.*`**
- 重连：指数退避 1s/2s/4s，上限 30s，加 jitter；断线记 error chain / TLS alert / NAT 类型
- 后台保活：用 FCM / 鸿蒙 Push Kit，不假设常驻 socket

## 3. 双端构建配置

### 3.1 Android
```toml
# bindings/android-uniffi/Cargo.toml
[lib]
crate-type = ["cdylib"]
[dependencies]
homework-core = { path = "../../homework-core", features = ["storage-rusqlite"] }
uniffi = "0.32"
```
```bash
rustup target add aarch64-linux-android
# NDK r25+，CI 锁定版本
cargo ndk -t arm64-v8a -o app/src/main/jniLibs \
  build -p android-uniffi --release
uniffi-bindgen generate --library target/aarch64-linux-android/release/libhomework.so \
  --language kotlin --out-dir android/bindings
```
- **主推 ABI**：`arm64-v8a`；debug 另验 `armeabi-v7a`、`x86_64`
- Android 15/16 的 16KB 页面对齐：linker flags 加 `-Wl,-z,max-page-size=16384`
- **R8/ProGuard 必须保留** UniFFI/JNA 生成类、构造器、方法（否则 `UnsatisfiedLinkError`）
- release profile：`opt-level="s"` 或 `"z"`、`lto=true`、`codegen-units=1`、`strip=true`、`panic="abort"`
  （与 core 的 `catch_unwind` 边界协调）

### 3.2 鸿蒙 NEXT
```toml
# bindings/harmony-napi/Cargo.toml
[lib]
crate-type = ["cdylib"]
[dependencies]
napi-ohos = "1.2"          # MSRV 1.88.0，默认 tokio；轻量可评估 ohos-ffrt
napi-derive-ohos = "1.2"
homework-core = { path = "../../homework-core", features = ["storage-rusqlite"] }
```
```rust
// build.rs
fn main() { napi_build_ohos::setup(); }
```
```bash
rustup target add aarch64-unknown-linux-ohos
export OHOS_NDK_HOME=<鸿蒙SDK>/native
ohrs build --arch aarch --release   # 默认 arm64-v8a/armeabi-v7a/x86_64
```
- **主推 ABI**：`arm64-v8a`；`x86_64` 仅模拟器
- 产物：`libs/arm64-v8a/libhomework.so` + `dist/index.d.ts`
- `oh-package.json5`：声明 `name`、`types`、版本；`build-profile.json5`：
  `externalNativeOptions.path` / `abiFilters` / `nativeLib`
- **ArrayBuffer 优先于 Buffer**（ArkTS 对 Buffer 支持不佳）

## 4. 统一门面（同一领域 API，不同异步句柄）

UniFFI 导出（Android）：
```rust
#[uniffi::export]
fn create_core(config: CoreConfig) -> Result<Arc<Core>>;
#[uniffi::export]
impl Core {
    fn start(self: Arc<Self>) -> Result<()>;
    fn submit_command(self: Arc<Self>, cmd: Command) -> Result<JobId>;
    fn cancel(self: Arc<Self>, id: JobId) -> Result<()>;
    fn get_alerts(self: Arc<Self>, after: AlertCursor, limit: u32) -> Result<AlertPage>;
}
#[uniffi::export(callback_interface)]
pub trait CoreEventCallback: Send + Sync {
    fn on_event(&self, event: CoreEvent);
    fn on_error(&self, error: CoreError);
}
```
- UniFFI 的 `async` 由 Kotlin 协程运行时驱动，Rust 不要求自己起 event loop
- **取消不自动传播**：必须显式 `cancel(job_id)`，Rust 用
  `CancellationToken::child_token` + `tokio::select!`；
  Kotlin `invokeOnCompletion { core.cancel(id) }`
- Object 是 `Arc`，**不依赖 GC 释放**：提供 `Core.dispose()` / `Subscription.close()`，
  Kotlin 用 `use {}`，防止循环注册 callback 泄漏

ohos-rs 导出（鸿蒙，同门面）：
```rust
#[napi]
pub struct HomeworkCore { inner: Arc<Core>, runtime: Arc<Runtime> }
#[napi]
impl HomeworkCore {
    #[napi(factory)] pub fn create(config: CoreConfig) -> Result<Self>;
    #[napi] pub fn start(&self) -> Result<()>;
    #[napi] pub async fn submit_command(&self, cmd: Command) -> Result<JobId>;
    #[napi] pub fn cancel(&self, id: JobId) -> Result<()>;
    #[napi(ts_args_type = "(event: CoreEvent) => void")]
    pub fn subscribe(&self, cb: Function<CoreEvent>) -> Result<SubscriptionId> {
        let tsfn = ThreadsafeFunction::create(env.raw(), cb, 0, |ctx| Ok(Vec::new()))?;
        self.inner.subscribe_tsfn(tsfn)
    }
}
```
- **ArkRuntime 不是线程安全的**：Rust worker 禁止调用 ArkTS 对象，
  **唯一回传路径 = `napi::ThreadsafeFunction`**，UI 状态更新在 ArkTS runtime 中完成
- 回调批聚合：每批 16~64 条、10~50ms 合并，带 backpressure；UI 慢则丢弃中间进度，只留终态

## 5. 类型与错误（只穿稳定 DTO）

| Rust | Kotlin / ArkTS | 规则 |
|------|---------------|------|
| `bool/u32/i64/f64` | `Boolean/Int/Long/Double` / `boolean/number` | JS `number` 仅 53-bit 安全整数 |
| `String` | `String` / `string` | 全 UTF-8，校验无 NUL；大文本分页 |
| `Vec<u8>` | `ByteArray` / `Uint8Array` | 默认复制，记长度上限 |
| `Option<T>` | 可空 / `T \| null` | 不用 `Option<&str>` 偷传引用 |
| `Vec<T>` | `List<T>` / `T[]` | 限 1000 项或分页 |
| `enum` | sealed/enum / union | 不重排不删字段，未知变体 → `UnexpectedVariant` |
| `Result<T,E>` | 异常 / `Promise` | E 稳定枚举，不暴露 `anyhow` 格式 |
| `Uuid` / `BigDecimal` / `Date` | `String` / `string` / RFC3339 | 避免 bigint 与浮点精度坑 |
| `Arc<dyn Trait>` | callback interface / ThreadsafeFunction | 注册表 + 订阅 ID + 取消 API |

- `HashMap` 不表达已知 schema，改定义 `Record`
- **禁止 Rust panic 穿越 FFI**：导出函数全 `Result<T, CoreError>`；
  `catch_unwind` 包装、CI `#![deny(clippy::unwrap_used)]`（允许列表）
- 负向测试：非法 UTF-8、空 handle、超长 buffer、重复 ID、错误 enum tag

## 6. 安全与生命周期

- **`teacher_id` 绝不来自前端**：从 App 登录态（Android Account/鸿蒙 Ability 认证）注入，
  命令签名里不含 teacher_id 参数
- SQL 全参数化；不把任意 SQL 字符串跨桥
- 密钥不进日志、错误、崩溃报告、`CoreError` 的 display
- 网络消息设大小/帧数上限
- 日志脱敏：默认只输出 level/domain/job_id/时延；DB 绑定值、token、手机号、P2P 信令进 DEBUG 层
  （Android `android_logger`，鸿蒙 `hilog` binding，attach 正确；初始化失败不阻启动）
- 学生 ID 一律 `hub_student_id(class_id, student_number)`，禁裸学号
- 事件必须带 `exam_type`

## 7. 分阶段实施（不要一步到位）

| 阶段 | 内容 | 周期 |
|------|------|------|
| **S1** | 拆 `homework-ports` + `homework-storage-sqlite`（rusqlite/bundled）+ JSON DTO；桌面跑真实 SQLite 与 mock transport 测试；**不写任何 FFI 代码** | 1~2 周 |
| **S2** | 先 Android：UniFFI 暴露 create/start/command/query/subscribe/cancel/dispose；Kotlin 协程 + Dispatchers.IO + try/finally；JNA/ProGuard/ABI 校验 | 1~2 周 |
| **S3** | 再鸿蒙：harmony-napi 复用 core 与 DTO，只重写 transport/storage 适配器；真机矩阵（最低支持版本 + 当前版本） | 1~2 周 |
| **S4** | 条件启用 P2P：先 WSS relay + 重连，再受控 Wi-Fi/蜂窝/对称 NAT 验 UDP/mDNS，最后打洞；实验 feature 可热关、崩溃自动回退 relay | 持续 |

## 8. 验收门槛

### 架构
- core 依赖树不含 android/jni/napi/ohos（除 bridge）
- `cargo deny check license`、SBOM、漏洞扫描通过
- feature 矩阵覆盖 `default / android / harmony / sqlx-offline / p2p-experimental`
- 双端共享状态机单测 + 契约测试（JSON/SQL/schema/错误码一致）

### 构建
- Android：`libhomework.so` (arm64-v8a) + Kotlin 绑定；
  `file` / `readelf -d` 验 ELF、SONAME、NEEDED（无 `libc++_shared.so` 重复、无未解析符号）
- 鸿蒙：`.so` (arm64-v8a) + `index.d.ts`；`llvm-objdump -p | grep SONAME`；
  只依赖允许的 `libace_napi.z.so` 与系统库
- release 开 strip/LTO，测 APK/HAP 增量体积；提交 `Cargo.lock`、NDK/SDK 版本清单

### 运行时
- 冷启动、规则加载、单条预警、批量写入、WS 首字节时延设基线
- 30 分钟循环 + 1000 次重连 + 页面反复进出后：内存、fd、订阅数、活跃连接、DB 事务、runtime task **不增长**
- 取消后：task / transaction / statement 全部关闭
- DB：WAL、checkpoint、busy timeout、损坏注入恢复、磁盘满、只读 fs、并发事务

### 双端一致（最重要）
**同一份 `hw.db`、同一份学生/作业/成绩数据**：
- Android App 计算的预警等级/圆点颜色
- 鸿蒙 App 计算的预警等级/圆点颜色
- 桌面端（Tauri/Vue）计算的预警等级/圆点颜色
**三者必须逐条一致** —— 这是"双判定源"是否复发的照妖镜。

### 真机矩阵（鸿蒙不可用模拟器结果替代）
- Android：arm64-v8a 真机 × 最低支持 API + 当前；弱网、Doze、权限撤销、低存储
- 鸿蒙：arm64-v8a 真机 × 最低支持 API + 当前；后台管控、权限弹窗、UDP 可达性

## 9. 输出
- `homework-ports` / `homework-storage-sqlite` 拆分代码与 DTO 定义
- `bindings/android-uniffi`：`lib.rs` + `uniffi.toml` + build 脚本 + 生成的 Kotlin + JNA  glue
- `bindings/harmony-napi`：`lib.rs` + `build.rs` + `index.d.ts` + `oh-package.json5`
- Gradle / `build-profile.json5` 配置、ProGuard 规则、ABI 校验脚本
- 契约测试（两端同一 core 输出 JSON 比对）
- 真实设备实测结果：**预警一致性表**（Android vs 鸿蒙 vs 桌面）、内存/fd 基线、
  P2P relay fallback 成功率、冷启动时延
