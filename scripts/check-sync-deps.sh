#!/usr/bin/env bash
# homework-sync 依赖红线检查（TCP 同步协议提示词 §2 + 手机端零 C 目标）
#
#   本 crate 严禁链入：sqlx / libsqlite3-sys / libsql / rusqlite / libp2p（网络栈）
#
# 为什么要做成脚本而不是靠人 review：某天有人为了「顺手在同步层读一下作业库」
# 加了 `sqlx` 或 `hub-p2p`，红线就悄悄破了——而 libp2p 会经 hub-core 把 sqlx +
# 整个网络栈（QUIC/tcp/gossipsub 30+ crate）连同 libsqlite3-sys 一起拉进手机端，
# 在 NDK 下重现 fjall 迁移要消除的 C 符号冲突与二进制膨胀。所以挂进 clippy 前跑，
# 破了就红。
#
# ⚠️ 例外：`libp2p-identity` **允许**。它是纯 Rust 的 Ed25519 密钥 + PeerId 原语
#   （无网络、无 C），SignedEvent 的签名/验签与 to_peer_id() 必须用它。红线禁的是
#   `libp2p` 这个**网络栈 meta crate**（会经 hub-core 拉 sqlx 与整套传输），不是
#   这个加密原语。
#
# 用法：
#   bash scripts/check-sync-deps.sh
#
# 退出码：0 = 通过；1 = 红线被破。
set -uo pipefail

cd "$(dirname "$0")/.."

# 从 `cargo tree` 输出提取**纯依赖名**（去掉版本号与树形符号）。
#
# ⚠️ 为什么要专门处理：`--prefix none` 只去掉树形前缀，**版本号还在**
#   （`sqlxv0.7.4`），所以 `grep -x "sqlx"` 永远匹配不上——
#   检查会「因为理由错误而通过」。这里用正则剥掉尾部版本号，得到干净的包名。
dep_names() {
  cargo tree -p "$1" --prefix none 2>/dev/null \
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
echo " 红线检查：homework-sync 不得链 sqlx / libp2p 网络栈 / SQLite C driver"
echo "=============================================="
echo

CRATE="homework-sync"

# crate 可能不在 workspace（被 exclude 的那些单独查）
if ! cargo metadata --no-deps --format-version 1 2>/dev/null | grep -q "\"name\":\"$CRATE\""; then
  echo -e "${YELLOW}跳过${NC} $CRATE（不在当前 workspace，需进其目录单独检查）"
  exit 0
fi

deps="$(dep_names "$CRATE")"
FAIL=0

if [ -z "$deps" ]; then
  echo -e "  ${YELLOW}无法解析依赖树（crate 尚未编译？）${NC}"
  exit 1
fi

echo "── $CRATE ──"

# 严禁出现的依赖（精确包名；`libp2p-identity` 不在其列，属允许项）
BANNED="sqlx sqlx-core sqlx-sqlite libsqlite3-sys libsql rusqlite libp2p"

for banned in $BANNED; do
  if echo "$deps" | grep -qx "$banned"; then
    echo -e "  ${RED}✗ 发现禁止依赖：$banned${NC}"
    FAIL=1
  fi
done

# 反向确认：libp2p-identity 应当存在（SignedEvent 签名/验签所需，纯 Rust）
if echo "$deps" | grep -qx "libp2p-identity"; then
  echo -e "  ${GREEN}✓ libp2p-identity 在列（允许：纯 Rust 加密原语，非网络栈）${NC}"
else
  echo -e "  ${YELLOW}⚠ libp2p-identity 未出现（SignedEvent 当前未用到签名？可忽略）${NC}"
fi

if [ "$FAIL" -eq 0 ]; then
  n=$(echo "$deps" | wc -l | tr -d ' ')
  echo -e "  ${GREEN}✓ 通过${NC}（$n 个依赖，无 sqlx / libp2p 网络栈 / SQLite C driver）"
  echo
  echo -e "${GREEN}homework-sync 红线全部通过${NC}"
  exit 0
else
  echo
  echo -e "${RED}红线被破${NC}"
  echo -e "  修复指引：homework-sync 只应依赖 hub-p2p-types（事件类型）+ homework-ports"
  echo -e "  （StoragePort/ClockPort）。任何需要 sqlx / 网络栈的逻辑，必须挪到桌面端"
  echo -e "  hub-p2p / hub-core，或经端口注入——绝不能直接进 homework-sync。"
  echo -e "  声明式锁死另见仓库根 deny.toml（cargo-deny 可用时生效）。"
  exit 1
fi
