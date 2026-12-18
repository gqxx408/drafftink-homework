#!/usr/bin/env bash
# 本机补挂：把 GitHub Release 的安装包上传到 Gitee 同名 release（国内网络执行）。
#
# 为什么是本机脚本而不是 CI job：GitHub 海外 runner → Gitee 跨境上行只有
# 12~17 KB/s，1MB 都传不完（2026-12-18 实测，多个开源项目同样结论）。
# 国内出口快得多，所以 CI 只建 Gitee release 外壳，附件交给本机补挂。
#
# 前置：
#   - GITEE_TOKEN 环境变量（Gitee 私人令牌，需 repos 权限）
#   - gh CLI 已登录 GitHub（`gh auth login`）
#   - jq / python3（用 python3 解析 JSON，不强依赖 jq）
#
# 用法：GITEE_TOKEN=<token> bash scripts/sync-gitee-assets.sh <tag>
# 例：  GITEE_TOKEN=xxx bash scripts/sync-gitee-assets.sh stable-261218-1
#
# 幂等：先查 Gitee 已有附件，同名且大小一致就跳过；重跑安全。
# 配额：Gitee 免费版单文件 ≤100MB、单仓库附件总计 ≤1GB，超限会 400，
#       需到 Gitee 网页删除旧版本附件释放空间。
set -euo pipefail

TAG="${1:?用法: sync-gitee-assets.sh <tag>}"
OWNER="gqxx408"
REPO="drafftink-homework"
API="https://gitee.com/api/v5/repos/${OWNER}/${REPO}"

if [ -z "${GITEE_TOKEN:-}" ]; then
  echo "GITEE_TOKEN 未设置" >&2
  exit 1
fi
command -v gh >/dev/null 2>&1 || { echo "需要 gh CLI（gh auth login 先登录）" >&2; exit 1; }

# 1) 找 Gitee release（CI 已建好外壳）
echo "→ 查询 Gitee release: ${TAG}"
REL_JSON="$(curl -sS --max-time 30 "${API}/releases/tags/${TAG}?access_token=${GITEE_TOKEN}")"
RELEASE_ID="$(printf '%s' "$REL_JSON" | python3 -c 'import sys,json; print(json.load(sys.stdin).get("id",""))' 2>/dev/null || true)"
if [ -z "$RELEASE_ID" ]; then
  echo "❌ Gitee 上找不到 release ${TAG}，请先让 CI 跑一次 publish-gitee.sh" >&2
  exit 1
fi

# 2) Gitee 已有附件清单（name -> size）
declare -A EXISTING
while IFS=$'\t' read -r name size; do
  [ -n "$name" ] && EXISTING["$name"]="$size"
done < <(curl -sS --max-time 30 "${API}/releases/${RELEASE_ID}/attach_files?access_token=${GITEE_TOKEN}&per_page=100" \
  | python3 -c 'import sys,json
try:
    for a in json.load(sys.stdin): print(f"{a.get(\"name\",\"\")}\t{a.get(\"size\",0)}")
except Exception: pass' 2>/dev/null)

# 3) 从 GitHub release 下载产物到临时目录（逐文件、按大小校验，避免单个流失败丢全部）
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
echo "→ 从 GitHub 下载 ${TAG} 的产物"
gh release view "$TAG" --repo "${OWNER}/${REPO}" --json assets \
  -q '.assets[] | "\(.size)\t\(.name)"' > "$WORK/manifest"

failed=0
while IFS=$'\t' read -r want name; do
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
  ok=0
  for try in 1 2 3; do
    if gh release download "$TAG" --repo "${OWNER}/${REPO}" --pattern "$name" --dir "$WORK" --clobber >/dev/null 2>&1 \
       && [ "$(wc -c < "$f" 2>/dev/null || echo 0)" = "$want" ]; then
      ok=1
      break
    fi
    sleep 2
  done
  if [ "$ok" != "1" ]; then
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
