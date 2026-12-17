#!/usr/bin/env bash
# 把 GitHub 上的代码 + Release 产物镜像到 Gitee（CI 用；本地跑亦可）。
#
# 前置：GITEE_TOKEN 环境变量（Gitee 私人令牌，需 repos 权限）。
# 用法：GITEE_TOKEN=<token> bash scripts/publish-gitee.sh <tag> <产物目录>
#   <产物目录> 里放 GitHub release 下载下来的安装包（含子目录）。
#
# 三件事：
#   1. 把当前仓库 master 强推到 Gitee 同名仓库（镜像语义，本地分支即权威）；
#   2. 在 Gitee 建同名 release/tag（已存在则复用）；
#   3. 上传产物到该 release 的附件（跳过 Gitee 自动生成的 source zip/tar.gz）。
#
# 安全：token 只出现在 curl 参数与 remote URL 中，绝不 echo；CI 会把它标为 secret。
set -euo pipefail

TAG="${1:?用法: publish-gitee.sh <tag> <artifacts-dir>}"
ARTIFACTS="${2:?用法: publish-gitee.sh <tag> <artifacts-dir>}"
OWNER="gqxx408"
REPO="drafftink-homework"
API="https://gitee.com/api/v5/repos/${OWNER}/${REPO}"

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

# 2) 找或建 release。Gitee 的 tag 若不存在，创建 release 时会自动建。
echo "→ 查询 Gitee release: ${TAG}"
EXISTING="$(curl -sS --max-time 30 "${API}/releases/tags/${TAG}?access_token=${GITEE_TOKEN}")"
RELEASE_ID="$(printf '%s' "$EXISTING" | python3 -c 'import sys,json; print(json.load(sys.stdin).get("id",""))' 2>/dev/null || true)"

if [ -z "$RELEASE_ID" ]; then
  echo "→ 创建 Gitee release: ${TAG}"
  BODY="$(python3 -c 'import json,sys; print(json.dumps({"access_token":sys.argv[1],"tag_name":sys.argv[2],"name":sys.argv[2],"body":"CI 自动镜像自 GitHub Release。","target_commitish":"master","prerelease":False}))' "$GITEE_TOKEN" "$TAG")"
  CREATED="$(curl -sS --max-time 30 -X POST -H 'Content-Type: application/json' -d "$BODY" "${API}/releases")"
  RELEASE_ID="$(printf '%s' "$CREATED" | python3 -c 'import sys,json; d=json.load(sys.stdin); print(d.get("id",""))' 2>/dev/null || true)"
fi

if [ -z "$RELEASE_ID" ]; then
  echo "Gitee release 创建/查询失败，跳过附件上传" >&2
  exit 0
fi

# 3) 上传产物附件（multipart 字段 file；token 走 form，不进 URL，避免日志泄漏）。
#    只传安装包/校验文件，跳过 Gitee 自动生成的源码归档。
count=0
while IFS= read -r -d '' f; do
  base="$(basename "$f")"
  echo "→ 上传附件: ${base}"
  curl -sS --max-time 300 -X POST \
    -F "access_token=${GITEE_TOKEN}" \
    -F "file=@${f}" \
    "${API}/releases/${RELEASE_ID}/attach_files" >/dev/null || echo "  上传失败（继续）: ${base}" >&2
  count=$((count + 1))
  # Gitee 对 release 附件有数量/频率限制，间隔 1s 降低被限流概率
  sleep 1
done < <(find "$ARTIFACTS" -type f \
  \( -iname '*.msi' -o -iname '*.exe' -o -iname '*.deb' -o -iname '*.rpm' \
     -o -iname '*.AppImage' -o -iname '*.dmg' -o -iname '*.apk' -o -iname 'SHA256SUMS.txt' \) \
  -print0)

echo "完成：已上传 ${count} 个附件到 Gitee release ${TAG}"
