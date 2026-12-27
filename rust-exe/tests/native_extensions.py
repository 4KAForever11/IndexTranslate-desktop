"""Optional independent reader check. Run from rust-exe with PyMuPDF installed."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

import pymupdf

exe = Path("target/debug/index-native.exe").resolve()
with tempfile.TemporaryDirectory(dir="build") as scratch:
    root = Path(scratch).resolve()
    env = dict(os.environ, INDEX_TRANSLATE_FIXTURES=str(root))
    subprocess.run(["cargo", "test", "--locked", "-p", "index-native", "bilingual_roundtrip"],
                   check=True, env=env)
    with pymupdf.open(root / "translated-true.pdf") as document:
        assert len(document) > 1
        page = document[0]
        assert "中文测试" in page.get_text() and "Hello Windows" in page.get_text()
        assert page.get_pixmap().samples.count(255) < page.rect.width * page.rect.height * 3
    with pymupdf.open() as source:
        page = source.new_page()
        page.insert_text((48, 80), "Hello Windows 2026", fontsize=32)
        page.insert_text((48, 140), "中文测试", fontname="china-s", fontsize=32)
        page.get_pixmap().save(root / "测试.png")
        source.new_page().insert_text((40, 60), "Second page")
        source.save(root / "测试.pdf")
    def worker(kind, name):
        reply = root / f"{kind}.json"
        subprocess.run([exe, "--worker-v1", kind, root / name, reply, "fixture"],
                       check=True, timeout=30)
        data = json.loads(reply.read_text(encoding="utf8"))
        assert data["version"] == 1 and data["id"] == "fixture"
        return data["result"]
    assert "error" in worker("pdf", "测试.png")
    pages = worker("pdf", "测试.pdf")["text"].split("\f")
    assert "中文测试" in pages[0] and "Second page" in pages[1]
    text = worker("ocr", "测试.png")["text"]
    assert "Hello Windows" in text and "中文测试" in text
    print("PDF and OCR worker checks passed")
