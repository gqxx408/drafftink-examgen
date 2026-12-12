"""verify_odf.py 的自测：构造最小 ODT，验证正文/MathML/哈希清单口径。
运行：python -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import hashlib
import tempfile
import unittest
import zipfile
from pathlib import Path

from verify_odf import verify_odt, verify_sums

MIME = b"application/vnd.oasis.opendocument.text"
CONTENT = """<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:math="http://www.w3.org/1998/Math/MathML" office:version="1.3">
 <office:body><office:text>
 <text:p>题干 $\\frac{a}{b}$</text:p>
 <text:p><math:math><mfrac><mi>a</mi><mi>b</mi></mfrac></math:math></text:p>
 </office:text></office:body></office:document-content>"""


def make_odt(path: Path, *, mimetype_first: bool = True, stored: bool = True) -> Path:
    with zipfile.ZipFile(path, "w") as archive:
        info = zipfile.ZipInfo("mimetype")
        info.compress_type = zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED
        if mimetype_first:
            archive.writestr(info, MIME)
            archive.writestr("content.xml", CONTENT)
        else:
            archive.writestr("content.xml", CONTENT)
            archive.writestr(info, MIME)
    return path


class VerifyOdfTests(unittest.TestCase):
    def test_valid_archive_has_text_and_mathml(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = make_odt(Path(directory) / "paper.odt")
            report = verify_odt(path, require_math=True)
            self.assertTrue(report["ok"], report["errors"])
            self.assertGreater(report["textChars"], 0)
            self.assertEqual(report["mathCount"], 1)

    def test_mimetype_violations_are_reported(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = make_odt(Path(directory) / "paper.odt", mimetype_first=False, stored=False)
            report = verify_odt(path, require_math=True)
            self.assertFalse(report["ok"])
            self.assertIn("mimetype 不是 ZIP 第一个条目", report["errors"])
            self.assertIn("mimetype 必须未压缩 (STORED)", report["errors"])

    def test_sha256_manifest_is_checked(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = make_odt(root / "paper.odt")
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            (root / "SHA256SUMS").write_text(f"{digest}  paper.odt\n", encoding="utf-8")
            self.assertTrue(verify_sums(root)["ok"])
            (root / "SHA256SUMS").write_text(f'{"0" * 64}  paper.odt\n', encoding="utf-8")
            self.assertFalse(verify_sums(root)["ok"])


if __name__ == "__main__":
    unittest.main()
