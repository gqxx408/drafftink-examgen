#!/usr/bin/env bash
# drafftink-sharing macOS 启动脚本
# 从同目录 env 文件加载环境变量（可选），再启动服务端。
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
if [ -f "$HERE/env" ]; then
  set -a
  # shellcheck disable=SC1091
  . "$HERE/env"
  set +a
fi

if [ -z "${SHARING_L3_KEY_B64:-}" ]; then
  echo "[ERROR] 缺少 SHARING_L3_KEY_B64（32 字节 base64），服务端拒绝启动。" >&2
  exit 1
fi

exec "$HERE/item-api" "$@"
