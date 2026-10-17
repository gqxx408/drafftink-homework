#!/usr/bin/env bash
# 跨 driver 一致性验证（提示词 §8「双端一致」照妖镜）
#
# 桌面 sqlx 与移动 redb 是两个 driver，分属不同 crate（移动端被 exclude），
# 无法在同一个测试进程里对跑。本脚本按正确顺序跑两侧，用共享黄金文件比对：
#
#   1) 桌面侧（sqlx）   造库 → 造快照 → 写 target/parity/snapshot.golden.json
#   2) 移动侧（redb）   读同一份库 → 造快照 → 与黄金逐字节比对
#
# 用法：bash scripts/verify-parity.sh
set -uo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
export HOMEWORK_PARITY_DIR="$ROOT/target/parity"
mkdir -p "$HOMEWORK_PARITY_DIR"
GOLDEN="$HOMEWORK_PARITY_DIR/snapshot.golden.json"

RED='\033[0;31m'; GREEN='\033[0;32m'; YELLOW='\033[1;33m'; NC='\033[0m'
FAIL=0

echo "=============================================="
echo " 跨 driver 一致性验证（sqlx ↔ redb）"
echo "=============================================="
echo

# ── 1) 桌面侧：写黄金文件 ──
echo "── [1/2] 桌面侧 homework-core（sqlx）：生成黄金快照 ──"
if cargo test -p homework-core --test cross_driver_parity -- --nocapture > /tmp/parity_sqlx.log 2>&1; then
  echo -e "${GREEN}✓ 通过${NC}"
else
  echo -e "${RED}✗ 失败${NC}（详见 /tmp/parity_sqlx.log）"
  tail -25 /tmp/parity_sqlx.log | sed 's/^/    /'
  FAIL=1
fi
echo

if [ ! -f "$GOLDEN" ]; then
  echo -e "${RED}黄金文件未生成，后续比对无从进行${NC}"
  exit 1
fi
echo "  黄金文件：$GOLDEN ($(wc -c < "$GOLDEN") 字节)"
echo

# ── 2) 移动侧：比对黄金文件 ──
echo "── [2/2] 移动侧 homework-storage-sqlite（redb）：比对黄金 ──"
if (cd crates/homework-storage-sqlite && cargo test --test cross_driver_parity -- --nocapture) > /tmp/parity_rusqlite.log 2>&1; then
  echo -e "${GREEN}✓ 通过 —— 两个 driver 对同一份 hw.db 给出逐字节相同的快照${NC}"
else
  echo -e "${RED}✗ 失败 —— 两个 driver 的快照不一致，双端会算出不同预警${NC}"
  grep -E "跨 driver|差异路径|^  \.|panicked" /tmp/parity_rusqlite.log | head -25 | sed 's/^/    /'
  FAIL=1
fi
echo

# ── 3) 判定层一致：两端跑同一个 decide_class ──
echo "── [3/3] 判定层：homework-domain 纯函数自测 ──"
if cargo test -p homework-domain > /tmp/parity_domain.log 2>&1; then
  n=$(grep -oE "[0-9]+ passed" /tmp/parity_domain.log | head -1)
  echo -e "${GREEN}✓ 通过${NC}（$n）"
else
  echo -e "${RED}✗ 失败${NC}"
  grep -E "FAILED|panicked" /tmp/parity_domain.log | head -10 | sed 's/^/    /'
  FAIL=1
fi
echo

# ── 4) 旧引擎 vs 新判定层（同一 driver 内的回归锁）──
echo "── [4/4] 回归：旧引擎输出 == 纯判定层输出 ──"
if cargo test -p homework-core --test warning_parity > /tmp/parity_warn.log 2>&1; then
  n=$(grep -oE "[0-9]+ passed" /tmp/parity_warn.log | head -1)
  echo -e "${GREEN}✓ 通过${NC}（$n）"
else
  echo -e "${RED}✗ 失败 —— 判定层与旧引擎输出不一致${NC}"
  grep -E "panicked|left:|right:" /tmp/parity_warn.log | head -6 | sed 's/^/    /'
  FAIL=1
fi
echo

if [ "$FAIL" -eq 0 ]; then
  echo -e "${GREEN}全部一致性检查通过${NC}"
  echo "  判定逻辑全仓库一份（homework-domain），两个 driver 共用。"
else
  echo -e "${RED}存在不一致，见上${NC}"
fi
exit "$FAIL"
