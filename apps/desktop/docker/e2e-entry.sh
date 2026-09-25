#!/bin/sh
# e2e 测试入口：等中枢就绪 → 跑全部用例 → 按结果打绿/红横幅。
set -u

HUB="${HUB_ADDR:-http://hub-api:8080}"
ADMIN="${HUB_ADMIN_PASSWORD:-admin123}"

echo "═══ e2e 测试容器启动 ═══"
echo "目标中枢 : $HUB"
echo "数据库   : ${HUB_E2E_DB_PATH:-/data/hub.db}"

# compose 已用 depends_on(service_healthy) 保证中枢先就绪，这里再兜底轮询一次：
# 避免“健康检查通过，但 schema 还没完全刷出来”的瞬间。
i=0
until curl -fsS -X POST \
        -H 'Content-Type: application/json' \
        -d "{\"username\":\"admin\",\"password\":\"$ADMIN\"}" \
        "$HUB/api/auth/login" >/dev/null 2>&1; do
    i=$((i+1))
    if [ "$i" -ge 60 ]; then
        echo "❌ 中枢在 60s 内仍未就绪，放弃。HUB_ADDR=$HUB"
        exit 1
    fi
    sleep 1
done
echo "✅ 中枢已就绪，开始端到端测试…"
echo

# 串行跑（--test-threads=1）避免 4 个场景互相干扰/共享 SQLite 锁。
cargo test --test e2e -- --nocapture --test-threads=1
RC=$?

echo
if [ "$RC" -eq 0 ]; then
    echo "─────────────────────────────────────"
    echo "  🎉  ✅  全部端到端测试通过  ✅  🎉"
    echo "─────────────────────────────────────"
else
    echo "─────────────────────────────────────"
    echo "  ❌  存在失败用例，请看上方红色 diff"
    echo "─────────────────────────────────────"
fi
exit "$RC"