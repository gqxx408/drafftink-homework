// Android 应用模块的构建配置。
//
// 关键点（提示词 §8 的构建验收）：
// - `abiFilters` 只留 `arm64-v8a`（主推 ABI）+ `x86_64`（模拟器）。
//   不加armeabi-v7a：提示词 §2 说「主推 arm64-v8a」，多一个 ABI 就多一份
//   体积和一份ABI 校验负担。
// - `jniLibs.srcDirs` 指向 `bindings/android-uniffi/gen/android/jniLibs`，
//   那里的 .so 由 `scripts/build-android.sh` 从 cargo 产物拷来。
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.drafftink.homework"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.drafftink.homework"
        // minSdk 24（Android 7.0）。⚠️ 不要盲目提到 28：
        // .so 里有个 `getrandom` 弱链接符号，API 24 的 Bionic 不提供它——
        // 但它是 **WEAK**（弱链接），加载时置 NULL 而非报错，
        // Rust std 会自动回退到 /dev/urandom（Android 一直有）。
        // 所以功能完全正常，只有随机数来源不同。
        //
        // 提minSdk 会砍掉一批旧机型，而换来的只是「少一条 warning」——
        // `scripts/verify-android-abi.sh` 已经把弱符号单独归类为不致命。
        // 将来若要提，**先**跑那个脚本确认没有 GLOBAL 未解析符号。
        minSdk = 24
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            // 只保留主推 ABI + 模拟器。提示词 §8 要求实测 APK 体积增量，
            // 多一个 ABI 体积就多一份，说不清是哪个改动带来的。
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    // cargo 产物落地目录（见 scripts/build-android.sh）
    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("../../../bindings/android-uniffi/gen/android/jniLibs")
            // 生成的 Kotlin 绑定（uniffi 产物，不进版本库）
            kotlin.srcDirs("../../../bindings/android-uniffi/gen/android/uniffi")
        }
    }

    // ── 签名 ──
    //
    // ⚠️ **签名密钥一旦定下就不能换**：换了就得先卸载旧包才能装新包
    // （Android 靠签名判定「同一个 App」）。所以下面这些值要当作长期契约。
    //
    // 密钥库文件（`homework-release.jks`）与密码**都不进版本库**：
    // - 文件加进 .gitignore；
    // - 密码优先读环境变量（CI 用），本地无环境变量时回落到默认值。
    //
    // 换机器/换人时：先按同样的 alias + 密码重建 jks，
    // 或者把原 jks 与密码交接过去——两者必须同时一致。
    signingConfigs {
        create("release") {
            storeFile = file("homework-release.jks")
            storePassword = System.getenv("HOMEWORK_STORE_PASSWORD") ?: "homework2026"
            keyAlias = "homework"
            keyPassword = System.getenv("HOMEWORK_KEY_PASSWORD") ?: "homework2026"

            // 签名方案：显式声明，不靠 AGP 默认（默认只给 v2）。
            //
            // ⚠️ **v1 在 minSdk>=24 时不会被生成**，即使`enableV1Signing = true`。
            // 这是 AGP 的正确行为，不是配置失败：v1 (JAR signing) 只对
            // Android 6(API 23) 及以下有意义，而 minSdk=24 意味着没有目标设备
            // 需要它。实测`apksigner verify -v` 报
            //   v1: false  v2: true  v3: true
            // 且 APK 内的 META-INF/ 只有依赖的多许可证文件（AL2.0 / LGPL2.1），
            // 没有 .RSA/.SF/.MF ——那正是「无v1 签名」的表现。
            //
            // 万一将来把 minSdk 降到 23 以下，这里的 v1 会自动生效，无需改动。
            enableV1Signing = true   // 对 minSdk>=24 无效果，保留以备降级
            enableV2Signing = true   // Android 7+ 用，**必须有**
            enableV3Signing = true   // 支持密钥轮换，Play 上架要求
        }
    }

    buildTypes {
        release {
            // 用了 R8 就必须签名，否则产物是 *-unsigned.apk，装不上。
            signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
        debug {
            // debug 不 strip：崩溃栈里要能看到 Rust 符号
            isJniDebuggable = false
        }
    }

    // Rust 侧 release 开 LTO + strip：提示词 §8 要求。
    // ⚠️ 这两个开关**只在 cargo 命令里**生效（build-android.sh 传 profile），
    // Gradle 这里设了也没用——Rust 不走 Gradle。
    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }

    // ⚠️ 加 Compose 必须开这个：不写 AGP 不会处理 `@Composable` / `setContent`，
    // 编译会报「Unresolved reference: setContent / Composable」。
    buildFeatures {
        compose = true
    }

    // ⚠️ Kotlin 1.9.22 必须手写 Compose 编译器扩展版本（官方兼容性表：1.9.22 ↔ 1.5.10）。
    // `kotlinCompilerExtensionVersion` 是 1.9.x 的标配；2.0+ 才改用
    // `org.jetbrains.kotlin.plugin.compose` 插件自动对齐（那个插件 1.9.22 没发）。
    composeOptions {
        kotlinCompilerExtensionVersion = "1.5.10"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
}

// ── JVM 单测的 native 库路径 ────────────────────────────────────────
//
// uniffi 生成的 Kotlin 绑定用 **JNA** 加载 `.dll`，而 JNA 先查
// `jna.library.path`、再回落 `java.library.path`——两个都设最稳
// （只设 `java.library.path` 在 JNA 5.x 上实测仍会走 `jna.library.path`
// 且为空时报错，取决于加载时机）。
//
// ⚠️ **不配好这条，16 条用例会全部「跳过」且构建成功**——
// 那等于一条都没测（2026-10-05 真踩到：`.dll` 其实就躺在
// `bindings/android-uniffi/target/debug/` 里，只是没进搜索路径）。
//
// 下一行 `hw.requireNative=true` 是把「环境没备好」升级成「失败」的开关
// （见 `CoreFactory.shouldSkip()`）：native 库缺失时测试**报错**而不是跳过。
// 本仓是本地/离线开发，缺 `.dll` 是常态，所以留了 `-Dhw.requireNative=false`
// 给没编 native 库的人临时关掉，但**默认必须是 true**——
// 静默跳过会伪装成全绿，比红测危险得多。
val uniffiNativeDir = file("../../android-uniffi/target/debug")

tasks.withType<Test> {
    systemProperty("java.library.path", uniffiNativeDir.absolutePath)
    systemProperty("jna.library.path", uniffiNativeDir.absolutePath)
    // 可被命令行覆盖：`./gradlew --offline :app:testDebugUnitTest -Dhw.requireNative=false`
    systemProperty("hw.requireNative", providers.gradleProperty("hw.requireNative").orElse("true").get())
}

dependencies {
    implementation("androidx.core:core-ktx:1.12.0")
    implementation("androidx.appcompat:appcompat:1.6.1")
    implementation("com.google.android.material:material:1.11.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.7.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.7.3")

    // JNA: REQUIRED by the uniffi-generated Kotlin bindings.
    // They import com.sun.jna.{Library,Native,Pointer,Structure,Callback,IntegerType}
    // and com.sun.jna.ptr.* -- nothing else in the generated code comes
    // from a third party. Without this the Kotlin compile fails with a wall
    // of "Unresolved reference: sun" / "Unresolved reference: Structure".
    //
    // uniffi 0.32 does not pin a JNA version; it only relies on the stable
    // Structure/Callback API. 5.19.1 is the current release (checked 2026-10-05).
    //
    // ⚠️ **必须用 AAR，不能用默认的 jar**（2026-10-05 真机踩到）。
    // JNA 自己要dlopen 一个 native 库 `libjnidispatch.so` 才能把 Java 方法
    // 绑到 native 函数指针上。普通 jar 是纯 Java，**不含任何 .so**，
    // 于是运行期报：
    //     Native library (com/sun/jna/android-aarch64/libjnidispatch.so)
    //     not found in resource path
    //
    // AAR 里才有全部 ABI（实测 `unzip -l jna-5.19.1.aar`）：
    //     jni/arm64-v8a/libjnidispatch.so
    //     jni/armeabi-v7a/libjnidispatch.so
    //     jni/x86_64/libjnidispatch.so
    //     jni/x86/libjnidispatch.so
    //     jni/mips/mips64/（已废弃但仍在包里）
    //
    // 写法：`@aar` 后缀让 Gradle 取 .aar 而非 .jar（Maven 上二者同坐标并存）。
    // 不存在 `android-aarch64` 之类的 classifier —— 那是猜的，HTTP 404。
    implementation("net.java.dev.jna:jna:5.19.1@aar")

    // ── Jetpack Compose（Kotlin 1.9.22 → Compose Compiler 1.5.x → BOM 2024.02.00）──
    //
    // ⚠️ **本机 Gradle 缓存里 Compose 一条都没有**（2026-10-05 实测），
    // 所以下面这些依赖必须**联网**先 `./gradlew :app:dependencies` 拉下来才能编；
    // `--offline` 会直接解析失败。版本对齐（官方 Compose↔Kotlin 兼容性表）：
    //   Kotlin 1.9.22 ↔ Compose Compiler 1.5.10
    //   BOM 2024.02.00 = Compose 运行时 1.6.0（需编译器 1.5.10）
    // 上面 `composeOptions.kotlinCompilerExtensionVersion = "1.5.10"` 已锁编译器。
    // 若编译报 "Compose Compiler requires Kotlin version y"，把 BOM 换成相邻的
    // 2024.02.0x（或把 Kotlin 插件统一升到 2.0+ 并改用 compose 插件）即可。
    implementation(platform("androidx.compose:compose-bom:2024.02.00"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.activity:activity-compose:1.8.2") // ComponentActivity + setContent
    debugImplementation("androidx.compose.ui:ui-tooling")

    // ── lifecycle viewModel-ktx（用户要的 viewModelScope）──
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.7.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.7.0") // Compose 里用 viewModel()

    // ⚠️ JVM 单测**必须**再来一份普通 jar（2026-10-05 实测踩到）。
    //
    // 上面那份 `@aar` 里只有各 ABI 的 **.so**，而 Windows 上 JNA 要的是
    // `win32-x86-64/jnidispatch.dll` —— 那只在**普通 jar** 里。
    // 只留 AAR 时，JVM 单测一进 `Native.register` 就报：
    //     Native library (com/sun/jna/win32-x86-64/jnidispatch.dll)
    //     not found in resource path
    // 于是 14 条用例全被「跳过」，构建还是绿的 —— 一条都没测。
    //
    // 两份同时在 classpath 上没问题：类本身完全一样，
    // 只是各自带自己平台要的 native 库（真机拿 .so，Windows 拿 .dll）。
    testImplementation("net.java.dev.jna:jna:5.19.1")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.7.3")

    // 仅供 JVM 单测：往 hw.db 里插班级/学生行，好让三条写命令有真实数据可写。
    //
    // ⚠️ **只能出现在 testImplementation**：`org.xerial:sqlite-jdbc` 自带
    // 一个 native 库（有 win/linux/macos 多份），打进 APK 等于白白增大体积，
    // 而且 Android 上根本不用它（Rust 侧是 rusqlite bundled）。
    // 类型 `testImplementation` 而非 `implementation` 就天然保证这一点。
    testImplementation("org.xerial:sqlite-jdbc:3.45.3.0")
}
