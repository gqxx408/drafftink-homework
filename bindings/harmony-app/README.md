# 作业统计 · 鸿蒙端（ArkTS / ArkUI）

按 `android-homework-ui/android-homework-ui.design` 的 5 页设计稿实现。
技术栈：ArkTS + ArkUI 声明式（`@Component` / `@State` / `@Prop`），**零三方依赖**（图表是纯布局画的，离线可构建）。

---

## 一、页面与设计稿映射

| 页面 | ArkTS 文件 | 原型 | 信息层级（自上而下） |
|---|---|---|---|
| 首页概览 | `pages/Dashboard.ets` | `dashboard.html` | 班级身份 → 今日作业 → 订正追踪 → 本周提交率 → 订正概览 → 需要关注 |
| 作业列表 | `pages/AssignmentList.ets` | `assignment-list.html` | 三率汇总 → 筛选页签 → 作业卡 |
| 作业详情 | `pages/AssignmentDetail.ets` | `assignment-detail.html` | 标题 → 提交/订正率 → 页签 → 学生明细 |
| 学生详情 | `pages/StudentDetail.ets` | `student-detail.html` | 身份+预警 → 三项统计 → 订正追踪 → 作业时间轴 |
| 预警中心 | `pages/Alerts.ets` | `alerts.html` | 类别汇总 → 严重度汇总 → 筛选页签 → 预警卡 |

## 二、设计令牌

`common/Theme.ets` 是**唯一**色值/间距来源，逐字对齐原型 `colors_and_type.css`：

- 骨架：`#14161a` 底 / `#1c1f26` 卡 / `#2c3140` 描边 / `#e6e8ee` 主文 / `#9aa3b2` 次文 / `#4c8dff` 主色
- 预警语义色：`#ff5c5c` 紧急 / `#ffd166` 预警 / `#b8a13c` 关注 / `#8ce99a` 已掌握 —— **仅表达严重度，不做装饰**
- 提交状态 / 订正状态 / 错因各有独立色表
- 间距阶梯 4/8/12/16/20/24/32，圆角 4/8/12/14/9999，字号 11–36 共 11 级

> 改观感只改 `Theme.ets`；页面与组件里不允许出现裸色值或魔法数字间距。

## 三、目录

```
entry/src/main/ets/
├── common/
│   ├── Theme.ets      # 设计令牌 + 语义色映射函数
│   ├── Models.ets     # 数据模型 + 空对象工厂（ArkTS 禁 {} as X）
│   ├── Repo.ets       # 数据层接口 HwRepo + Mock 实现 + 筛选/汇总工具
│   ├── FfiRepo.ets    # 真数据源：字段搬运 + 两处推导
│   ├── Session.ets    # 当前 classId（首启建班后由 driver 决定，不能硬编码）
│   ├── Bootstrap.ets  # 首启：建班 + 导学生的 ArkTS 入口
│   ├── Nav.ets        # Navigation 导航：路由名 + 参数安全取值 + push/pop
│   └── MockData.ets   # 原型数据（降级路径用）
├── components/
│   ├── Chrome.ets     # TopBar / BottomNav（Tab 由父页面 @State 驱动，不自己跳路由）
│   ├── Stats.ets      # SectionHeader / StatCard / SummaryCard / Accent
│   ├── Charts.ets     # BarChart / CorrectionBars / Dot
│   ├── Chips.ets      # Tag / StatusBadge / SeverityBadge / ProgressRow / FilterTab
│   ├── Cards.ets      # StudentCard / AlertCard / AssignmentCard
│   └── Rows.ets       # StudentRow / TimelineItem
└── pages/
    ├── Index.ets      # 唯一 @Entry：Navigation 容器 + 首启分流 + Tab 切换
    ├── Dashboard.ets / AssignmentList.ets / Alerts.ets / Setup.ets   # Tab 内容（非 @Entry）
    └── AssignmentDetail.ets / StudentDetail.ets                     # navDestination 详情页
```

## 四、数据源：已接真实 FFI（含首启灌数据）

页面只依赖 `Repo.ets` 的 `HwRepo` 接口。`EntryAbility.onWindowStageCreate()` 里
**先** `bootstrapCore()` 建 Core + `setRepo(new FfiRepo(core))`，**再** `loadContent('pages/Index')`
——顺序不能反，否则首帧会闪一下 Mock 数据。

### 导航：Navigation / NavPathStack（不是 @ohos.router）

`@ohos.router` 的 `pushUrl` / `replaceUrl` / `getParams` / `back` 在 API 12 已弃用，
ArkTS 会刷 10 条 WARN 且**无法逐行抑制**，所以迁到了 `Navigation`：

```
Index (@Entry，唯一)                          ← main_pages.json 里只登记它
  @Provide('pathStack') pathStack
  └─ Navigation(pathStack)
       ├─ 当前 Tab 内容：Setup / Dashboard / AssignmentList / Alerts
       └─ .navDestination(PageMap)            ← 详情页按名入栈
            ├─ AssignmentDetail（NavDestination + onReady 取 assignmentId）
            └─ StudentDetail（NavDestination + onReady 取 studentId）
```

| 场景 | 写法 |
|---|---|
| 推详情页 | `pathStack.pushPathByName('StudentDetail', null)`（`Nav.ets` 的 `pushStudentDetail` 包了一层）|
| 返回 | `pathStack.pop()`（`popPage`）|
| 切 Tab | 父页面 `Index` 的 `@State tab`，`BottomNav` 只回调不跳路由 |
| 取入参 | `Nav.ets` 的 `takeAssignmentId(fb)` / `takeStudentId(fb)`，在详情页 `aboutToAppear()` 里取 |

⚠️ **四个 ArkTS 坑**（都实测踩过）：

1. **`NavPathStack` / `NavDestination` 不需要 import**——它们是 ArkTS 内置全局类型/组件
   （官方样例都直接 `new NavPathStack()`）。从 `@kit.ArkUI` import 会报
   `has no exported member 'NavPathStack'`。
2. **入参不走 `NavDestination.onReady(ctx)`**：`ctx.pathInfo.param` 的类型是 `Object`，
   ArkTS 的 `arkts-no-any-unknown` 连「赋值给局部变量」都不允许（错误码 10605008）。
3. **`pushPathByName` 的 `param` 传 `null`，不传对象字面量**：param 类型是 `Object`，
   ArkTS 禁无类型对象字面量（`arkts-no-untyped-obj-literals`）。
   而且 param 在页面栈里会走**序列化**（class 实例的方法会丢），官方建议
   「只传 ID、目标页自己查」。⚠️ 别传 `undefined`，要「无参」就传 `null`。
4. 因此入参统一走 `Nav.ets` 的模块级持有者：push 时先存，页面在 `aboutToAppear()` 里
   `takeXxxId()` **取走即清空**。NavDestination 页每次入栈都是新实例，
   aboutToAppear 必然触发，不会漏；取走即清空也避免陈旧值被二次读到。

```
HomeworkCore (Rust 判定层, libhomework_harmony_napi.so)
      ↓  FfiRepo.ets  —— 只做字段搬运，不自己算统计/预警
   HwRepo 接口
      ↓  页面只依赖这一层
   6 个页面
```

`MockRepo` 保留为**降级路径**：Core 初始化失败时（`bootstrapCore` 的 catch）保留它
让 UI 仍可渲染，同时 `console.error` 留痕（真机应改 hilog）。

### 首启流程：没有数据时先建班

新设备上 `hw.db` 是空的，5 个页面只会显示 0。所以加了 `pages/Setup.ets`：

```
EntryAbility.onWindowStageCreate
   ├─ core.hasAnyClass() == true  → loadContent('pages/Dashboard')，Session.setClassId(1)
   └─ false（空库）               → loadContent('pages/Setup')
                                          ├─ createClass(name)      → 拿回 class_id
                                          ├─ importStudents(id, 名单) → 拿回条数
                                          └─ router.replaceUrl('pages/Dashboard')
```

Setup 页是个表单：班级名称 + 多行名单（`学号 姓名`，支持空格/逗号分隔，`#` 行忽略），
边打边显示「已识别 N 人」。

**为什么 classId 不能硬编码**：页面原来写死 `repo().getXxx(1)`，那在首启后是错的——
新班 id 由 driver 自增决定（空库下是 1，但库里有数据时就未必）。现在统一走
`Session.classId()`，建班成功后由 `Bootstrap.createClass()` 写进去。

### FFI 接口清单

| 用途 | FFI 方法 | Rust 实现 |
|---|---|---|
| 首页概览 | `getClassOverview(classId)` | `SnapshotRepository::class_overview` |
| 作业列表 | `getAssignments(classId, after, limit)` | `assignment_page` |
| 作业详情 | `getAssignmentSubmissions(classId, assignmentId)` | `assignment_submissions` |
| 学生详情 | `getStudentHistory(classId, studentId)` | `student_history` |
| 预警中心 | `getAlerts(classId, after, limit)` | `query_warning_page` |
| 首启·建班 | `addClassSync(name): number` | `add_class` |
| 首启·导学生 | `importStudentsSync(classId, students): number` | `import_students` |
| 首启·探测 | `hasAnyClass(): boolean` | 探 `class(1..=8)` |

⚠️ **`addClassSync` / `importStudentsSync` 不走 `submitCommand` 的 job 队列**：
job 队列只回 `JobId`，而首启**必须**拿到新建班的 `class_id` 才能继续。
首启是单次无并发操作，不需要取消/进度；driver 内部仍有 `Mutex` 串行化。

⚠️ **`teacher_id` 不是参数**：提示词 §6「teacher_id 绝不来自前端」。
班级归属由 driver 决定——单机单老师，取 `users` 表第一个账号，没有则建一个本地默认老师
（`add_class` 里有这段逻辑，并有单测 `add_class_on_empty_db_creates_default_teacher` 守着）。
| 作业详情 | `getAssignmentSubmissions(classId, assignmentId)` | `assignment_submissions` |
| 学生详情 | `getStudentHistory(classId, studentId)` | `student_history` |
| 预警中心 | `getAlerts(classId, after, limit)` | `query_warning_page` |

⚠️ **「今天」由 Rust 的 `Clock` 按业务时区算**（默认 UTC+8），ArkTS 不传设备日期——
否则同一份数据在不同时区设备上会算出不同的今日概览。

### 🟡 三项是推导的，不是新口径

`FfiRepo` 里有三处从已有数据推导（已在代码注释标明）：

| 数据 | 推导来源 |
|---|---|
| 本周提交率 | `getAssignments` 的 `(date, submittedCount, totalStudents)` |
| 订正概览四段 | `getAssignments` 的 `correction*` 计数累加 |
| 预警 `category` 标签 | `reason` 文案关键词推断 |

**TODO（要根治）**：`AlertDto` 应加独立 `category` 字段（与 domain 的预警原因枚举同源），
加上之后 `FfiRepo.categoryOf()` 的关键词推断即可删除。
另两项若要权威口径，应由 Rust 侧加「按天聚合」接口，而不是继续在前端累加。

### 关于「同步 FFI 卡主线程」——已实测，不需要 taskpool

所有 FFI 方法都是同步阻塞的，目前直接在主线程调用。曾担心导入几百人会 ANR，
于是加了量级单测实测：

| 操作 | 实测耗时 | ANR 阈值 | 结论 |
|---|---|---|---|
| 导入 300 名学生 | **7.76 ms** | ~5000 ms | 余量 640×，**不需要 taskpool** |

`import_students_hundreds_scale` 单测守着这个上界：超过 500ms 就红，
真到了那一天再上 taskpool。

**为什么 taskpool 这条路本来也走不通**：HarmonyOS 的 `@Concurrent` 函数跑在
**独立的 ArkVM 实例**里，模块级变量不共享；而 `HomeworkCore` 是 NAPI 对象，
也没法作为参数传进并发函数。要绕开就得在 worker 里把 Core 重建一遍（重复开库），
得不偿失。同步调用 + 实测余量充足，是这里更合适的选择。

## 五、构建

```bash
# 1) 先出 .so 与类型声明（文件名由 crate 名决定：libhomework_harmony_napi.so）
cd bindings/harmony-napi
cargo build --target aarch64-unknown-linux-ohos --release

# 2) 把 .so 放进约定目录（hvigor 会自动打包，**不需要**任何配置）
cp target/aarch64-unknown-linux-ohos/release/libhomework_harmony_napi.so \
   ../harmony-app/entry/libs/arm64-v8a/

# 3) 类型声明放进 ArkTS 的依赖包
cp index.d.ts \
   ../harmony-app/entry/src/main/cpp/types/libhomework_harmony_napi/

# 4) DevEco Studio 打开 bindings/harmony-app，Sync Now，然后 Run
```

### ⚠️ 预编译 .so 不要配 `externalNativeOptions`

`entry/build-profile.json5` 里**没有** `externalNativeOptions`——这是故意的。

`externalNativeOptions.path` 的语义是「**CMake 工程目录**」，hvigor 会据此跑
`BuildNativeWithCmake` 并期望那里有 `CMakeLists.txt`。我们的 `.so` 是**预编译产物**，
配了它会报：

```
Failed :entry:default@BuildNativeWithCmake...
Error cmake script name arm64-v8a, should be CMakeLists.txt
```

预编译 `.so` 只要放在 `entry/libs/<abi>/` 就会被自动打进 HAP，零配置。

### 模块名必须与 .so 文件名逐字一致

HarmonyOS 的 ArkTS 按 **`.so` 文件名**解析原生模块：

```ts
import { HomeworkCore } from 'libhomework_harmony_napi.so';
```

它由 Rust 的 crate 名 `homework-harmony-napi` 决定，**改不了**——想改名就得改 crate 名。

两条链路因此都对上了这个名字：

| 用途 | 位置 |
|---|---|
| 编译期类型 | `entry/src/main/cpp/types/libhomework_harmony_napi/`（`index.d.ts`，经 `entry/oh-package.json5` 的 `file:` 依赖引入，ohpm 会在 `oh_modules/` 建符号链接）|
| 运行期 .so | `entry/libs/arm64-v8a/libhomework_harmony_napi.so` |

### 若 Sync 报「找不到依赖 / package 不存在」

`oh_modules/` 与 `entry/oh-package-lock.json5` 是 DevEco 生成的锁文件，
改过 `cpp/types/` 下的模块名或路径后它们会变陈旧（还指向旧路径）。
删掉让 DevEco 重新解析即可：

```bash
rm -rf bindings/harmony-app/oh_modules
rm -f  bindings/harmony-app/entry/oh-package-lock.json5
```
## 六、签名（必做，否则装不到真机）

`build-profile.json5` 里 `signingConfigs` 此前是空数组 `[]`，这就是「无法出签名包」的原因。
现已补上名为 `default` 的配置，`material` 是**占位值**（DevEco 调试签名的惯例默认值）。

### 方式 A：DevEco 自动生成（推荐）

1. DevEco 登录 AppGallery Connect 账号（未登录时 `Signing Configs` 里的
   `Sign In` 按钮亮着，先登录，否则「自动生成签名」不可用）
2. **`File → Project Structure...`**（`Ctrl + Alt + Shift + S`）
   → 左侧 **`Project`** → 右侧 **`Signing Configs`**
3. 勾选 **`Automatically generate signature`**
   （API 12 工程只需这一个；文档里的 `Support HarmonyOS` 只对 API 8/9 老工程）
4. 点 **确定**

> ⚠️ **不是** `File → Settings`——那是 IDE 全局设置，签名是「按项目」配的，不在那里。
>
> ⚠️ 官方要求**本地系统时间与北京时间（UTC+8）一致**，否则签名失败。
>
> ⚠️ **不要手改 `build-profile.json5` 里的密码**去猜真实值——自动生成会覆盖它，
> 手填错了反而让 IDE 认为已配好、跳过生成。

完成后 DevEco 会自动生成 `.p12` / `.csr` / `.cer` / `.p7b` 四个文件，
**并把真实值写回 `build-profile.json5` 的 `signingConfigs`**（我放的占位 material 被覆盖）。

### 方式 B：手动用已有的 .p12

若你已有调试/发布证书，把三个文件放到工程根目录
（`bindings/harmony-app/` 下，与 `build-profile.json5` 同级）：

```
bindings/harmony-app/
├── homework.p12          # 密钥库（storeFile）
├── homeworkDebug.p7b     # Profile（profile）
└── homework.cer          # 证书（certpath）
```

再把真实的 `storePassword` / `keyAlias` / `keyPassword` 填进
`build-profile.json5` 的 `app.signingConfigs[0].material`。

### ⚠️ 签名材料是敏感物

`.gitignore` 已排除 `*.p12` / `*.p7b` / `*.cer` / `*.keystore`——
它们含私钥与密码，**一旦提交即视为泄露**，需要吊销重签。
`entry/libs/`（.so 构建产物）与 `.hvigor/`、`oh_modules/` 也已排除。
