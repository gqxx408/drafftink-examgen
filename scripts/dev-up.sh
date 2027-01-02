#!/usr/bin/env bash
# 一键启动本地开发环境（podman）。
#
# podman 的 compose 兼容层不支持 BuildKit additional_contexts，因此先用 podman build
# 原生 --build-context 构建三个镜像，再用 podman compose up 编排容器。
# Docker Compose 用户也可直接用 `docker compose up -d --build`。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if ! command -v podman >/dev/null 2>&1; then
  echo "[ERROR] 未找到 podman；请先安装并启动 podman machine。" >&2
  exit 1
fi

# 若 podman machine 未运行则启动（Windows/macOS）。
if podman machine list --format '{{.Name}}' 2>/dev/null | grep -q .; then
  if ! podman info >/dev/null 2>&1; then
    echo "[INFO] 启动 podman machine…"
    podman machine start
  fi
fi

echo "[1/4] 构建 drafftink-id 镜像…"
podman build \
  --build-context idcontext="$ROOT/../drafftink-id" \
  --build-context contractscontext="$ROOT/../drafftink-contracts" \
  -f deploy/id.Dockerfile -t localhost/drafftink-examgen-id:local .

echo "[2/4] 构建 item-api 镜像…"
podman build \
  --build-context contractscontext="$ROOT/../drafftink-contracts" \
  --build-context idcontext="$ROOT/../drafftink-id" \
  -f deploy/api.Dockerfile -t localhost/drafftink-examgen-api:local .

echo "[3/4] 构建 Web 控制台镜像…"
podman build \
  -f deploy/web.Dockerfile -t localhost/drafftink-examgen-web:local .

echo "[4/4] 启动编排…"
podman compose up -d

port="${WEB_PORT:-8088}"
echo "[OK] 控制台 http://127.0.0.1:${port}"
