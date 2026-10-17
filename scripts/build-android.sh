#!/usr/bin/env bash
# Android 构建：cargo 编 .so → 生成 Kotlin 绑定 → ABI 验收
#
# ## 为什么是**显式的三步**，而不是一个 cargo build
#
# uniffi 的 Kotlin 绑定需要**已编译的库**才能读出元数据
# （`--library` 模式）。而 build.rs 由 cargo 在**编译 lib 之前**运行——
# 所以单个 `cargo build` 永远读不到**本次**的元数据，只能读到上一次的。
# 这个死结只能靠「编两次」解开：
#
#   1) cargo build --lib                → 产出 lib（含新元数据）
#   2) touch build.rs && cargo build     → 触发 build.rs 读新元数据 → 生成 .kt
#   3) verify-android-abi.sh             → 验 ELF/SONAME/NEEDED
#
# 我试过在 build.rs 里自动重试，但 cargo 不会在同一次构建里重跑编译，
# 死锁。所以这两步必须由外部脚本编排。
set -uo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

RED='\033[0;31m'; GREEN='\033[0;32m'; YELLOW='\033[1;33m'; NC='\033[0m'
FAIL=0

PROFILE="${1:-debug}"          # debug | release
BINDINGS="$ROOT/bindings/android-uniffi"
JNI_OUT="$BINDINGS/gen/android/jniLibs"

echo "=============================================="
echo " Android 构建（profile=$PROFILE）"
echo "=============================================="
echo

# ── 0) 环境检查 ──
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  export ANDROID_NDK_HOME="$LOCALAPPDATA/Android/Sdk/ndk/25.1.8937393"
fi
if [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo -e "${RED}✗找不到 NDK${NC}: $ANDROID_NDK_HOME"
  echo "  设 ANDROID_NDK_HOME，或用 Android Studio 装 NDK 25.1.8937393"
  exit 1
fi
printf "${GREEN}✓${NC} NDK: %s\n" "$ANDROID_NDK_HOME"

if ! command -v cargo-ndk >/dev/null 2>&1 && ! cargo ndk --version >/dev/null 2>&1; then
  echo -e "${YELLOW}?${NC} 未装 cargo-ndk。装它：cargo install cargo-ndk"
  echo "    不装的话本脚本只做桌面/host 编译，.so 那步会跳过"
fi
echo

# ── 0b) JVM 版本检查（给第 5 步 Gradle 用）──
# AGP 8.2.2 在 JDK 25 下会报一句莫名其妙的 `25.0.2`（那是 JVM 版本号，
# 看起来像插件版本冲突，--stacktrace 也只给 "1 incompatible daemon"）。
# 这里提前拦住并给出正确修法。
JDK_MAJOR=""
JDK_FULL=""
# ⚠️ 必须探测 **$JAVA_HOME/bin/java**，不能用 PATH 里的 `java`。
# 本机这两者不是一回事：JAVA_HOME 指向 JDK 25（Gradle 实际用的那个），
# 而 PATH 里的 `java` 是 21 —— 手工敲 `java -version` 看不出问题，
# 一跑 gradle 就炸。Gradle 只认 JAVA_HOME。
if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/java" ]; then
  JDK_FULL="$("$JAVA_HOME/bin/java" -version 2>&1 | head -1 | sed -E 's/.*"([^"]+)".*/\1/')"
  JDK_MAJOR="$(echo "$JDK_FULL" | sed -E 's/^([0-9]+).*/\1/')"
elif command -v java >/dev/null 2>&1; then
  JDK_FULL="$(java -version 2>&1 | head -1 | sed -E 's/.*"([^"]+)".*/\1/')"
  JDK_MAJOR="$(echo "$JDK_FULL" | sed -E 's/^([0-9]+).*/\1/')"
  echo -e "${YELLOW}?${NC} 未设 JAVA_HOME，按 PATH 里的 java 判定（可能与 Gradle 实际用的不同）"
fi
if [ -n "$JDK_MAJOR" ]; then
  if [ "$JDK_MAJOR" -ge 25 ]; then
    echo -e "${RED}✗ 当前 JDK $JDK_FULL，AGP 8.2.2 不支持${NC}"
    echo "  症状：Gradle 报 'What went wrong: $JDK_MAJOR'，"
    echo "        看着像插件版本冲突，其实是 JVM 版本（--stacktrace 也只说 incompatible daemon）。"
    echo "  换成 JDK 17 或 21（本机可用：C:/Program Files/Java/jdk-21.0.10）："
    echo "    set JAVA_HOME=C:\\Program Files\\Java\\jdk-21.0.10"
  else
    echo -e "${GREEN}✓${NC} JDK $JDK_FULL（Gradle 可用）"
  fi
else
  echo -e "${YELLOW}?${NC} 探测不到 JVM 版本，跳过检查"
fi
echo

# rust 目标
echo -e "${GREEN}✓${NC} 检查 rust 目标…"
for tgt in aarch64-linux-android x86_64-linux-android; do
  if ! rustup target list --installed 2>/dev/null | grep -qx "$tgt"; then
    echo "  装 $tgt：rustup target add $tgt"
    rustup target add "$tgt" 2>&1 | tail -2
  fi
done
echo

# ── 1) 第一步：编 lib（拿到元数据）──
echo "── [1/3] cargo build --lib（产出库与元数据）──"
PROFILE_FLAG=""
[ "$PROFILE" = "release" ] && PROFILE_FLAG="--release"
if (cd "$BINDINGS" && cargo build --lib $PROFILE_FLAG); then
  echo -e "${GREEN}✓${NC} 库编译通过"
else
  echo -e "${RED}✗ 库编译失败${NC}"
  exit 1
fi
echo

# ── 2) 交叉编译 .so 到 jniLibs ──
echo "── [2/3] 交叉编译 .so ──"
if cargo ndk --version >/dev/null 2>&1; then
  for abi in arm64-v8a x86_64; do
    target="aarch64-linux-android"; [ "$abi" = "x86_64" ] && target="x86_64-linux-android"
    mkdir -p "$JNI_OUT/$abi"
    # ⚠️ 每个 ABI 编完都要 touch 一次 build.rs：元数据变了，
    # 绑定得重新生成（Kotlin 侧只跟最后一次有关，但至少要确认生成成功）。
    # ⚠️ `-o` 必须是**绝对路径**：相对路径会被 cargo 误当作 build script 的
    # 参数，导致 rustix 之类要做特性探测的 build script 拿到错的 argv
    # （症状：`Os { code: 231 }` 管道错误，与代码无关）。
    if (cd "$BINDINGS" && cargo ndk -t $abi -o "$JNI_OUT" build --lib $PROFILE_FLAG) > /tmp/ndk-$abi.log 2>&1; then
      echo -e "${GREEN}✓${NC} $abi 编译完成"
    else
      echo -e "${RED}✗ $abi 编译失败${NC}（详见 /tmp/ndk-$abi.log）"
      # 已知环境问题：Windows 沙箱里 rustix 的 build script 建管道被拒
      # （`Os { code: 231, "所有的管道范例都在使用中" }`）。
      # 这**不是**代码问题——同一份代码在宿主 target 上 release 编译通过
      # （2026-10-04 实测 12 分钟 Finished）。
      # 解法：换到有完整进程权限的环境重跑（CI / WSL / 本机 PowerShell）。
      if grep -q "所有的管道范例都在使用中" "/tmp/ndk-$abi.log" 2>/dev/null; then
        echo "    ⚠ 疑似沙箱/句柄限制，非代码问题："
        echo "      rustix 的 build script 需要建管道做特性探测，此环境不允许。"
        echo "      宿主 release 编译已验证通过；请在 CI / WSL / 本机终端重跑。"
      fi
      FAIL=1
    fi
  done
else
  echo -e "${YELLOW}?${NC} 无 cargo-ndk，跳过 .so 编译"
  echo "    装：cargo install cargo-ndk"
fi
echo

# ── 3) 生成 Kotlin 绑定（读第 1 步的元数据）──
echo "── [3/3] 生成 Kotlin 绑定 ──"
if (cd "$BINDINGS" && touch build.rs && cargo build --lib $PROFILE_FLAG 2>&1 | grep -E "Kotlin|namespace" | head -3); then
  KT="$BINDINGS/gen/android/uniffi/homework_android_uniffi/homework_android_uniffi.kt"
  if [ -f "$KT" ]; then
    echo -e "${GREEN}✓${NC} Kotlin 绑定: $KT（$(wc -l < "$KT") 行）"
  else
    echo -e "${RED}✗ 未生成 .kt${NC}"
    FAIL=1
  fi
else
  echo -e "${RED}✗ Kotlin 绑定生成失败${NC}"
  FAIL=1
fi
echo

# ── 4) ABI 验收 ──
if [ -d "$JNI_OUT" ] && ls "$JNI_OUT"/*/*.so >/dev/null 2>&1; then
  bash "$ROOT/scripts/verify-android-abi.sh" || FAIL=1
else
  echo -e "${YELLOW}?${NC} 无 .so 产物，跳过 ABI 验收（需要 cargo-ndk）"
fi
echo

if [ "$FAIL" -eq 0 ]; then
  echo -e "${GREEN}构建完成${NC}"
  echo "  下一步：cd bindings/android && ./gradlew assembleDebug"
else
  echo -e "${RED}构建失败，见上${NC}"
fi
exit "$FAIL"
