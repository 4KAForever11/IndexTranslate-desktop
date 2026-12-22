import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import Mock

import httpx

from app.core.config import DEFAULT_MODEL, LONG_MODEL, input_limit
from app.core.engines.index_translate import IndexTranslateEngine
from app.core.http_client import iter_sse_text
from app.core.long_text import DOCUMENT_CHARS, MAX_OUTPUT, output_budget, prepare_long_payload
from app.core.models import EngineError, TranslateRequest
from app.core.parsers import STATUS_SKIPPED, parser_for
from app.core.parsers.markdown_parser import _split_text
from app.core.parsers.pdf_parser import needs_pdf_update, translation_text
from app.core.pipeline import TranslationPipeline
from app.core.proxy_server import ProxyServer
from app.core.proxy_utils import extract_stream_text


class LongModelTests(unittest.TestCase):
    def test_dynamic_budget(self):
        self.assertEqual(input_limit(DEFAULT_MODEL), 12000)
        self.assertEqual(input_limit(LONG_MODEL), 96000)
        engine = IndexTranslateEngine()
        req = TranslateRequest(text="x" * 96000, model=LONG_MODEL)
        self.assertEqual(engine._content(req, [])[1], MAX_OUTPUT)
        req.text += "x"
        with self.assertRaises(EngineError):
            engine._content(req, [])
        self.assertLess(output_budget("文" * 96000), MAX_OUTPUT)
        with self.assertRaises(EngineError):
            output_budget("文" * 96000, MAX_OUTPUT)

    def test_no_image_or_short_fallback(self):
        req = TranslateRequest(image_b64="abc", model=LONG_MODEL)
        with self.assertRaises(EngineError):
            IndexTranslateEngine()._content(req, [])
        pipeline = TranslationPipeline(fallback_chain=[("index_translate", DEFAULT_MODEL)])
        with self.assertRaises(EngineError):
            list(pipeline.execute_stream(req, threading.Event()))
        req.image_b64 = None
        self.assertEqual([m for _, m in pipeline._candidates(req)], [LONG_MODEL])

    def test_proxy_budget(self):
        body = dict(model=LONG_MODEL, messages=[dict(role="user", content="a" * 24000)])
        prepare_long_payload(body)
        self.assertGreater(body["max_tokens"], 4096)
        body["max_tokens"] = 65536
        prepare_long_payload(body)
        self.assertEqual(body["max_tokens"], 65536)
        body["max_tokens"] = MAX_OUTPUT + 1
        with self.assertRaises(EngineError):
            prepare_long_payload(body)

    def test_proxy_models_and_image_rejection(self):
        proxy = ProxyServer(port=0, api_base="http://127.0.0.1:1/v1", policy={"cache_enabled": False})
        proxy.start()
        self.addCleanup(proxy.stop)
        with httpx.Client(trust_env=False) as client:
            models = client.get(proxy.url + "/models").json()["data"]
            self.assertIn(LONG_MODEL, [m["id"] for m in models])
            messages = [dict(role="user", content=[dict(type="image_url", image_url={})])]
            response = client.post(proxy.url + "/chat/completions", json=dict(model=LONG_MODEL, messages=messages))
            self.assertEqual(response.status_code, 400)

    def test_truncated_stream(self):
        first = "data: " + json.dumps(dict(choices=[dict(delta=dict(content="hello"))]))
        last = "data: " + json.dumps(dict(choices=[dict(finish_reason="length")]))
        for lines in ([first], [first, last, "data: [DONE]"]):
            with self.assertRaises(EngineError):
                list(iter_sse_text(iter(lines), threading.Event(), require_end=True))
            self.assertEqual(extract_stream_text("\n".join(lines).encode(), require_end=True), "")
        stream = iter([first, "data: [DONE]"])
        self.assertEqual(list(iter_sse_text(stream, threading.Event(), require_end=True)), ["hello"])


class LongDocumentTests(unittest.TestCase):
    def test_pdf_protocol_under_gbk(self):
        script = Path(__file__).resolve().parents[1] / "extensions_src/ext-pdf-bilingual/main.py"
        method = "中文路径：⼦𠮷.pdf"
        messages = [json.dumps({"id": i, "method": method}, ensure_ascii=escaped)
                    for i, escaped in enumerate((False, True))]
        result = subprocess.run(
            [sys.executable, str(script)], input=("\n".join(messages) + "\n").encode(),
            env=dict(os.environ, PYTHONIOENCODING="gbk", PYTHONUTF8="0"),
            capture_output=True, timeout=30, check=True,
        )
        replies = [json.loads(line) for line in result.stdout.decode("utf-8").splitlines()]
        self.assertEqual([r["error"] for r in replies], ["未知方法：" + method] * 2)

    def test_pdf_normalize_only_radicals(self):
        self.assertEqual(translation_text("⼦⼭ x² ① Ａ"), "子山 x² ① Ａ")

    def test_pdf_extension_update(self):
        runtime = Mock()
        for version, old in (("1.1.0", True), ("1.1.1", False), ("1.2.0", False)):
            runtime.get.return_value.manifest.version = version
            self.assertEqual(needs_pdf_update(runtime), old)
        runtime.get.return_value = None
        self.assertFalse(needs_pdf_update(runtime))

    def test_markdown_sections_and_fences(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "long.md"
            path.write_text("a" * 9000 + "\n\n" + "b" * 9000 + "\n\n# Section\n\nBody\n\n~~~\ncode\n~~~",
                            encoding="utf-8")
            parser = parser_for(path)
            long = parser.parse([path], model=LONG_MODEL)
            self.assertLess(len(long), len(parser.parse([path])))
            self.assertEqual(len(long[0].source_text), 18002)
            self.assertTrue(long[1].source_text.startswith("# Section"))
            self.assertEqual(long[-1].status, STATUS_SKIPPED)

    def test_lossless_split(self):
        text = "正文。" * 17000 + "x" * 50000
        parts = _split_text(text, DOCUMENT_CHARS)
        self.assertTrue(all(0 < len(x) <= DOCUMENT_CHARS for x in parts))
        self.assertEqual("".join(parts), text)

    @staticmethod
    def client(*texts):
        client = Mock()
        client.call.return_value = {"pages": [
            {"index": i, "blocks": [{"text": text}]} for i, text in enumerate(texts)
        ]}
        return client

    def test_pdf_page_groups(self):
        parser = parser_for("test.pdf")
        client = self.client("x"*8000, "", "y"*3900, "z"*11000)
        units = parser.parse(["test.pdf"], client=client, model=LONG_MODEL)
        self.assertEqual(len(units), 2)
        self.assertEqual(units[0].meta["last"], 3)
        self.assertEqual(units[0].meta["empty_pages"], [2])
        self.assertEqual(units[1].meta["first"], 4)
        self.assertTrue(all(len(u.source_text) <= 12000 for u in units))
        self.assertGreater(len(parser.parse(["test.pdf"], client=client, model=DEFAULT_MODEL)), 2)
        with self.assertRaises(ValueError):
            parser.export([], units, "never.pdf")

    def test_pdf_hard_limit(self):
        parser = parser_for("test.pdf")
        for size in (11999, 12000, 12001, 48000):
            text = "字" * size
            units = parser.parse(["test.pdf"], client=self.client(text), model=LONG_MODEL)
            self.assertEqual(len(units), (size + 11999) // 12000)
            self.assertEqual("".join(u.source_text for u in units), text)
            self.assertTrue(all(len(u.source_text) <= 12000 for u in units))

    def test_pdf_without_text(self):
        parser = parser_for("test.pdf")
        with self.assertRaisesRegex(ValueError, "OCR"):
            parser.parse(["test.pdf"], client=self.client(" "))
        with self.assertRaisesRegex(ValueError, "扩展"):
            parser.parse(["test.pdf"])
