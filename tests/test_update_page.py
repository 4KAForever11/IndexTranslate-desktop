import os
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt6.QtWidgets import QApplication, QStackedWidget, QWidget
from qfluentwidgets import InfoBar
from app.core.config import DEFAULTS, settings
from app.ui.about_page import AboutPage


class UpdatePageTests(unittest.TestCase):
    app = QApplication.instance() or QApplication([])

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.enterContext(patch.object(settings, "path", Path(tmp.name) / "settings.json"))
        self.enterContext(patch.object(settings, "_data", dict(DEFAULTS)))
        self.host = QStackedWidget()
        self.host.addWidget(QWidget())
        self.page = AboutPage(self.host)
        self.host.addWidget(self.page)
        self.addCleanup(self.host.deleteLater)

    def test_manual_check_refreshes(self):
        with patch("app.ui.update_worker.UpdateCheckWorker") as worker:
            self.page.update_check_button.click()
            self.assertTrue(worker.call_args.kwargs["force"])

    def test_startup_refreshes_on_hidden_page_once(self):
        with patch("sys.frozen", True, create=True), patch.object(self.page, "_check_update") as check:
            self.page._auto_check_once()
            self.page._auto_check_once()
            check.assert_called_once_with(force=True)

    def test_disabled_auto_check(self):
        settings.set("update_check_on_start", False)
        with patch("sys.frozen", True, create=True), patch.object(self.page, "_check_update") as check:
            self.page._auto_check_once()
            check.assert_not_called()

    def test_status_stays_inline_without_overlay(self):
        self.host.setCurrentWidget(self.page)
        self.page._on_update_checked(SimpleNamespace(ok=True, available=False, message="latest"))
        self.assertEqual(self.page.update_state.text(), "latest")
        self.assertFalse(self.page.findChildren(InfoBar))
