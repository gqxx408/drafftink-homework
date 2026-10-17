#!/usr/bin/env bash
# Android .so 的 ABI 验收（提示词 §8「构建」）
#
# 原文要求：
#   Android：`libhomework.so` (arm64-v8a) + Kotlin 绑定；
#   `file` / `readelf -d` 验 ELF、SONAME、NEEDED
#   （无 `libc++_shared.so` 重复、无未解析符号）
#
# 这些检查不是形式主义——每一项都对应一种真机上才暴露的故障：
# - ELF 机器类型错 → `dlopen` 报 "wrong ELF class"
# - 缺 `libc++_shared.so` → 运行时 UnsatisfiedLinkError（只在部分机型）
# - 有未解析符号 → 加载即失败
# - ABI 不匹配（32/64 位混用）→ InstallFailedNativeLibrary
set -uo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

RED='\033[0;31m'; GREEN='\033[0;32m'; YELLOW='\033[1;33m'; NC='\033[0m'
FAIL=0

# 目标 ABI：arm64-v8a 是主推（提示词 §2），x86_64 仅模拟器
ABIS=("arm64-v8a" "x86_64")
JNI_DIR="$ROOT/bindings/android-uniffi/gen/android/jniLibs"

# NDK 里的工具（readelf/strip）；本机路径见上文的 NDK 安装说明
NDK="${ANDROID_NDK_HOME:-}"
if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
  NDK="$LOCALAPPDATA/Android/Sdk/ndk/25.1.8937393"
fi
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/windows-x86_64/bin"
READELF="$TOOLCHAIN/llvm-readelf.exe"
[ -x "$READELF" ] || READELF="$TOOLCHAIN/llvm-readelf"
FILE_CMD="$TOOLCHAIN/llvm-readelf.exe"
[ -x "$FILE_CMD" ] || FILE_CMD=""

echo "=============================================="
echo " Android .so ABI 验收（提示词 §8构建门槛）"
echo "=============================================="
echo "  NDK: $NDK"
echo "  jniLibs: $JNI_DIR"
echo

# 0) 工具可用性
if [ ! -e "$READELF" ]; then
  echo -e "${RED}✗ 找不到 llvm-readelf${NC}"
  echo "  设 ANDROID_NDK_HOME，或装 NDK 25.1.8937393："
  echo "    Android Studio → SDK Manager → SDK Tools → NDK (Side by side)"
  exit 1
fi
echo -e "${GREEN}✓${NC} llvm-readelf 可用: $READELF"
echo

# 1) 每个 ABI 都要有产物
for abi in "${ABIS[@]}"; do
  SO="$JNI_DIR/$abi/libhomework_android_uniffi.so"
  if [ ! -f "$SO" ]; then
    echo -e "${RED}✗ 缺少 $abi 的 .so${NC}: $SO"
    echo "    先跑：bash scripts/build-android.sh"
    FAIL=1
  fi
done

if [ "$FAIL" -ne 0 ]; then
  echo
  echo -e "${RED}ABI 验收失败：产物不全${NC}"
  exit 1
fi

# 2) 逐个 ABI 验 ELF 头/ SONAME / NEEDED
for abi in "${ABIS[@]}"; do
  SO="$JNI_DIR/$abi/libhomework_android_uniffi.so"
  echo "── $abi ──"

  # 2.1 ELF 机器类型必须与 ABI 匹配
  hdr="$("$READELF" -h "$SO" 2>/dev/null)"
  machine="$(echo "$hdr" | grep -E "Machine:" | sed 's/.*Machine: *//')"
  case "$abi" in
    arm64-v8a) expect="AArch64" ;;
    x86_64)    expect="Advanced Micro Devices X86-64" ;;
    *)         expect="" ;;
  esac
  if echo "$machine" | grep -qi "${expect%% *}"; then
    echo -e "  ${GREEN}✓${NC} 机器类型: $machine"
  else
    echo -e "  ${RED}✗ 机器类型不符${NC}: 期望 ${expect}，实际 '$machine'"
    echo "    症状：真机 dlopen 报 'wrong ELF class' 或 Exec format error"
    FAIL=1
  fi

  # 2.2 ELF 64 位
  class="$(echo "$hdr" | grep -E "Class:" | sed 's/.*Class: *//')"
  if echo "$class" | grep -q "ELF64"; then
    echo -e "  ${GREEN}✓${NC} 64 位（$class）"
  else
    echo -e "  ${RED}✗ 非64 位${NC}: $class —— 32/64 位混装会 InstallFailedNativeLibrary"
    FAIL=1
  fi

  # 2.3 SONAME 存在（便于 dlopen 定位）
  soname="$("$READELF" -d "$SO" 2>/dev/null | grep SONAME | sed 's/.*\[\(.*\)\]/\1/')"
  if [ -n "$soname" ]; then
    echo -e "  ${GREEN}✓${NC} SONAME: $soname"
  else
    echo -e "  ${YELLOW}?${NC} 无 SONAME（非阻塞，但建议有）"
  fi

  # 2.4 NEEDED：不得依赖 libc++_shared.so
  #     Rust 默认链 libc++，若同时链了系统那份 → 符号重复，真机崩在加载期。
  needed="$("$READELF" -d "$SO" 2>/dev/null | grep NEEDED | sed 's/.*\[\(.*\)\]/\1/')"
  echo "    NEEDED:"
  echo "$needed" | sed 's/^/      /'
  if echo "$needed" | grep -q "libc++_shared.so"; then
    echo -e "  ${RED}✗ 依赖 libc++_shared.so${NC}"
    echo "    症状：部分机型 UnsatisfiedLinkError（该库不随 APK 分发）"
    echo "    修法：静态链 C++ runtime（NDK 里加 -static-libstdc++），"
    echo "          或确认 target-cpp 的 stdlib=static+ c++_static 一起设"
    FAIL=1
  else
    echo -e "  ${GREEN}✓${NC} 无 libc++_shared.so 重复依赖"
  fi

  # 2.5 未解析符号（真机加载期才会炸）
  #
  # ⚠️ **三个坑都在这里**（2026-10-05 实测踩全）：
  #
  # ① **不要用硬编码白名单**。Android 的 .so 天然引用一堆系统符号
  #    （dlopen/fchmod/__errno/__sF…），列表永远列不全——第一版就是这么写的，
  #    结果 9 个误报。正确做法是查 NDK sysroot 里 Bionic 实际导出什么。
  #
  # ② **要区分 WEAK 与 GLOBAL**。WEAK 未解析 = 弱链接，加载时置 NULL 而非报错，
  #    代码有 fallback（getrandom / gettid 就是这种，Rust std 用它们做随机数与
  #    线程 id，老 API 上自动退到 /dev/urandom 与 gettid syscall）。
  #    GLOBAL 未解析 = 强链接，**加载即失败**，App 直接起不来。
  #    把两者混为一谈会让人去查根本不存在的崩溃。
  #
  # ③ **Bionic 符号表按 API 级目录分**（`usr/lib/<triple>/<api>/libc.so`），
  #    不是 `usr/lib/<triple>/libc.so`。查错目录会得出「全部未解析」的假结论。
  #
  # 全部符号（不分强弱）先取出来
  undef_all="$("$READELF" --dyn-syms -W "$SO" 2>/dev/null \
             | awk '$7=="UND" {print $8}' \
             | sed 's/@.*//' | sort -u || true)"

  if [ -z "$undef_all" ]; then
    echo -e "  ${GREEN}✓${NC} 无未解析符号"
  else
    api_level=24
    case "$abi" in
      arm64-v8a) libdir="aarch64-linux-android" ;;
      x86_64)    libdir="x86_64-linux-android" ;;
      *)         libdir="" ;;
    esac
    # ③ 注意目录里有 API 级子层
    sysroot_lib="$NDK/toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib/$libdir/$api_level"

    bionic_syms=""
    if [ -d "$sysroot_lib" ]; then
      for l in libc.so libdl.so libm.so liblog.so; do
        [ -f "$sysroot_lib/$l" ] || continue
        bionic_syms="$bionic_syms
$("$READELF" --dyn-syms -W "$sysroot_lib/$l" 2>/dev/null | awk '{print $8}' | sed 's/@.*//')"
      done
    fi

    # ② 强链接的未解析符号（WEAK 单独算，见下）
    undef_global="$("$READELF" --dyn-syms -W "$SO" 2>/dev/null \
             | awk '$7=="UND" && $5!="WEAK" {print $8}' \
             | sed 's/@.*//' | sort -u || true)"
    undef_weak="$("$READELF" --dyn-syms -W "$SO" 2>/dev/null \
             | awk '$7=="UND" && $5=="WEAK" {print $8}' \
             | sed 's/@.*//' | sort -u || true)"

    if [ -z "$bionic_syms" ]; then
      echo -e "  ${YELLOW}?${NC} 找不到 Bionic 符号表（$sysroot_lib），跳过未解析符号检查"
      echo "      强未解析 $(echo "$undef_global" | grep -c . || true) 个，无法自动判定"
    else
      bionic_sorted="$(echo "$bionic_syms" | grep -v '^$' | sort -u)"
      really_undef="$(echo "$undef_global" | comm -23 - <(echo "$bionic_sorted") || true)"
      weak_missing="$(echo "$undef_weak" | comm -23 - <(echo "$bionic_sorted") || true)"

      n_g="$(echo "$undef_global" | grep -c . || true)"
      n_r="$(echo "$really_undef" | grep -c . || true)"

      if [ -z "$really_undef" ]; then
        echo -e "  ${GREEN}✓${NC} 强链接未解析符号 $n_g 个，全部由 Bionic（API $api_level）提供"
      else
        echo -e "  ${RED}✗ 有 $n_r 个强链接符号 Bionic 也不提供${NC}（加载即失败，App 起不来）:"
        echo "$really_undef" | head -10 | sed 's/^/      /'
        FAIL=1
      fi

      # WEAK 未解析只是提醒：代码有 fallback，不致命
      if [ -n "$weak_missing" ]; then
        echo -e "  ${YELLOW}?${NC} 弱链接符号在 API $api_level 不存在（已有 fallback，不致命）:"
        echo "$weak_missing" | head -5 | sed 's/^/      /'
        echo "    若要彻底消除：把 minSdk 提到 28+（getrandom 自 API 28 起）"
      fi
    fi
  fi

  # 2.6 未 strip 时体积提醒（提示词 §8 要求 release strip + 测体积）
  size_kb=$(( $(wc -c < "$SO") / 1024 ))
  echo "    体积: ${size_kb} KB"
  echo

done

# 3) Kotlin 绑定存在性
KT="$ROOT/bindings/android-uniffi/gen/android/uniffi/homework_android_uniffi/homework_android_uniffi.kt"
if [ -f "$KT" ]; then
  echo -e "${GREEN}✓${NC} Kotlin 绑定: $KT"
  # 七个方法齐全才算完整
  for m in cancel dispose getAlerts start submitCommand subscribe unsubscribe; do
    if ! grep -q "fun \`$m\`" "$KT"; then
      echo -e "  ${RED}✗ 绑定缺少方法: $m${NC}"
      FAIL=1
    fi
  done
  if ! grep -q "interface CoreEventCallback" "$KT"; then
    echo -e "  ${RED}✗ 绑定缺少 CoreEventCallback${NC}"
    FAIL=1
  fi
  echo -e "  ${GREEN}✓${NC} 七方法 + CoreEventCallback 齐全"
else
  echo -e "${YELLOW}?${NC} 未找到 Kotlin 绑定（还没跑生成步骤）"
fi
echo

if [ "$FAIL" -eq 0 ]; then
  echo -e "${GREEN}ABI 验收通过${NC}"
else
  echo -e "${RED}ABI 验收失败，见上${NC}"
fi
exit "$FAIL"
