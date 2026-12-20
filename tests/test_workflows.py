"""First-wave desktop workflow regressions, all offline."""
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path
from string import Formatter
from unittest.mock import Mock, patch

from app.core import i18n
from app.core.batch import BatchJobDB, BatchJobRunner
from app.core.extensions.runtime import ExtensionRuntime
from app.core.glossary_db import DEFAULT_GROUP, GlossaryDB
from app.core.history_db import HistoryDB, SCHEMA
from app.core.models import TranslateChunk
from app.core.parsers.base import TranslationUnit
from app.core.parsers.image_batch_parser import ImageBatchParser, export_review, read_review
from app.core.proxy_server import _upstream_message
from app.core.updater import Updater
from app.system.hotkeys import _describe_error
from app.ui.main_window import MainWindow
from app.ui.translate_page import TranslatePage


class WorkflowTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_review_round_trip_and_apply(self):
        units = ImageBatchParser().parse([self.root / "page10.png", self.root / "page2.png"])
        units[0].translated_text = '=1,2\n"中文"'
        units[0].status = "done"
        units[1].status = "failed"
        units[1].error_msg = "failed"
        db = BatchJobDB(self.root / "jobs")
        self.addCleanup(db.close)
        job = db.create_job(title="images", files=[], parser_id="image_batch")
        db.add_units(job, units)
        for suffix in ("csv", "json"):
            path = export_review(self.root / ("review." + suffix), units[::-1], job)
            self.assertEqual(read_review(path, units, job), {})
            raw = path.read_text("utf-8-sig")
            self.assertLess(raw.index("page2"), raw.index("page10"))
            if suffix == "csv":
                self.assertIn("'=1", raw)
            with self.assertRaises(ValueError):
                read_review(path, units, "another")
        rows = json.loads(raw)
        rows[1]["translation"] = "fixed"
        path.write_text(json.dumps(rows[::-1]), encoding="utf-8")
        changes = read_review(path, units, job)
        self.assertEqual(changes, {1: "fixed"})
        db.apply_review(job, changes)
        self.assertEqual(db.counts(job)["done"], 2)
        self.assertEqual(db.unit(job, 1).error_msg, "")
        self.assertEqual(db.unit(job, 0).translated_text, units[0].translated_text)
        db.update_unit(job, 1, translated_text="newer")
        with self.assertRaises(ValueError):
            read_review(path, db.units(job), job)
        for bad in (rows[:1], rows[:1] * 2, [rows[0], dict(rows[1], image="wrong")],
                    [rows[0], dict(rows[1], translation=None)]):
            path.write_text(json.dumps(bad), encoding="utf-8")
            with self.assertRaises(ValueError):
                read_review(path, units, job)

    def test_retry_does_not_drain_pending_or_failed(self):
        db = BatchJobDB(self.root / "batch")
        self.addCleanup(db.close)
        job = db.create_job(title="test", parser_id="markdown", files=[])
        db.add_units(job, [
            TranslationUnit(0, status="failed", error_msg="unrelated"),
            TranslationUnit(1, status="done", warn="missing", source_text="hi {user}",
                            meta={"protected": "hi ⟦P0⟧", "mapping": {"⟦P0⟧": "{user}"}}),
            TranslationUnit(2, status="pending"),
        ])
        runner = BatchJobRunner(db)
        with patch("app.core.batch.job_runner.get_pipeline") as pipeline:
            execute = pipeline.return_value.execute_stream
            execute.return_value = [TranslateChunk(delta="⟦P0⟧⟦P0⟧")]
            runner._process_job(job, {1})
            self.assertTrue(db.unit(job, 1).warn)
            request = execute.call_args.args[0]
            self.assertFalse(request.use_cache)
            self.assertIn("仅出现一次", request.instruction)
            self.assertEqual(request.text, "hi ⟦P0⟧")
            execute.return_value = [TranslateChunk(delta="你好 ⟦P0⟧")]
            runner._process_job(job, {1})
            self.assertEqual(execute.call_count, 2)
        self.assertFalse(db.unit(job, 1).warn)
        self.assertEqual(db.unit(job, 1).translated_text, "你好 {user}")
        self.assertEqual(db.unit(job, 0).error_msg, "unrelated")
        self.assertEqual(db.unit(job, 2).status, "pending")

    def test_terms_explicit_overrides_and_disabled_groups(self):
        db = GlossaryDB(self.root / "terms")
        self.addCleanup(db.close)
        db.import_lines(["study=学习", "studies=研究"])
        self.assertFalse(db.match_pairs("studied"))
        db.import_lines(["study=学习", "box=箱", "stop=停", "API=接口"],
                        forms=["plural", "past"])
        self.assertEqual(db.get("studies"), "研究")
        self.assertEqual(db.get("studied"), "学习")
        self.assertEqual(db.get("boxes"), "箱")
        self.assertEqual(db.get("stopped"), "停")
        self.assertIsNone(db.get("APIed"))
        db.upsert("BOX", "拳击", "sports")
        self.assertEqual(set(db.conflicts("Box")), {"box"})
        self.assertFalse(db.conflicts("boxer"))
        db.set_group_enabled("sports", False)
        self.assertFalse(db.conflicts())
        db.set_group_enabled(DEFAULT_GROUP, False)
        self.assertFalse(db.match_pairs("box"))

    def test_migrate_history_and_find_source(self):
        path = self.root / "history"
        old = sqlite3.connect(path)
        old.executescript(SCHEMA)
        old.execute("INSERT INTO history(ts, source_text) VALUES ('2026', 'old')")
        old.commit()
        old.close()
        db = HistoryDB(path)
        self.addCleanup(db.close)
        self.assertEqual(db.get(1).source_process, "")
        db.add(kind="text", source_text="x", result_text="y", source_process="editor.exe")
        self.assertEqual(db.count("editor"), 1)
        self.assertEqual(db.search("editor")[0].source_text, "x")

    def test_source_opt_in_only(self):
        window, page = Mock(), Mock()
        page.watch_button.isChecked.return_value = True
        with (patch("app.ui.main_window.capture_selected_text", return_value="sample"),
              patch("app.ui.main_window.is_blocked", return_value=False),
              patch("app.ui.main_window.foreground_process_name", return_value="app.exe") as popup,
              patch("app.ui.translate_page.foreground_process_name", return_value="clip.exe") as clip,
              patch("app.ui.main_window.settings.get") as get):
            get.return_value = False
            TranslatePage._on_clipboard_changed(page)
            MainWindow.trigger_selection_popup(window)
            popup.assert_not_called()
            clip.assert_not_called()
            get.return_value = True
            TranslatePage._on_clipboard_changed(page)
            MainWindow.trigger_selection_popup(window)
            self.assertEqual(page._clip_process, "clip.exe")
            window.popup.show_for.assert_called_with("sample", source_process="app.exe")

    def test_locale_keys_and_fields(self):
        def fields(lang):
            return {k: sorted(name for _, name, _, _ in Formatter().parse(v) if name)
                    for k, v in i18n._load_file(lang).items()}
        self.assertEqual(fields("zh_CN"), fields("zh_TW"))
        self.assertEqual(fields("zh_CN"), fields("en_US"))

    def test_localized_errors(self):
        self.addCleanup(i18n.load, i18n.current())
        i18n.load("en_US")
        self.assertIn("in use", _describe_error("Ctrl+T", 1409))
        self.assertIn("rate limit", Updater._rate_limit_message())
        self.assertEqual(_upstream_message(b'{"error":"busy"}', 503), "Upstream returned HTTP 503: busy")
        runtime = Mock()
        runtime.client.return_value.ping.return_value = {"deps": {"ocr": False, "other": True}}
        ok, message = ExtensionRuntime.ping(runtime, "ocr")
        self.assertFalse(ok)
        self.assertIn("Missing dependencies: ocr", message)
        i18n.load("zh_TW")
        self.assertIn("快速鍵", _describe_error("Ctrl+T", 1409))
