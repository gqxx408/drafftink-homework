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
#    ⚠️ 判断必须用 HTTP 状态码：无效 token → 401，有效 → 200。
#    之前用 grep '"message"' 猜响应体，容易误判（有效响应用户字段也可能含 message）。
TOKEN_CODE="$(curl -sS --max-time 20 -o /dev/null -w '%{http_code}' \
  "https://gitee.com/api/v5/user?access_token=${GITEE_TOKEN}")"
# 打印脱敏指纹（前4后4），方便确认脚本读到的就是刚生成的那个 token
fp="${GITEE_TOKEN:0:4}…${GITEE_TOKEN: -4}"
echo "→ 使用 GITEE_TOKEN 指纹：${fp}（长度 ${#GITEE_TOKEN}）"
if [ "$TOKEN_CODE" != "200" ]; then
  echo "❌ GITEE_TOKEN 无效（HTTP ${TOKEN_CODE}，指纹 ${fp}）" >&2
  echo "   排查顺序：" >&2
  echo "   1. 指纹/长度对不对你刚生成的令牌？不对=传参传错了旧值或带了空格" >&2
  echo "   2. 新令牌是否勾选了 repos 权限？Gitee 令牌权限不含 repos 会被拒" >&2
  echo "   3. 刚生成的令牌等 1-2 分钟再试（Gitee 偶有缓存延迟）" >&2
  echo "   4. 确认复制时没带进引号/空格/换行" >&2
  exit 1
fi
echo "→ GITEE_TOKEN 校验通过（HTTP 200）"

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
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DOWNLOADER="$SCRIPT_DIR/github_asset_downloader.py"
UPLOADER="$SCRIPT_DIR/gitee_asset_uploader.py"
# 文件间并发 × 单文件 Range 段数。默认 4×8（总连接上限 32）。
# 实测 3×6 下完 70MB 约 5 分钟；瓶颈是 GitHub→国内带宽，加太多线程会触发限流。
# 想调大：GITHUB_DL_THREADS=6 GITHUB_DL_CHUNKS=12 bash ...
FILE_THREADS="${GITHUB_DL_THREADS:-4}"      # 文件间并发
CHUNK_THREADS="${GITHUB_DL_CHUNKS:-8}"      # 单文件内 Range 段数
UPLOAD_THREADS="${GITEE_UPLOAD_THREADS:-4}" # 上传到 Gitee 的并发路数
echo "→ 从 GitHub 下载 ${TAG}（${FILE_THREADS} 文件并发 × ${CHUNK_THREADS} 段）"
MULTI_DOWNLOADER="$SCRIPT_DIR/github_assets_downloader.py"
gh release view "$TAG" --repo "${OWNER}/${REPO}" --json assets \
  -q '.assets[] | [(.size|tostring), .name, .url] | @tsv' > "$WORK/manifest-all"

# 过滤出真正需要下载的：跳过源码归档、>100MB、Gitee 已有同大小（幂等）
: > "$WORK/manifest"
while IFS=$'\t' read -r want name asset_url; do
  [ -n "$name" ] || continue
  case "$name" in
    *.zip|*.tar.gz) continue ;;
  esac
  if [ "$want" -gt 104857600 ]; then
    echo "  跳过 ${name}（$((want/1048576))MB 超过 Gitee 单文件 100MB 上限）"
    continue
  fi
  if [ "${EXISTING[$name]:-}" = "$want" ]; then
    echo "  已存在且大小一致，跳过：${name}"
    continue
  fi
  printf '%s\t%s\t%s\n' "$want" "$name" "$asset_url" >> "$WORK/manifest"
done < "$WORK/manifest-all"

failed=0
TO_UPLOAD=()
if [ -s "$WORK/manifest" ]; then
  # 多文件并发下载：stdout 只输出成功路径，进度走 stderr。
  # 用临时文件而非进程替换——mapfile 拿不到子进程退出码，失败会被吞。
  if "$PY" "$MULTI_DOWNLOADER" "$WORK/manifest" "$WORK" \
       "$FILE_THREADS" "$CHUNK_THREADS" > "$WORK/downloaded.txt"; then
    mapfile -t TO_UPLOAD < "$WORK/downloaded.txt"
  else
    echo "  部分文件下载失败。重跑本脚本即可——幂等检查会跳过已成功的。" >&2
    failed=$((failed + 1))
    mapfile -t TO_UPLOAD < "$WORK/downloaded.txt" || true
  fi
fi

if [ "${#TO_UPLOAD[@]}" -gt 0 ]; then
  echo "→ 上传 ${#TO_UPLOAD[@]} 个附件到 Gitee（${UPLOAD_THREADS} 路并发）"
  if ! "$PY" "$UPLOADER" "$API" "$RELEASE_ID" "$GITEE_TOKEN" "$UPLOAD_THREADS" "${TO_UPLOAD[@]}"; then
    echo "  部分附件上传失败。重跑本脚本即可——幂等检查会跳过已成功上传的。" >&2
    failed=$((failed + 1))
  fi
fi

echo "完成：${TAG} 附件补挂结束，失败 ${failed} 个"
[ "$failed" -eq 0 ]
