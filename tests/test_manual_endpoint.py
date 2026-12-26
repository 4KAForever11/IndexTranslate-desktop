import json
import os
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest.mock import patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt6.QtWidgets import QApplication

from app.core.config import DEFAULTS, settings
from app.core.glossary_db import GlossaryDB
from app.core.history_db import HistoryDB
from app.core.pipeline import TranslationPipeline
from app.core.proxy_manager import ProxyManager
from app.ui.settings_page import SettingsPage
from app.ui.translate_page import TranslatePage


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.calls.append((self.path, self.headers.get("Authorization"), data))
        self.send_response(self.server.status)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"choices":[{"message":{"content":"Good morning"}}]}')


class ManualEndpointTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        server = self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.calls = []
        server.status = 200
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}/v1"
        config = dict(DEFAULTS, fallback_api_base=self.url, fallback_model="Index-Translate-9B",
                      fallback_api_key="test-key", draft_enabled=False, proxy_fallback=False,
                      api_base=self.url + "/wrong")
        self.enterContext(patch.object(settings, "_data", config))
        self.enterContext(patch.object(settings, "path", root / "settings.json"))
        self.pipeline = TranslationPipeline(fallback_chain=[("index_translate", "Index-Translate-2B")])
        self.pipeline.cache_enabled = False
        self.enterContext(patch("app.workers.translation_worker.get_pipeline", return_value=self.pipeline))
        self.history = HistoryDB(root / "history.db")
        terms = GlossaryDB(root / "terms.db")
        self.addCleanup(self.history.close)
        self.addCleanup(terms.close)
        self.page = TranslatePage(self.history, terms)
        self.addCleanup(self.page.deleteLater)

    def wait_for(self, done):
        end = time.monotonic() + 6
        while not done() and time.monotonic() < end:
            self.app.processEvents()
            time.sleep(0.01)
        self.assertTrue(done())

    def select_custom(self):
        combo = self.page.model_combo
        self.assertEqual(combo.count(), 5)
        combo.setCurrentIndex(4)
        self.page.reload_settings()
        self.assertEqual(combo.currentIndex(), 4)
        self.page.editor.setPlainText("Hello")
        self.page.start_translation()
        self.wait_for(lambda: not self.page.is_busy())

    def test_same_name_routes_to_selected_endpoint(self):
        self.select_custom()
        self.assertEqual(self.page.output.toPlainText(), "Good morning")
        self.assertEqual(self.history.search()[0].model, "Index-Translate-9B")
        (path, auth, payload), = self.server.calls
        self.assertEqual((path, auth), ("/v1/chat/completions", "Bearer test-key"))
        self.assertEqual(payload["model"], "Index-Translate-9B")
        self.assertNotIn("chat_template_kwargs", payload)
        settings.set("fallback_model", "")
        self.page.reload_settings()
        self.assertEqual(self.page.model_combo.count(), 4)

    def test_no_public_fallback_on_error(self):
        self.server.status = 429
        self.select_custom()
        self.assertEqual(len(self.server.calls), 1)
        self.assertFalse(self.history.search())

    def test_probe_uses_current_fields_without_history(self):
        panel = SettingsPage(ProxyManager())
        self.addCleanup(panel.deleteLater)
        panel.fallback_model_edit.setText("tencent/Hunyuan-MT-7B")
        panel.fallback_key_edit.clear()
        panel.fallback_test_button.click()
        self.wait_for(panel.fallback_test_button.isEnabled)
        self.assertIn("ms", panel.fallback_result.text())
        (path, auth, payload), = self.server.calls
        self.assertEqual(path, "/v1/chat/completions")
        self.assertIsNone(auth)
        self.assertEqual(payload["model"], "tencent/Hunyuan-MT-7B")
        self.assertFalse(self.history.search())
        self.server.status = 401
        panel.fallback_test_button.click()
        self.wait_for(panel.fallback_test_button.isEnabled)
        self.assertIn("401", panel.fallback_result.text())
