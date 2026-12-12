#!/usr/bin/env python3
"""ODF 归档可读性验收脚本（设计 §8.1 / §13）。

检查项：
1. mimetype 是 ZIP 第一个条目且未压缩；
2. content.xml 可被 XML 解析器读取，根节点是 office:document-content；
3. 可提取正文文本与 MathML 公式节点（公式以 MathML 保存，脱离编辑器可解析）；
4. 可选校验目录内 SHA256SUMS 与文件实际哈希一致。

用法：python3 scripts/verify_odf.py [--require-math] [--dir DIR] FILE.odt...
输出 JSON 报告；任一文件失败返回退出码 1。

注意（2026-12-09 实测）：LibreOffice 重存 ODT 会丢弃本产品写入的 MathML。
--require-math 用于直接验收产品导出的 ODT；经 LibreOffice 转换得到的 ODT
只校验正文与结构，不要对其使用 --require-math。
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import zipfile
from pathlib import Path
from xml.etree import ElementTree as ET

MIME = b"application/vnd.oasis.opendocument.text"
OFFICE = "{urn:oasis:names:tc:opendocument:xmlns:office:1.0}"
TEXT = "{urn:oasis:names:tc:opendocument:xmlns:text:1.0}"
MATH = "{http://www.w3.org/1998/Math/MathML}"


def verify_odt(path: Path, require_math: bool = False) -> dict:
    errors: list[str] = []
    text_chars = 0
    math_count = 0
    try:
        with zipfile.ZipFile(path) as archive:
            infos = archive.infolist()
            if not infos or infos[0].filename != "mimetype":
                errors.append("mimetype 不是 ZIP 第一个条目")
            mime_info = next((info for info in infos if info.filename == "mimetype"), None)
            if mime_info is None:
                errors.append("缺少 mimetype 条目")
            elif mime_info.compress_type != zipfile.ZIP_STORED:
                errors.append("mimetype 必须未压缩 (STORED)")
            if archive.read("mimetype") != MIME:
                errors.append("mimetype 内容不是 ODF Text")
            root = ET.fromstring(archive.read("content.xml"))
            if root.tag != OFFICE + "document-content":
                errors.append("content.xml 根节点不是 office:document-content")
            for paragraph in root.iter(TEXT + "p"):
                text_chars += len("".join(paragraph.itertext()))
            math_count = sum(1 for _ in root.iter(MATH + "math"))
            if require_math and math_count == 0:
                errors.append("未找到 MathML 公式节点")
            if text_chars == 0:
                errors.append("正文为空")
    except (OSError, zipfile.BadZipFile, KeyError, ET.ParseError) as exc:
        errors.append(f"归档解析失败: {type(exc).__name__}")

    return {
        "file": str(path),
        "ok": not errors,
        "textChars": text_chars,
        "mathCount": math_count,
        "errors": errors,
    }


def verify_sums(directory: Path) -> dict:
    manifest = directory / "SHA256SUMS"
    if not manifest.exists():
        return {"ok": True, "skipped": True, "reason": "无 SHA256SUMS"}
    errors: list[str] = []
    checked = 0
    for line in manifest.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        parts = line.split(maxsplit=1)
        if len(parts) != 2:
            errors.append(f"清单格式错误: {line}")
            continue
        expected, name = parts[0], parts[1].lstrip("*").strip()
        # GNU sha256sum 在二进制模式输出 "hash *file"，兼容两种分隔符。
        if not name or name in (".", ".."):
            errors.append(f"清单文件名无效: {line}")
            continue
        target = directory / name
        if not target.is_file():
            errors.append(f"清单中的文件缺失: {name}")
            continue
        actual = hashlib.sha256(target.read_bytes()).hexdigest()
        checked += 1
        if actual != expected:
            errors.append(f"哈希不匹配: {name}")
    return {"ok": not errors, "checked": checked, "errors": errors}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="+", type=Path, help="待验收的 .odt 文件")
    parser.add_argument("--require-math", action="store_true", help="必须含 MathML 公式")
    parser.add_argument("--dir", type=Path, help="同时校验该目录的 SHA256SUMS")
    args = parser.parse_args()

    report = {
        "files": [verify_odt(path, args.require_math) for path in args.files],
        "sums": verify_sums(args.dir) if args.dir else {"ok": True, "skipped": True},
    }
    report["ok"] = (
        all(item["ok"] for item in report["files"]) and report["sums"]["ok"]
    )
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
