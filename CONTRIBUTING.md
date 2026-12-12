# 贡献指南

本仓库是本地优先的作业 / 成绩管理工具。贡献前请先接受一条核心纪律：**判定逻辑只有一份，平台壳层只做翻译**。任何跨端行为分叉都按缺陷处理，而不是按“平台差异”放过。

---

## 1. Workspace 布局与排除项

当前 workspace 有 15 个成员：14 个 `crates/*` 加 `apps/desktop-tauri`。根 `Cargo.toml` 使用 `default-members = ["apps/desktop-tauri"]`，所以仓库根目录的 `cargo build` / `cargo run` 只构建桌面端，全量检查必须显式写 `--workspace`。

| 目录 | 角色 |
| --- | --- |
| `crates/homework-ports` | trait 与跨 FFI 稳定 DTO，零 I/O、零 GUI、零 FFI 框架 |
| `crates/homework-domain` | 预警快照合并与唯一判定函数，纯函数、零 driver |
| `crates/homework-core` | 桌面内核与编排层；持有状态机，SQL 仅留在明确的桌面存储边界 |
| `crates/homework-sync`、`crates/hub-p2p-types` | 事件签名、溯源 id、同步协议；后者刻意剥离网络栈 |
| `crates/ga-core`、`crates/itembank-core` | 成绩分析与题库内核，各自配 CLI |
| `apps/desktop-tauri`、`apps/desktop-vue` | Tauri v2 壳与 Vue 3 前端（前端不是 Cargo 成员） |
| `bindings/android-uniffi`、`bindings/android` | Android UniFFI 绑定生成与 Kotlin / Compose 应用 |
| `bindings/harmony-napi`、`bindings/harmony-app` | HarmonyOS NEXT 的 napi-ohos 绑定与 ArkTS 应用 |

`exclude` 不是历史垃圾，改动前必须理解原因：

- `apps/desktop-vue`：非 Rust crate，放进来会让 Cargo 找不到 `Cargo.toml`。
- `crates/homework-storage-sqlite`：移动端 driver，名字是历史遗留，当前实现是 **fjall 3.x**（纯 Rust LSM、零 C、零 `libsqlite3-sys`）。它被排除是为了让跨 driver 对拍先由桌面侧生成黄金文件，并让移动端 driver 不污染桌面构建；不是因为目前的符号冲突。
- `bindings/android-uniffi`：链 uniffi，且只面向 Android。spec §8 要求 core 依赖树不含 `android` / `jni` / `napi` / `ohos`（bridge 除外）；放进 workspace 会把 FFI 框架带进整体依赖树。
- `bindings/harmony-napi`：链 napi-ohos，目标是 `aarch64-unknown-linux-ohos`，桌面与 Android 构建都不应编译它。

被排除的 crate 不能继承 `[workspace.dependencies]`，必须用显式 `path` 依赖，并进各自目录单独验证。

---

## 2. 四层架构与默认红线

依赖方向固定为 **ports → domain → core → adapters**，不得反向依赖。

| 层 | 位置 | 允许做什么 | 禁止做什么 |
| --- | --- | --- | --- |
| ports | `crates/homework-ports` | 定义 trait、稳定 DTO、错误码与快照结构 | 不碰 I/O、运行时、GUI、FFI 框架；不反向依赖 core |
| domain | `crates/homework-domain` | 纯函数合并快照、输出唯一判定结果 | 不依赖 sqlx / fjall / libp2p；不读时钟、文件、网络 |
| core | `crates/homework-core` 及各业务内核 | 编排状态机、组合 ports 与 domain | 不直接写 UI，不认识 JNI / napi 类型；外部能力经 `Arc<dyn Trait + Send + Sync>` 注入 |
| adapters | `apps/*`、`bindings/*`、存储与传输 driver | 参数校验、DTO 转换、错误码映射、线程调度、平台 SDK 调用 | 不复制阈值，不重写判定，不自行造业务口径 |

默认红线：默认依赖树零 FFI 框架；ports 与 domain 零 I/O；Kotlin / ArkTS / Vue 只消费 core 给出的结果与稳定错误码。禁止在 core / ports / domain 出现 `#[no_mangle]`、`JNIEnv*`、`napi_env*`；禁止把 Android 与 HarmonyOS 两套 FFI 体系混进同一个 `.so`。新增平台能力时先加 trait，再在 adapter 里实现，最后让调用方注入。

取消语义必须显式：取消 token 不自动向子任务传播；关闭顺序遵循“取消任务 → 关 listener → flush DB → drop runtime”。错误码走 `drafftink-contracts` 的稳定值，错误信息与日志不得包含身份文件、token、手机号或数据库绑定值。

---

## 3. 双 driver 隔离：桌面 sqlx 与移动 fjall

桌面端用 sqlx + SQLite；移动端用 `crates/homework-storage-sqlite` 的 fjall 驱动（纯 Rust、零 C）。两者实现同一份 ports trait，并共用 `homework-domain` 的判定函数：**共享的是 trait 与判定逻辑，不是 driver**。

- 新增存储行为时，两端都要有对应测试；快照字段、JSON 形状与判定口径必须一致。
- 不得为了“复用代码”把 sqlx、`libsqlite3-sys`、rusqlite 或 `libp2p` 网络栈拖进 `homework-sync` / 移动端 binding。`libp2p-identity` 是允许的纯 Rust 加密原语，不是网络栈。
- 目录名 `homework-storage-sqlite` 是遗留名称；新代码请按 fjall 语义命名，不要残留“直接执行 SEED_SQL”的假设。
- 跨 driver 对拍通过黄金文件交换，不靠同进程对跑；黄金文件在 `target/parity/`，不要提交。

---

## 4. Android UniFFI 与 HarmonyOS NAPI 双 binding 一致性

依据 `预警核心跨平台FFI实施提示词.md` §8：同一份 `hw.db` / 同一份种子数据下，桌面端、Android、HarmonyOS 计算出的预警等级与圆点颜色必须逐条一致。

- Android：`bindings/android-uniffi` 产出 `libhomework_android_uniffi.so`（arm64-v8a 为主，x86_64 供模拟器）与 Kotlin 绑定；`bindings/android` 只做 Compose UI 与协程调度，FFI 调用放在 `Dispatchers.IO`。
- HarmonyOS：`bindings/harmony-napi` 产出 NAPI `.so` 与 `index.d.ts`，目标 `aarch64-unknown-linux-ohos`；需 OHOS NDK，当前不进 CI，改动后必须本地验证并附结果。
- 两端只重写 adapter：storage / transport / clock / logger 由 trait 注入；DTO、错误码、阈值与判定函数从 ports / domain 共用。禁止在 Kotlin 或 ArkTS 里补一段“折中”判定。
- 新增或修改 FFI 方法时，同步两端导出签名、DTO 字段、错误码与契约测试；只改一端视为不完整。
- Android ABI 验收检查 ELF 机器类型、ELF64、SONAME、NEEDED（不得重复依赖 `libc++_shared.so`）、强链接未解析符号与 Kotlin 七方法 / `CoreEventCallback`。Hex 体积变化要在 PR 中说明。

---

## 5. 验证命令（全部 release）

提交前按改动范围执行；不要用 debug 结果作为验收依据。

```bash
# workspace 常规门禁（CI 也跑这三条）
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
cargo build --workspace --release

# 默认成员与前端
cargo build --release
npm run build --prefix apps/desktop-vue

# Android binding 单独验证（独立 workspace）
cargo test --release --manifest-path bindings/android-uniffi/Cargo.toml
bash scripts/build-android.sh release
(cd bindings/android && ./gradlew assembleRelease)

# HarmonyOS binding 单独验证（需 OHOS NDK）
(cd bindings/harmony-napi && cargo build --release --target aarch64-unknown-linux-ohos)
```

跨 driver / 跨 binding 改动还要跑：

```bash
bash scripts/verify-parity.sh
bash scripts/verify-judgment.sh
```

`verify-parity.sh` 依赖桌面侧先生成黄金文件；`verify-judgment.sh` 比对 `warning_id | severity | reason | status` 指纹，刻意不含墙钟时间。两者覆盖 Android 与桌面的双端一致性；HarmonyOS 改动须额外说明如何在三端口径下保持相同。

---

## 6. Guard 脚本清单

这些脚本是架构红线的可执行形式，红了不要改脚本阈值，先改依赖方向。

| 脚本 | 守护什么 |
| --- | --- |
| `scripts/check-sync-deps.sh` | `homework-sync` 不得链 sqlx / `libsqlite3-sys` / rusqlite / libp2p 网络栈；`libp2p-identity` 允许 |
| `scripts/check-port-boundaries.sh` | ports / domain / core 依赖树不含 `android` / `jni` / `napi` / `ohos`；domain 零 driver；移动端 driver 保持排除 |
| `scripts/verify-android-abi.sh` | `.so` 的 ELF、SONAME、NEEDED、未解析符号、体积与 Kotlin 绑定完整性 |
| `scripts/verify-parity.sh` | sqlx ↔ fjall 快照一致、domain 纯函数自测、旧引擎与新判定层回归 |
| `scripts/verify-judgment.sh` | 桌面与移动的判定结果指纹一致（等级 / 原因 / 处理状态） |

`check-sync-deps.sh` 与 `check-port-boundaries.sh` 建议放在 clippy 前跑；Android ABI 脚本由 `build-android.sh` 自动调用。`cargo deny check license` 按 `deny.toml` 执行，涉及依赖变更时一并运行。

---

## 7. CI 门禁

`.github/workflows/ci.yml` 的 `verify` job 顺序为：前端类型检查与生产构建、`cargo clippy --workspace --all-targets --release -- -D warnings`、`cargo test --workspace --release`、`cargo build --workspace --release`、Android UniFFI host target release 测试。桌面 job 三平台 release 打包；Android job 调 `bash scripts/build-android.sh release` 并做 ABI 验收与 Gradle release 打包。tag / nightly / stable 只由 `version` 与 `release` job 处理。

CI 未覆盖 HarmonyOS 与真机矩阵；这部分由提交者在 PR 中补充本地验证记录。

---

## 8. PR 清单

- [ ] 说明改动目的、涉及层（ports / domain / core / adapters）与默认构建是否受影响。
- [ ] 没有在 UI 或 binding 里复制业务判定；DTO、错误码与取消语义保持跨端一致。
- [ ] 若改了 core API、trait、DTO 或 FFI 方法，Android UniFFI 与 HarmonyOS NAPI 两端已同步或明确标注待办原因。
- [ ] 若改了存储或同步，sqlx / fjall 双 driver 隔离仍成立，guard 脚本全部通过。
- [ ] 第 5 节相关 release 命令已跑，附上结果摘要；未跑的项说明原因。
- [ ] 未提交 `target/parity/`、`.so`、APK / HAP、密钥、`Cargo.lock` 以外的生成物；依赖变更同时提交 `Cargo.lock`。
- [ ] 涉及预警等级、圆点颜色或错误文案的变化，给出 §8 三端一致性证据（至少含自动比对指纹）。
