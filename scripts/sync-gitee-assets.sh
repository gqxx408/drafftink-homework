#!/usr/bin/env bash
# 本机补挂：把 GitHub Release 的安装包上传到 Gitee 同名 release（国内网络执行）。
#
# 为什么是本机脚本而不是 CI job：GitHub 海外 runner → Gitee 跨境上行只有
# 12~17 KB/s，1MB 都传不完（2026-12-18 实测，多个开源项目同样结论）。
# 国内出口快得多，所以 CI 只建 Gitee release 外壳，附件交给本机补挂。
#
# 前置：
#   - Gitee 私人令牌（需 repos 权限），两种传法任选：
#       ① 第二参数（PowerShell 友好，推荐）：bash scripts/sync-gitee-assets.sh <tag> <token>
#       ② 环境变量（Git Bash）：GITEE_TOKEN=<token> bash scripts/sync-gitee-assets.sh <tag>
#   - gh CLI 已登录 GitHub（`gh auth login`）
#   - python3 或 python（解析 JSON，不强依赖 jq）
#
# 例（PowerShell）：
#   bash scripts/sync-gitee-assets.sh stable-261218-1 <token>
# 例（Git Bash）：
#   GITEE_TOKEN=<token> bash scripts/sync-gitee-assets.sh stable-261218-1
#
# 幂等：先查 Gitee 已有附件，同名且大小一致就跳过；重跑安全。
# 配额：Gitee 免费版单文件 ≤100MB、单仓库附件总计 ≤1GB，超限会 400，
#       需到 Gitee 网页删除旧版本附件释放空间。
set -euo pipefail

TAG="${1:?用法: sync-gitee-assets.sh <tag> [token]}"
# token 两种来源：第二参数优先（PowerShell 里 $env: 设的变量常传不进 bash 子进程），
# 其次环境变量（Git Bash 常用）。
GITEE_TOKEN="${2:-${GITEE_TOKEN:-}}"
OWNER="gqxx408"
REPO="drafftink-homework"
API="https://gitee.com/api/v5/repos/${OWNER}/${REPO}"

if [ -z "${GITEE_TOKEN}" ]; then
  echo "GITEE_TOKEN 未设置。用法：" >&2
  echo "  PowerShell: bash scripts/sync-gitee-assets.sh ${TAG} <token>" >&2
  echo "  Git Bash:   GITEE_TOKEN=<token> bash scripts/sync-gitee-assets.sh ${TAG}" >&2
  exit 1
fi
command -v gh >/dev/null 2>&1 || { echo "需要 gh CLI（gh auth login 先登录）" >&2; exit 1; }

# JSON 解析：Windows Git Bash 常常只有 python 没有 python3，必须有回落。
# 之前所有 python3 调用在 2>/dev/null 下静默失败，导致 release id 解析为空、
# 被误报成「找不到 release」——就是这个坑。
if command -v python3 >/dev/null 2>&1; then
  PY=python3
elif command -v python >/dev/null 2>&1; then
  PY=python
else
  echo "需要 python3 或 python（用于解析 Gitee API 的 JSON）" >&2
  exit 1
fi

# 0) 先验证 token 有效（轻量 API，避免附件传半天才发现认证失败）。
#    Gitee 对无效 token 返回 401 JSON；有效则返回用户信息。
TOKEN_CHECK="$(curl -sS --max-time 20 "https://gitee.com/api/v5/user?access_token=${GITEE_TOKEN}")"
if printf '%s' "$TOKEN_CHECK" | grep -q '"message"'; then
  echo "❌ GITEE_TOKEN 无效：$(printf '%s' "$TOKEN_CHECK" | head -c 120)" >&2
  echo "   去 Gitee 设置 → 私人令牌重新生成，并确认复制时没有多余空格/引号。" >&2
  exit 1
fi
echo "→ GITEE_TOKEN 校验通过"

# 1) 找 Gitee release（CI 已建好外壳）。
#    ⚠️ 查询用**匿名** API：公开仓库不需要 token，且带无效 token 时 Gitee 会返回
#    401 JSON（{"message":"..."}），解析出的 id 为空会被误判成「release 不存在」。
#    token 只在上传附件时用——这样报错能明确区分「找不到 release」和「token 无效」。
echo "→ 查询 Gitee release: ${TAG}（匿名）"
REL_JSON="$(curl -sS --max-time 30 "${API}/releases/tags/${TAG}")"
RELEASE_ID="$(printf '%s' "$REL_JSON" | "$PY" -c 'import sys,json; print(json.load(sys.stdin).get("id",""))' 2>/dev/null || true)"
if [ -z "$RELEASE_ID" ]; then
  echo "❌ Gitee 上找不到 release ${TAG}（匿名查询返回：$(printf '%s' "$REL_JSON" | head -c 120)）" >&2
  echo "   若网页上能看到，请检查 tag 拼写；否则先让 CI 跑一次 publish-gitee.sh 建外壳。" >&2
  exit 1
fi
echo "   找到 release id=${RELEASE_ID}"

# 2) Gitee 已有附件清单（name -> size）
declare -A EXISTING
while IFS=$'\t' read -r name size; do
  [ -n "$name" ] && EXISTING["$name"]="$size"
done < <(curl -sS --max-time 30 "${API}/releases/${RELEASE_ID}/attach_files?per_page=100" \
  | "$PY" -c 'import sys,json
try:
    for a in json.load(sys.stdin): print(f"{a.get(\"name\",\"\")}\t{a.get(\"size\",0)}")
except Exception: pass' 2>/dev/null)

# 3) 从 GitHub release 下载产物（Range 分段并发，直连国内单线程常只有几十 KB/s）
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
DOWNLOADER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/github_asset_downloader.py"
THREADS="${GITHUB_DL_THREADS:-8}"
echo "→ 从 GitHub 下载 ${TAG} 的产物（${THREADS} 段并发）"
gh release view "$TAG" --repo "${OWNER}/${REPO}" --json assets \
  -q '.assets[] | [(.size|tostring), .name, .url] | @tsv' > "$WORK/manifest"

failed=0
while IFS=$'\t' read -r want name asset_url; do
  [ -n "$name" ] || continue
  # 跳过 Gitee 会自动生成的源码归档，以及超大文件（>100MB 免费版上限）
  case "$name" in
    *.zip|*.tar.gz) continue ;;
  esac
  if [ "$want" -gt 104857600 ]; then
    echo "  跳过 ${name}（$((want/1048576))MB 超过 Gitee 单文件 100MB 上限）"
    continue
  fi
  f="$WORK/$name"
  # 已有同名同大小 → 跳过上传（幂等）
  if [ "${EXISTING[$name]:-}" = "$want" ]; then
    echo "  已存在且大小一致，跳过：${name}"
    continue
  fi
  echo "  ↓ 下载 ${name}（${THREADS} 段）"
  # 并发下载器内部已对每段重试 3 次并校验总大小；这里不再整体重试整个文件。
  if ! "$PY" "$DOWNLOADER" "$asset_url" "$want" "$f" "$THREADS"; then
    echo "  ❌ 下载失败：${name}" >&2
    failed=$((failed + 1))
    continue
  fi

  echo "→ 上传附件到 Gitee: ${name} ($((want/1048576))MB)"
  # 国内出口通常 1~10s/文件；不做整体重试（attach_files 不支持断点续传，
  # 重传可能挂出两份）。失败了重跑本脚本即可——上面的幂等检查会跳过已传的。
  code="$(curl -sS --max-time 1800 -o /dev/null -w '%{http_code}' -X POST \
    -F "access_token=${GITEE_TOKEN}" \
    -F "file=@${f}" \
    "${API}/releases/${RELEASE_ID}/attach_files")" || code="000"
  if [ "$code" = "201" ] || [ "$code" = "200" ]; then
    echo "  ✅ 已上传：${name}"
  else
    echo "  ❌ 上传失败（HTTP ${code}）：${name}。可能是配额满（免费版单库 1GB），去 Gitee 删旧版附件后重跑。" >&2
    failed=$((failed + 1))
  fi
done < "$WORK/manifest"

echo "完成：${TAG} 附件补挂结束，失败 ${failed} 个"
[ "$failed" -eq 0 ]
