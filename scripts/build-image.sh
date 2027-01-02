#!/usr/bin/env bash
# 本地构建 drafftink-sharing 容器镜像。
# Dockerfile 的 path 依赖需要位于构建上下文：
#   .ci-contracts/ -> /drafftink-contracts
#   .ci-id/        -> /drafftink-id（item-api 依赖 ../drafftink-id/client）
# 本脚本负责暂存与清理。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONTRACTS_SRC="${CONTRACTS_SRC:-$ROOT/../drafftink-contracts}"
ID_SRC="${ID_SRC:-$ROOT/../drafftink-id}"
STAGE_CONTRACTS="$ROOT/.ci-contracts"
STAGE_ID="$ROOT/.ci-id"
IMAGE_TAG="${IMAGE_TAG:-drafftink-sharing:local}"

if [ ! -f "$CONTRACTS_SRC/Cargo.toml" ]; then
  echo "[ERROR] 找不到契约仓库：$CONTRACTS_SRC（可用 CONTRACTS_SRC 指定）" >&2
  exit 1
fi
if [ ! -f "$ID_SRC/client/Cargo.toml" ]; then
  echo "[ERROR] 找不到身份仓库：$ID_SRC（可用 ID_SRC 指定）" >&2
  exit 1
fi

# 优先 podman（本机可用），否则 docker。
if command -v podman >/dev/null 2>&1; then
  ENGINE=podman
elif command -v docker >/dev/null 2>&1; then
  ENGINE=docker
else
  echo "[ERROR] 未找到 podman 或 docker" >&2
  exit 1
fi

cleanup() { rm -rf "$STAGE_CONTRACTS" "$STAGE_ID"; }
trap cleanup EXIT

rm -rf "$STAGE_CONTRACTS" "$STAGE_ID"
mkdir -p "$STAGE_CONTRACTS" "$STAGE_ID"
cp -a "$CONTRACTS_SRC/." "$STAGE_CONTRACTS/"
cp -a "$ID_SRC/." "$STAGE_ID/"

echo "[INFO] 使用 $ENGINE 构建镜像 $IMAGE_TAG（上下文：$ROOT）"
"$ENGINE" build -f "$ROOT/Dockerfile" -t "$IMAGE_TAG" "$ROOT"
echo "[OK] 镜像已构建：$IMAGE_TAG"
