#!/usr/bin/env bash
# 构建 hub-api 的 Podman 镜像（release）。
#
# 为什么不能直接 `podman build .`：
#   根 Cargo.toml 把 drafftink-contracts 声明为工作区外的 path 依赖
#   （path = "../drafftink-contracts"），而它的 target/ 有 200MB、.git/ 有 47MB，
#   源码只有 68KB。本脚本把源码精简到临时目录，作为命名构建上下文传给镜像。
#
# 用法（仓库根或任意目录均可）：
#   bash scripts/build-hub-api-image.sh
#   IMAGE_TAG=drafftink-hub-api:dev bash scripts/build-hub-api-image.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONTRACTS="$(cd "$ROOT/.." && pwd)/drafftink-contracts"
IMAGE_TAG="${IMAGE_TAG:-drafftink-hub-api:local}"

if [ ! -f "$CONTRACTS/Cargo.toml" ]; then
  echo "找不到工作区外依赖：$CONTRACTS/Cargo.toml" >&2
  echo "hub-api 通过 homework-ports 间接依赖 drafftink-contracts，必须与本仓库同级。" >&2
  exit 1
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/contracts/src"
cp "$CONTRACTS/Cargo.toml" "$CONTRACTS/Cargo.lock" "$TMP/contracts/"
cp -R "$CONTRACTS/src/." "$TMP/contracts/src/"

echo "构建镜像 $IMAGE_TAG（release）…"
podman build \
  --build-context "contracts=$TMP/contracts" \
  -f "$ROOT/Dockerfile.hub-api" \
  -t "$IMAGE_TAG" \
  "$ROOT"

echo "完成：$IMAGE_TAG"
podman images "$IMAGE_TAG" --format '{{.Repository}}:{{.Tag}} {{.Size}}'
