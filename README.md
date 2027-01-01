# drafftink 作业管理

本地优先的教师作业与成绩管理工具：在老师自己的电脑上完成建班、导入名单、批改、预警与学期报告；同一 WiFi 下的同事电脑可自动发现并同步，也可以用共享文件夹 / 网盘 / U 盘离线同步。完全单机可用，断网不影响批改。

## 老师怎么用（3 步）

1. 从 [Releases](../../releases) 下载对应平台安装包：Windows `.msi` 或 NSIS `-setup.exe`，Linux `.deb` / `.rpm` / `.AppImage`，macOS `.dmg`，Android `.apk`。
2. 安装并打开；首次启动注册账号（用户名 + 密码 + 显示名）。
3. 建班级 → 导入学生名单（xlsx）→ 添加作业 → 批改 → 保存。

### 多位老师怎么共享

- 启用 C/S 模式：部署服务端（PG + hub-api），在登录页填服务器地址，多名老师共用同一份数据。
- 完全离线也行：不填服务器地址就是单机模式，所有功能都在本地。

### 数据在哪

- 桌面端：软件目录下的 `data/`（SQLite 主库），建议定期备份整个目录。
- Android：App 私有目录下的 redb 数据库。
- `identity.key`、`hub_secret`、`*.pem`、`*.key`、`peers.json` 等是身份与密钥文件，**绝不入库、绝不外发**；泄露意味着老师身份可被冒用。

## 功能一览

| 功能 | 说明 |
| --- | --- |
| 班级 / 学生 / 作业 | xlsx 名单导入、成绩网格编辑、作业与提交记录 |
| 预警 | 作业未交 / 成绩异常等预警规则，快照合并后唯一判定 |
| 错因分析 | BKT-lite 掌握度 + SM-2 复习间隔，知识点树与错因标签 |
| 可视化 | 班级热力图（ECharts）、成绩分布、学生个人画像 |
| 学期报告 | 个人版与班级教学质量版，原始分数 + 百分位表述，PDF 经原生“另存为”导出 |
| 题库 | 录入 / 去重 / CTT 回写 / 组卷（独立 CLI 内核） |
| 共享 | C/S 模式下服务端 PG 统一存储，多老师实时共用 |

## 技术架构

分层原则：**依赖方向恒为 端口 → 领域 → 内核 → 壳**；跨语言 DTO 收敛在 `homework-ports`，`homework-core` 不依赖任何 FFI，Android 只通过 UniFFI 调用内核。

| 层 | 目录 | 说明 |
| --- | --- | --- |
| 端口 / DTO | `crates/homework-ports` | trait 与稳定 DTO，零 I/O |
| 领域判定 | `crates/homework-domain` | 预警等纯函数，零 driver 依赖 |
| 桌面内核 | `crates/homework-core` | sqlx + SQLite 门面，Tauri 命令薄封装 |
| 移动存储 | `crates/homework-storage-sqlite` | 名称是历史遗留，实际为 redb（纯 Rust，零 C） |
| 移动同步 | `crates/homework-sync`、`crates/homework-transport-tcp` | 手机 ↔ 电脑 TCP 同步（事件签名、溯源 id） |
| 分析 / 题库 | `crates/ga-core`、`crates/itembank-core` | 成绩分析、题库内核（各自带 CLI） |
| 桌面壳 | `apps/desktop-tauri`、`apps/desktop-vue` | Tauri v2 + Vue 3 / Vite / ECharts / vxe-table |
| Android | `bindings/android-uniffi`、`bindings/android` | UniFFI 绑定生成 + Kotlin / Compose UI |
| 鸿蒙（实验） | `bindings/harmony-napi`、`bindings/harmony-app` | napi-ohos，需 OHOS NDK，暂不入 CI |

四个不可妥协的工程约束（改动前先跑对应验证）：

- §4 取消语义：取消不自动传播，需显式 `CancellationToken`。
- §5 稳定错误码：跨桌面 / Android 的错误码与 DTO 一致。
- §6 错误信息不含密钥：日志与返回值不得泄露身份文件 / 凭据。
- §8 双客户端 binding 一致性：桌面与 Android 共用同一份判定逻辑与 DTO。

### C/S 模式（可选：服务端共享）

单机模式是默认形态，全部功能在本地跑。若要多名老师共用同一份数据（跨网络、无需 P2P 组网），可启用 C/S 模式：

| 组件 | 说明 |
| --- | --- |
| PostgreSQL（Podman 容器 `postgres`） | 权威数据源（业务库 `drafftink_homework`）；本项目当前部署为 PG 17 + 用户 `myuser` |
| `crates/hub-api` | axum 服务端，承载认证 + 业务读写端点；JWT 鉴权 |
| 桌面端 | 配 `HUB_API_URL` 即切到 C/S 模式 |

**单一开关**：只认 `HUB_API_URL`——配了非空 URL 就是 C/S 模式，未配就是单机模式。历史上的 `HUB_GRADE_SOURCE` 双开关已删除，避免出现「认证在服务端、数据在本地」的分裂状态。

```bash
# 1. 起 PG（Podman；口令只走环境变量，不写进代码或仓库）
podman run -d --name postgres \
  -e POSTGRES_USER='myuser' -e POSTGRES_PASSWORD='<你的口令>' \
  -e POSTGRES_DB='drafftink_homework' \
  -p 5432:5432 -v pgdata:/var/lib/postgresql/data docker.io/library/postgres:17

# 2. 起 hub-api（默认监听 127.0.0.1:8080，用 HUB_ADDR 改）
HUB_JWT_SECRET='<长随机串>' HUB_PG_URL='postgres://myuser:<你的口令>@127.0.0.1:5432/drafftink_homework' \
  cargo run --release -p hub-api

# 3. 桌面端指向它
export HUB_API_URL='http://127.0.0.1:8080'
```

要点：

- **`HUB_JWT_SECRET` 必填**：release 构建缺省会拒绝启动（debug 构建回退 dev-secret 并告警）。
- **两库分工**：`school-hub.db`（中枢库，账号/JWT/预警）+ PG 业务库（班级/学生/作业/提交/错题/知识点），用 `HUB_PG_URL` 指向 PG；不配 `HUB_PG_URL` 时业务端点返回 503。
- **测试库**：真 PG 集成测试需要单独的 `drafftink_migrate_test`（避免污染业务库），schema 从主库 `pg_dump --schema-only` 复制。跑测试时设 `HUB_PG_TEST_DB=drafftink_migrate_test HUB_PG_HOST=127.0.0.1 HUB_PG_PORT=5432 HUB_PG_USER=myuser HUB_PG_PASS=<你的口令>`——**不设 `HUB_PG_TEST_DB` 时测试会静默跳过，0.00s 的「通过」是假通过**。
- **认证方式**：容器内 `pg_hba.conf` 对 127.0.0.1 是 `trust`，但宿主 TCP 连入走 `scram-sha-256`，所以口令仍必须正确。容器内 `psql` 测口令会假通过，要从宿主侧验证。

- **PG 是唯一权威库**：C/S 模式下桌面端不再写本地 hw.db，也不再建本地教师影子账号。
- **单机模式**：不配 `HUB_API_URL` 时完全本地（hw.db），不依赖任何网络组件。
- **算法不复制**：BKT-lite 掌握度、SM-2 复习调度、热力图聚合等判定逻辑仍在 `homework_core::mistake` 内，PG 与 SQLite 共用同一份纯函数，不会漂移。学期 PDF 导出在 C/S 下是把服务端数据搬进内存 SQLite 后调同一份 `facade::export_pdf`。
- 详见 [`docs/cs-p2p-server-migration-plan.md`](docs/cs-p2p-server-migration-plan.md)。

#### 服务端 Podman 镜像

`hub-api` 可打成镜像跑（release 编译，非 root 运行，多阶段构建不带 toolchain/源码）：

```bash
bash scripts/build-hub-api-image.sh          # 产物 drafftink-hub-api:local

podman run -d --name hub-api \
  --network host \
  -v hub-api-data:/app/data \
  -e HUB_JWT_SECRET='<长随机串>' \
  -e HUB_ADMIN_PASSWORD='<管理员口令>' \
  -e HUB_PG_URL='postgres://myuser:<口令>@127.0.0.1:5432/drafftink_homework' \
  drafftink-hub-api:local
```

要点：

- **`HUB_JWT_SECRET` / `HUB_ADMIN_PASSWORD` 必填**：release 构建下前者缺省拒绝启动，后者不设会 `exit 1`（不提供弱口令兜底）。
- **网络**：镜像内默认监听 `0.0.0.0:8080`（二进制默认是 `127.0.0.1`，容器里必须改）。上例用 `--network host` 直连宿主 PG；若走网桥，把 PG 地址换成容器可路由的地址（如 `host.containers.internal`）。
- **卷**：`/app/data` 放中枢库 `school-hub.db` 与日志，用 named volume 持久化；容器重建不丢账号/预警。
- **path 依赖**：根 `Cargo.toml` 依赖同级的 `../drafftink-contracts`，所以构建脚本会把它精简后作为命名上下文传入——不能直接在仓库根 `podman build .`。
- **schema**：`hub-api` 启动时会**自动执行 `pg_schema::ensure_all`** 补齐 12 张表与 role/grade_level/exam_type 列（实测日志有 "schema 补丁已应用"），新库无需手工 DDL。
- **认证源**：PG 模式登录查 `PG.users`；`HUB_ADMIN_PASSWORD` 创建的 `admin` 账号在中枢库 `school-hub.db`，走 PG 认证时不能用它登录——教师账号请在 PG 里注册。
- **实测**：镜像 `localhost/drafftink-hub-api:local` 约 105 MB，`USER hub`（uid 999 非 root），`/app/data` 自动建 `school-hub.db` + `logs/`，`GET /api/classes` 无 token 返回 401。

## 目录速览

```text
apps/desktop-tauri/      Tauri v2 壳、tauri.conf.json、内核路径集成测试
apps/desktop-vue/        Vue 3 前端（package-lock.json 在此）
bindings/android-uniffi/ UniFFI crate（独立 workspace，需两步构建）
bindings/android/        Gradle 工程（Kotlin / Compose）
crates/                  内核、端口、领域、同步、分析、题库
scripts/                 build-android.sh、verify-android-abi.sh 等验收脚本
.github/workflows/ci.yml 构建与发布流水线
```

## 本地开发

环境：Rust stable、Node.js 20 LTS + npm、Git。Windows 需 WebView2 Runtime（Win10 1809+ 自带）与 VS C++ 构建工具；Linux 需 `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xdg-utils` 等；macOS 需 Xcode Command Line Tools。

```bash
npm ci --prefix apps/desktop-vue      # 前端依赖（含 Tauri CLI）

# 开发：两个终端分别执行
npm run web                           # 终端 1：前端 dev server，http://localhost:5173
npm run app                           # 终端 2：Tauri 开发窗口

# release 打包：脚本先做前端生产构建，再打 Tauri 包
npm run app:build
```

`tauri.conf.json` 的 `beforeDevCommand` / `beforeBuildCommand` 已置为 `null`。实测 Tauri 执行钩子的 cwd 与 `apps/desktop-tauri` 不一致，相对命令被解析到 `<repo>/desktop-vue`（不存在），Windows / Linux / macOS 三个 CI runner 都在这一步报 `ENOENT`。所以前端构建改由显式命令控制：`npm run app:build` 先跑 `vue-tsc + vite build`，再调 Tauri 打包；`npm run web` 单独拉起 dev server。前端产物写入 `apps/desktop-vue/dist`，Tauri 通过 `frontendDist: "../desktop-vue/dist"` 嵌入。

若只想打某一种安装包：

```bash
npm run web:build
cd apps/desktop-tauri
node ../desktop-vue/node_modules/@tauri-apps/cli/tauri.js build --bundles deb,rpm,appimage
```

> **不要给 `tauri build` 传 `--config '{...}'` 内联 JSON**：`beforeBuildCommand` 已在 `tauri.conf.json` 里置 null，这个覆盖本就多余；更要命的是 npm script 在 Windows 下经 `cmd.exe` 执行，单引号不是引用符，字面单引号被当成文件路径传给 CLI，报 `invalid value ''{...}'' ... os error 123`（PowerShell 里跑 `npm run` 同样会踩）。CI 用 `shell: bash` 所以没事，但本地跨平台脚本一律不加这个参数。

产物在**仓库根**的 `target/release/bundle/{msi,nsis,deb,rpm,appimage,dmg}/`——`apps/desktop-tauri` 是根 workspace 的成员，cargo 会把 `target/` 放在 workspace 根，而不是 crate 目录下；CI 的上传路径也基于这一点。

### 验证（全部 release 编译）

```bash
cargo test --workspace --release
cargo build --workspace --release
npm run build --prefix apps/desktop-vue          # vue-tsc + vite build
cargo test --release --manifest-path bindings/android-uniffi/Cargo.toml
```

### Android 构建

环境：JDK **17 或 21**（AGP 8.2.2 不支持 JDK 25）、Android SDK Platform 34、NDK `25.1.8937393`、`cargo-ndk`，并设置 `JAVA_HOME` / `ANDROID_NDK_HOME`。

```bash
bash scripts/build-android.sh release             # .so → Kotlin 绑定 → ABI 验收
cd bindings/android && ./gradlew assembleRelease  # release APK
```

脚本必须分两步：UniFFI 0.32 的 Kotlin 绑定要从**已编译的库**读元数据，所以先 `cargo build --lib --release`，再 `touch build.rs` 触发生成脚本。产物为 `arm64-v8a` 与 `x86_64` 两个 ABI；`scripts/verify-android-abi.sh` 校验 ELF、SONAME、NEEDED 与未解析符号。

release 签名密钥放在 `bindings/android/app/homework-release.jks`（已 gitignore），alias 固定为 `homework`；密码通过环境变量 `HOMEWORK_STORE_PASSWORD` / `HOMEWORK_KEY_PASSWORD` 提供。**签名一旦定下不能更换**，否则用户必须先卸载旧包才能安装新包。

## CI/CD 与版本规则

工作流：[`.github/workflows/ci.yml`](.github/workflows/ci.yml)。并行构建桌面三平台与 Android，全部 release 编译；任一环节失败则不发布。

| 触发方式 | 通道 | Release tag / 名称 |
| --- | --- | --- |
| push 到 `main` / `master` | nightly（预发布） | `nightly-YYMMDD-N` |
| push `stable*` 标签 | stable（正式） | `stable-YYMMDD-N` |
| 手动运行工作流并选择通道 | nightly / stable | 对应前缀 |

- `YYMMDD` 按**北京时间**；`N` 是当天该通道的第几次构建，**从 1 开始**，由仓库中已有 tag 的最大序号 +1 得出。同一 ref 的构建串行执行，避免序号撞车。
- 例：`nightly-261129-1`、`nightly-261129-2`、`stable-261201-1`。
- nightly 标记为预发布（prerelease），stable 为正式发布。
- `generate_release_notes` 会附上自动生成的提交摘要。

### 每个 Release 包含的产物

| 平台 | Runner | 产物 |
| --- | --- | --- |
| Windows | `windows-latest` | `.msi`、NSIS `-setup.exe` |
| Linux | `ubuntu-22.04` | `.deb`、`.rpm`、`.AppImage` |
| macOS | `macos-latest` (Apple Silicon) | `.dmg`（ad-hoc 签名） |
| Android | `ubuntu-22.04` | release 签名 `.apk`，文件名带版本号 |
| 全部 | — | `SHA256SUMS.txt` |

Linux 固定在 Ubuntu 22.04 构建，保证 AppImage 的 glibc 兼容性；macOS 用 ad-hoc 签名避免下载后被 Gatekeeper 判为损坏。正式分发仍需 Apple Developer 签名 / 公证与 Windows 代码签名。

### Android 签名 Secret（可选）

CI 不入库 keystore：优先用仓库 Secret 里的正式密钥，未配置才用临时密钥完成编译验证。

**0. 先确认是否已有 keystore（最关键的一步）**

```bash
ls -l bindings/android/app/homework-release.jks
```

**已有就继续用它，千万不要重新生成**——换密钥等于换 App 身份，已安装的用户必须先卸载旧包才能装新包。密钥丢失时只能换身份并提前公告。

**1. 确实没有 keystore 时，生成一个**

`-keystore` 用的是相对路径，必须先切到仓库根目录（按你的实际路径修改）：

```bash
cd "C:/My-project/My-Project/My-project/drafftink-homework"
ls bindings/android/app/build.gradle.kts   # 能列出说明目录正确
```

Git Bash（`\` 续行）：

```bash
"$JAVA_HOME/bin/keytool" -genkeypair \
  -keystore bindings/android/app/homework-release.jks \
  -alias homework -keyalg RSA -keysize 2048 -validity 10000 -storetype JKS \
  -storepass CHANGE_ME_STORE_PW -keypass CHANGE_ME_KEY_PW \
  -dname "CN=Drafftink, OU=Dev, O=drafftink, L=Unknown, ST=Unknown, C=CN"
```

PowerShell（**不支持 `\` 续行**，写成一行）：

```powershell
cd C:\My-project\My-Project\My-project\drafftink-homework
& "$env:JAVA_HOME\bin\keytool" -genkeypair -keystore bindings\android\app\homework-release.jks -alias homework -keyalg RSA -keysize 2048 -validity 10000 -storetype JKS -storepass CHANGE_ME_STORE_PW -keypass CHANGE_ME_KEY_PW -dname "CN=Drafftink, OU=Dev, O=drafftink, L=Unknown, ST=Unknown, C=CN"
```

alias 必须是 `homework`；密码请替换成自己的强密码并妥善备份。如果想沿用 `app/build.gradle.kts` 里的默认回落值，两个密码都用 `homework2026`，此时下面两个密码 Secret 可以不配。

> 若报 `FileNotFoundException: ...homework-release.jks (系统找不到指定的路径)`，是**当前工作目录不对**导致父目录找不到，不是密钥生成失败：`keytool` 不会自动创建多级目录。按上面的 `cd` 重跑即可；keystore 尚未生成，不会覆盖任何已有密钥。

**2. 转成单行 base64**

```bash
# Git Bash
base64 -w0 bindings/android/app/homework-release.jks > keystore.b64
```

```powershell
# PowerShell（直接复制进剪贴板）
[Convert]::ToBase64String([IO.File]::ReadAllBytes("bindings\android\app\homework-release.jks")) | Set-Clipboard
```

`keystore.b64` 等价于明文密钥，用完请删除，不要提交入库。校验编码无误：

```bash
base64 -d keystore.b64 | cmp - bindings/android/app/homework-release.jks && echo OK
```

**3. 添加到 GitHub**

仓库 → Settings → Secrets and variables → Actions → New repository secret，逐条添加（Name 严格一致，Value 粘贴时不要带引号、空格或换行）：

| Secret | Value |
| --- | --- |
| `HOMEWORK_KEYSTORE_B64` | 上一步生成的单行 base64 文本 |
| `HOMEWORK_STORE_PASSWORD` | store 密码；若沿用默认 `homework2026` 可省略 |
| `HOMEWORK_KEY_PASSWORD` | key 密码；若沿用默认 `homework2026` 可省略 |

Secret 保存后无法查看，只能删除重建；修改密码后记得同步更新 CI Secret 与本地环境变量。

**4. 验证是否生效**

手动运行工作流选 `nightly`，Android job 日志应出现 `使用 Secret 中的正式签名密钥`。下载 APK 核对签名指纹：

```bash
"$ANDROID_HOME/build-tools/34.0.0/apksigner" verify --print-certs -v artifacts/android/*.apk
"$JAVA_HOME/bin/keytool" -list -v -keystore bindings/android/app/homework-release.jks -alias homework
```

两处的 SHA-256 指纹应一致。未配置 Secret 时 CI 用临时密钥完成 release 编译验证，**临时签名的 APK 只能用于验证，不能用于正式发版**。

## 已知约束

- 安装包内部版本仍是 `0.1.0`（`tauri.conf.json` / `Cargo.toml`）；Release tag 才是通道版本。若需同步内部版本号，改配置后重新打 tag 即可。
- Windows MSI 依赖 WiX Toolset v3（Tauri CLI 通常会自行下载）；若 MSI 步骤报找不到 `candle.exe` / `light.exe`，在 runner 上预装 WiX v3，或把 matrix 的 `bundles` 暂改为只用 `nsis`。
- `crates/homework-storage-sqlite` 与 `bindings/android-uniffi` 被排除在根 workspace 之外，验证需单独进目录执行。
- `bindings/harmony-napi` 需要 OHOS NDK 与网络拉 `napi-ohos`，当前不在 CI 范围。

## P1 跨产品事件入口

`POST /api/integration/events`（需 Admin 角色）接收网关投递的契约 `EventEnvelope` + `gradeDetail`，当前支持 `grade.published`：
- 按 `event_id` 在 `processed_events` 表幂等认领，重复投递返回 `{"status":"duplicate"}` 且不重复计分/触发预警；
- 首次投递复用 `process_event` 写入成绩档案并运行预警引擎；处理失败释放认领，允许重放；
- 事件正文只带引用，分数由网关按 `record_id` 从 admin 同步，不写回 outbox。

## P2 主链第一段：examgen → homework（题库进作业）

不搞双轨大迁移、不做运行时远程调用：`POST /api/itembank/import-by-ref`（Teacher / HeadTeacher / Admin）接收 `{ paperId, commit, sid, capability }`，凭 examgen 签发的 `sharing` 能力卡券调 `GET /api/papers/by-ref`，把指定 commit 版本的题目内容落到 homework 本地 `item` 表。

- `item` 表新增 `examgen_item_id` / `examgen_commit` 引用字段（唯一索引按二者联合，存量库幂等补列）；同一引用重复导入不新增行、不覆盖本地 `use_count` / `p_value` / 错题统计。
- homework 自有 `QType` 保留：examgen 的 `itemType` 仅映射到本地题型，不统一题型枚举。
- 配置 `EXAMGEN_BASE_URL`（未设置返回 503）与 `HUB_ITEMBANK_DB_PATH`（默认 `itembank.sqlite3`）。导入完成后作业/组卷全部读本地库，离线可用。

## P3 作业 → 阅卷 → 质量分闭环（homework 段）

- `POST /api/exchange/packages`（Teacher/HeadTeacher/Admin）：从本地题库 `item` 表按 `itemIds` 取题（透传 P2 `examgen_item_id` 引用），按 `classId` 或入参名册组装契约 `HomeworkPackage`（含名册，替代人工 xlsx 导名册）。
- 收包与阅卷由 quickmark `POST /api/exchange/packages` 完成；回传结果 `ExchangeResultPackage` 投递到 `POST /api/exchange/results`（按 `package_id` 幂等认领后复用 `process_event` 写入学生成绩与预警，重传返回 `duplicate`）。
- 质量分回流：quickmark finalize 写 `grade.updated`（`record_id = package_id`）到本地 outbox，由 gateway relay 把逐题统计投递 examgen `POST /api/item-stats/ingest`。
- 桌面端「产品互联」页（仅 C/S 模式）：P2 按引用导入 examgen 题目、`GET /api/itembank/items` 选题、P3 交换包出包/直接投递 quickmark/回传结果导入；同时补 `GET /api/itembank/items` 只读选题接口。
