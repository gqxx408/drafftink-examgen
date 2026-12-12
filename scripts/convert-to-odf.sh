#!/usr/bin/env bash
# 存量私有格式文档批量转 ODF（设计 §8.4）。
# 用法：SOFFICE_BIN="/c/Program Files/LibreOffice/program/soffice.exe" \
#       ./scripts/convert-to-odf.sh <输入目录> <输出目录>
# 转换后生成 SHA256SUMS，作为可审计证据随归档入库。
#
# 重要边界（2026-12-09 实测）：LibreOffice 重存 ODT 时会丢弃本产品写入的
# MathML 公式（内联与 ODF 公式对象两种写法均实测丢失）。因此本脚本只处理
# doc/docx/rtf 等私有格式，不处理 .odt；产品自己导出的 ODT 直接归档，
# 用 verify_odf.py --require-math 验收，绝不经过 LibreOffice 重存。
set -euo pipefail

INPUT_DIR="${1:?用法: convert-to-odf.sh <输入目录> <输出目录>}"
OUTPUT_DIR="${2:?用法: convert-to-odf.sh <输入目录> <输出目录>}"
SOFFICE="${SOFFICE_BIN:-soffice}"

if [[ ! -d "$INPUT_DIR" ]]; then
  echo "输入目录不存在: $INPUT_DIR" >&2
  exit 2
fi
mkdir -p "$OUTPUT_DIR"

shopt -s nullglob
files=("$INPUT_DIR"/*.doc "$INPUT_DIR"/*.docx "$INPUT_DIR"/*.rtf)
if (( ${#files[@]} == 0 )); then
  echo "输入目录没有待转换文档: $INPUT_DIR"
  exit 0
fi

"$SOFFICE" --headless --convert-to odt --outdir "$OUTPUT_DIR" "${files[@]}"

(
  cd "$OUTPUT_DIR"
  # 不用 xargs：Windows Git Bash 环境变量过大时 xargs -0 会报 "environment is too large for exec"。
  : > SHA256SUMS
  printf '%s\n' *.odt | LC_ALL=C sort | while IFS= read -r file; do
    if [ -f "$file" ]; then
      sha256sum "$file" >> SHA256SUMS
    fi
  done
)

echo "已转换 ${#files[@]} 个文件 -> $OUTPUT_DIR"
