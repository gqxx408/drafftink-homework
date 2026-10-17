#!/usr/bin/env bash
# 判定层双端一致（提示词 §8「双端一致（最重要）」的判定环节）
#
# ## 补的是什么
#
# 现有的 verify-parity.sh 验了两件事：
#   - 两个 driver 对同一份 hw.db 造出**逐字节相同的快照**；
#   - homework-domain 的判定单测 + 旧引擎 vs 新判定层的回归锁。
#
# 但**「判定结果」本身**两端一致没有直接证据——
# 快照相同只是必要条件。理论上仍可能存在「快照一样但判定输入组装不同」
# 的漏洞（比如两端把since/grade 算成了不同值）。
#
# 本脚本补上这一环：
#   1) 桌面侧（sqlx）    造 SQLite 库 → 造快照 → decide_class → 写指纹
#   2) 移动侧（redb）    自造一份**等价** redb 库（seed_equivalent 复刻 seed_sql）
#                        → 造快照 → decide_class → 写指纹
#   3) 比对两个指纹
#
# ⚠️ 注意：redb 打不开桌面侧的 SQLite 文件，所以移动侧**不复用** $DB，
# 而是用 seed_* 原语造一份与桌面 seed_sql() 逐字等价的数据再判定。
# 指纹覆盖的是「判定结果」而非「原始库字节」，因此只要两端产出相同指纹，
# 即证明判定层双端一致仍然成立。
#
# ## 指纹覆盖什么
#
#   warning_id | severity | reason | status
#
# severity 决定**圆点颜色**，status 决定「老师是否已处理」——
# 正是提示词 §8 要求「预警等级/圆点颜色一致」的那部分。
# 刻意**不含** created_at：墙钟时间两端差几毫秒就会让指纹不同，
# 那是假阳性而非真实分歧。
#
# ## 为什么必须分两个进程
#
# 桌面 sqlx 与移动 redb 分属不同 crate（移动端被 exclude，无法同进程对跑），
# 所以用共享文件交换结果，而非同进程对跑。
set -uo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
# ⚠️ 必须是**绝对路径**：cargo test 的子进程工作目录是
# crates/homework-core（不是仓库根），相对路径会写到那个 crate 底下去，
# 于是脚本这边「文件没生成」而测试那边「写成功了」——两边都绿，最难查的那种。
#
# Windows 上还要转成 Windows 风格（Rust 的 std::env::var 拿到的是反斜杠路径）。
# ⚠️ 用 cygpath -m 而非 `pwd -W`：后者在某些 Git Bash 配置下会输出**两行**
# （Windows + Unix 各一行），拼进路径后所有后续路径都失效。
WORK_RAW="${HOMEWORK_PARITY_DIR:-$ROOT/target/parity}"
mkdir -p "$WORK_RAW"
WORK="$(cygpath -m "$WORK_RAW" 2>/dev/null || echo "$WORK_RAW")"
if [ -z "$WORK" ]; then
  echo "无法解析工作目录: $WORK_RAW" >&2
  exit 1
fi


DB="$WORK/judgment.db"
DESKTOP_FP="$WORK/judgment.desktop.txt"
# ⚠️ 移动侧（fjall）打不开桌面的 SQLite，所以本侧**自己造**一份等价 fjall 库
# （judge-fingerprint.rs 内 seed_equivalent 复刻 seed_sql），不再读 $DB。
#
# ⚠️⚠️ 每次跑之前**必须**清掉旧库：redb 是单文件、fjall 是**目录**，切换引擎后
# 残留的 redb 文件会让 fjall 建目录时撞 `AlreadyExists`(os code 183) 直接失败。
# 而且不清指纹文件会出现「移动侧失败但比对却通过」的假阳性——脚本拿的是上一轮
# 遗留的 judgment.mobile.txt。`rm -rf` 对文件和目录都安全。
MOBILE_DB="$WORK/judgment.mobile.store"
MOBILE_FP="$WORK/judgment.mobile.txt"
rm -rf "$MOBILE_DB" "$MOBILE_FP"

RED='\033[0;31m'; GREEN='\033[0;32m'; YELLOW='\033[1;33m'; NC='\033[0m'
FAIL=0

echo "=============================================="
echo " 判定层双端一致（sqlx ↔ redb，等价种子）"
echo "=============================================="
echo "  工作目录: $WORK"
echo

# ── 1) 桌面侧造库 + 判定 ──
echo "── [1/3] 桌面侧 homework-core（sqlx）──"
# ⚠️ 必须**导出** HOMEWORK_PARITY_DIR：cargo test 的子进程工作目录是
# crates/homework-core，不设的话它会把自己的相对路径写进
# crates/homework-core/target/parity/ —— 测试显示「成功」而文件在别处，
# 两边都绿，最难查的一种。
if HOMEWORK_PARITY_DIR="$WORK" cargo test -p homework-core --test judgment_fingerprint -- --nocapture > /tmp/jd_sqlx.log 2>&1; then
  if [ -f "$DESKTOP_FP" ]; then
    echo -e "${GREEN}✓${NC} 桌面侧指纹: $(cat "$DESKTOP_FP")"
  else
    echo -e "${RED}✗ 桌面侧未写出指纹文件${NC}"
    FAIL=1
  fi
else
  echo -e "${RED}✗ 桌面侧失败${NC}（详见 /tmp/jd_sqlx.log）"
  tail -20 /tmp/jd_sqlx.log | sed 's/^/    /'
  FAIL=1
fi
echo

if [ ! -f "$DB" ]; then
  echo -e "${RED}共享库文件未生成：$DB${NC}"
  echo "  移动侧无从比对。"
  exit 1
fi
echo "  共享库: $DB ($(wc -c < "$DB") 字节)"
echo

# ── 2) 移动侧自造等价 redb 库 + 判定 ──
echo "── [2/3] 移动侧 homework-android-uniffi（redb）──"
if (cd bindings/android-uniffi && cargo run --quiet --bin judge-fingerprint -- "$MOBILE_DB" "$MOBILE_FP") > /tmp/jd_rusqlite.log 2>&1; then
  if [ -f "$MOBILE_FP" ]; then
    echo -e "${GREEN}✓${NC} 移动侧指纹: $(cat "$MOBILE_FP")"
  else
    echo -e "${RED}✗ 移动侧未写出指纹文件${NC}"
    FAIL=1
  fi
else
  echo -e "${RED}✗ 移动侧失败${NC}（详见 /tmp/jd_rusqlite.log）"
  tail -20 /tmp/jd_rusqlite.log | sed 's/^/    /'
  FAIL=1
fi
echo

# ── 3) 比对 ──
echo "── [3/3] 比对 ──"
if [ -f "$DESKTOP_FP" ] && [ -f "$MOBILE_FP" ]; then
  d=$(cat "$DESKTOP_FP"); m=$(cat "$MOBILE_FP")
  if [ "$d" = "$m" ]; then
    echo -e "${GREEN}✓ 双端判定一致${NC}"
    echo "  指纹: $d"
    echo "  → 两端算出的预警等级/圆点颜色/处理状态相同"
  else
    echo -e "${RED}✗ 双端判定不一致${NC}"
    echo "    桌面(sqlx):     $d"
    echo "    移动(redb): $m"
    echo
    echo "  排查方向："
    echo "    1) 先看 /tmp/jd_sqlx.log 与 /tmp/jd_rusqlite.log 的判定条数是否相同"
    echo "    2) 条数相同但指纹不同 → 某个字段（severity/reason/status）文案分叉"
    echo "    3) 条数不同 → 快照组装有差异，跑 scripts/verify-parity.sh 定位"
    FAIL=1
  fi
else
  echo -e "${RED}缺少指纹文件，无法比对${NC}"
  FAIL=1
fi
echo

if [ "$FAIL" -eq 0 ]; then
  echo -e "${GREEN}判定层双端一致：通过${NC}"
else
  echo -e "${RED}判定层双端一致：失败${NC}"
fi
exit "$FAIL"
