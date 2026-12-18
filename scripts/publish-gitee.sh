#!/usr/bin/env bash
# CI 用：把代码 + Release「外壳」镜像到 Gitee。
#
# 前置：GITEE_TOKEN 环境变量（Gitee 私人令牌，需 repos 权限）。
# 用法：GITEE_TOKEN=<token> bash scripts/publish-gitee.sh <tag>
#
# ⚠️ 为什么不在这里传安装包（2026-12-18 实测结论）：
#   GitHub Actions 海外 runner → Gitee 跨境上行只有 12~17 KB/s，
#   1MB 都传不完（curl 28，300s 超时，0 bytes received）。多个开源项目
#   实测一致，有人 1MB 卡 68% 后放弃。Gitee attach_files 又不支持断点续传，
#   整体重试只会重复挂附件。
#   所以分工是：**CI 只建壳（代码 + release 说明 + GitHub 下载直链），
#   安装包由国内本机跑 scripts/sync-gitee-assets.sh 补挂**（国内出口快得多）。
#
# 安全：token 只在 curl 参数与 remote URL 中出现，绝不 echo；CI 会标为 secret。
set -euo pipefail

TAG="${1:?用法: publish-gitee.sh <tag>}"
OWNER="gqxx408"
REPO="drafftink-homework"
API="https://gitee.com/api/v5/repos/${OWNER}/${REPO}"
GH_URL="https://github.com/${OWNER}/${REPO}/releases/tag/${TAG}"

if [ -z "${GITEE_TOKEN:-}" ]; then
  echo "GITEE_TOKEN 未设置：跳过 Gitee 镜像（不视为失败）" >&2
  exit 0
fi

# 1) 代码镜像：--force 是因为 Gitee 仓库历史上是手工管理的，
#    现在以 GitHub master 为唯一权威。
#    取 origin/master 而非 HEAD——stable tag 触发时 HEAD 是 tag commit，
#    推它当 master 会把 master 回退到打 tag 的那个点。
echo "→ 推送代码到 Gitee ${OWNER}/${REPO} (master)"
git fetch origin master:refs/remotes/origin/master >/dev/null 2>&1 || true
SRC="refs/remotes/origin/master"
git rev-parse --verify "$SRC" >/dev/null 2>&1 || SRC="HEAD"
git push --force "https://oauth2:${GITEE_TOKEN}@gitee.com/${OWNER}/${REPO}.git" "${SRC}:refs/heads/master" >/dev/null 2>&1

# 2) 找或建 release。body 里放 GitHub 直链，让国内用户知道去哪下安装包。
echo "→ 查询 Gitee release: ${TAG}"
EXISTING="$(curl -sS --max-time 30 "${API}/releases/tags/${TAG}?access_token=${GITEE_TOKEN}")"
RELEASE_ID="$(printf '%s' "$EXISTING" | python3 -c 'import sys,json; print(json.load(sys.stdin).get("id",""))' 2>/dev/null || true)"

BODY="本版本由 CI 自动镜像。安装包请从 GitHub Release 下载：${GH_URL}

国内下载附件由本机脚本 scripts/sync-gitee-assets.sh 补挂（GitHub 海外 runner 到 Gitee 上行过慢，无法在 CI 内直传）。"

if [ -z "$RELEASE_ID" ]; then
  echo "→ 创建 Gitee release: ${TAG}"
  PAYLOAD="$(python3 -c 'import json,sys; print(json.dumps({"access_token":sys.argv[1],"tag_name":sys.argv[2],"name":sys.argv[2],"body":sys.argv[3],"target_commitish":"master","prerelease":False}))' "$GITEE_TOKEN" "$TAG" "$BODY")"
  CREATED="$(curl -sS --max-time 30 -X POST -H 'Content-Type: application/json' -d "$PAYLOAD" "${API}/releases")"
  RELEASE_ID="$(printf '%s' "$CREATED" | python3 -c 'import sys,json; d=json.load(sys.stdin); print(d.get("id",""))' 2>/dev/null || true)"
else
  # 已存在则更新说明（PATCH 是整体更新，tag_name/name/target_commitish 必须一并带上，否则 400）。
  PATCH="$(python3 -c 'import json,sys; print(json.dumps({"access_token":sys.argv[1],"tag_name":sys.argv[2],"name":sys.argv[2],"body":sys.argv[3],"target_commitish":"master"}))' "$GITEE_TOKEN" "$TAG" "$BODY")"
  curl -sS --max-time 30 -X PATCH -H 'Content-Type: application/json' -d "$PATCH" "${API}/releases/${RELEASE_ID}" >/dev/null 2>&1 || true
fi

if [ -z "$RELEASE_ID" ]; then
  echo "❌ Gitee release 创建/查询失败" >&2
  exit 1
fi

echo "完成：Gitee release ${TAG} 外壳就绪（id=${RELEASE_ID}）。安装包请用 scripts/sync-gitee-assets.sh 从国内网络补挂。"
