#!/usr/bin/env bash
# 依赖树红线检查（提示词 §8「架构」验收第一条）
#
#   core 依赖树不含 android/jni/napi/ohos（除bridge）
#
# 这条验收如果靠人review，半年内一定会破：某天有人为了「顺手在桌面端
# 读一下剪贴板」加了 `jni` 依赖，红线就悄悄破了。所以做成脚本，
# 挂进 clippy 前跑，破了就红。
#
# 用法：
#   bash scripts/check-port-boundaries.sh          # 检查全部
#   bash scripts/check-port-boundaries.sh --fix-hint  # 附修复指引
#
# 退出码：0 = 全部通过；1 = 有红线被破。
set -uo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
FAIL=0

# 目标 crate → 允许出现的例外（bridge crate 才有）
# 格式："crate:allow1 allow2"
TARGETS=(
  "homework-ports:android jni napi napi-derive-ohos ohos"
  "homework-domain:android jni napi napi-derive-ohos ohos"
  "homework-core:android jni napi napi-derive-ohos ohos"
)

# 从 `cargo tree` 输出提取**纯依赖名**（去掉版本号与树形符号）。
#
# ⚠️ 为什么要专门处理：`--prefix none` 只去掉树形前缀，**版本号还在**
# （`sqlx-corev0.7.4`），所以 `grep -x "sqlx"` 永远匹配不上——
# 检查会「因为理由错误而通过」（实测踩过：注入了 sqlx 仍报✓）。
# 这里用正则剥掉尾部版本号，得到干净的包名。
dep_names() {
  # `--prefix none` 只去掉树形缩进，**版本号仍粘在包名后**（`sqlxv0.7.4`），
  # 所以必须剥掉它，否则 `grep -x "sqlx"` 永远匹配不上——
  # 那会让检查「因为理由错误而通过」（实测踩过：注入了 sqlx 仍报✓）。
  # 剥法：删掉从第一个 `v数字.` 开始到行尾的部分。
  cargo tree -p "$1" -e "${2:-normal}" --prefix none 2>/dev/null \
    | tail -n +2 \
    | tr -d ' ' \
    | sed -E 's/v?[0-9]+\.[0-9]+\.[0-9]+.*$//' \
    | grep -v '^$' \
    | sort -u
}

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

echo "=============================================="
echo " 分层红线检查：端口层与内核不得依赖任何 FFI 框架"
echo "=============================================="
echo

for entry in "${TARGETS[@]}"; do
  crate="${entry%%:*}"
  allow="${entry#*:}"

  # crate 可能不在 workspace（被 exclude 的那些单独查）
  if ! cargo metadata --no-deps --format-version 1 2>/dev/null | grep -q "\"name\":\"$crate\""; then
    echo -e "${YELLOW}跳过${NC} $crate（不在当前 workspace，需进其目录单独检查）"
    continue
  fi
  # 提取依赖名（剥掉版本号，见dep_names 的注释）
  deps="$(dep_names "$crate" normal,build)"

  echo "── $crate ──"

  if [ -z "$deps" ]; then
    echo -e "  ${YELLOW}无法解析依赖树（crate 尚未编译？）${NC}"
    FAIL=1
    continue
  fi

  # 逐个检查禁用词
  for banned in $allow; do
    hits="$(echo "$deps" | grep -x "$banned" || true)"
    if [ -n "$hits" ]; then
      echo -e "  ${RED}✗ 发现禁止依赖：$banned${NC}"
      echo "$deps" | grep -n "$banned" | head -5 | sed 's/^/      /'
      FAIL=1
    fi
  done

  if [ "$FAIL" -eq 0 ]; then
    n=$(echo "$deps" | wc -l | tr -d ' ')
    echo -e "  ${GREEN}✓ 通过${NC}（$n 个依赖，无 FFI 框架）"
  else
    echo -e "  ${RED}红线被破${NC}"
    echo -e "  修复指引：把该依赖移出$crate，改为在 \`bindings/*\` 里用"
    echo -e "  \`Arc<dyn Trait>\` 注入。端口层（homework-ports）尤其不能碰——"
    echo -e "  它被 Android 与鸿蒙两端共用，任何一端的 FFI 框架进来，"
    echo -e "  另一端就再也编不过。"
  fi
  echo
done

# ── 额外检查 1：homework-domain 绝不能链任何 driver/运行时 ──
# 这是「双判定源」的结构性保证：判定层一旦链了某个 driver，
# 另一个互斥 driver 就用不了它，于是不得不把判定抄一份。
# 判定必须是纯函数：输入快照 → 输出预警。
echo "── homework-domain 零 driver 依赖 ──"
dom_deps="$(dep_names homework-domain normal)"
# ⚠️ 刻意**不**禁 tokio：提示词 §2.2 明确要求移动端用 tokio 单例运行时
# （napi-ohos 默认就带 tokio），tokio 不产生原生符号冲突。
# 真正的红线是 **SQLite driver**：两个 libsqlite3-sys 都要链接 `sqlite3`。
dom_bad=""
for d in sqlx sqlx-core sqlx-sqlite libsqlite3-sys rusqlite libp2p; do
  if echo "$dom_deps" | grep -qx "$d"; then
    dom_bad="$dom_bad $d"
  fi
done
if [ -n "$dom_bad" ]; then
  echo -e "  ${RED}✗ homework-domain 链了 driver/运行时：$dom_bad${NC}"
  echo "    判定层必须零 I/O：它要能被桌面 sqlx 与移动 rusqlite 同时复用。"
  echo "    修复：把用到 driver 的代码挪到 driver crate（homework-core /"
  echo "    homework-storage-sqlite），判定逻辑只留在 homework-domain。"
  FAIL=1
else
  echo -e "  ${GREEN}✓ 通过${NC}（无 sqlx / rusqlite / libsqlite3-sys / libp2p）"
fi
echo

# ── 额外检查 2：两个 SQLite driver 必须互斥（libsqlite3-sys 符号冲突）──
# 桌面 sqlx 链 libsqlite3-sys 0.26、移动 rusqlite 链 0.30，两者都要链接
# 符号 `sqlite3`，而一个二进制里同一符号只能有一个实现。
# 所以移动端 driver 永远不进桌面 workspace——这是「两端各用各的 driver」
# 的物质保证，不是配置将就。
echo "── sqlite driver 互斥 ──"

# 必须在 **members 之外**（即出现在 exclude 里）。这里查 exclude 段，
# 因为 members 用的是 "crates/*" 通配，单独列名字反而可疑。
in_exclude=0
if sed -n '/^exclude\s*=/,/]/p' Cargo.toml | grep -q 'crates/homework-storage-sqlite'; then
  in_exclude=1
fi
if [ "$in_exclude" -eq 1 ]; then
  echo -e "  homework-storage-sqlite ${GREEN}已列入 workspace exclude${NC}"
  echo "    → libsqlite3-sys 符号不冲突，两个 driver 可各自独立编译"
else
  echo -e "  ${RED}✗ homework-storage-sqlite 未列入 workspace exclude${NC}"
  echo "    它链的 libsqlite3-sys 0.30（rusqlite bundled）与桌面 sqlx 的 0.26"
  echo "    都要链接符号 sqlite3，同一二进制内不能共存——放进来整个 workspace 直接编不过。"
  echo "    修复：把\"crates/homework-storage-sqlite\" 加进根 Cargo.toml 的 exclude = [...]"
  FAIL=1
fi
echo

if [ "$FAIL" -eq 0 ]; then
  echo -e "${GREEN}全部红线通过${NC}"
else
  echo -e "${RED}有红线被破，见上${NC}"
fi
exit "$FAIL"
