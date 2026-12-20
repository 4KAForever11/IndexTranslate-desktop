import hashlib
import json
import tempfile
import unittest
from collections import deque
from pathlib import Path
from unittest.mock import Mock, patch

from app.core.extensions import preflight
from app.core.config import DEFAULTS
from app.core.extensions.catalog import CatalogEntry
from app.core.glossary_db import GlossaryDB
from app.core.proxy_throttle import ModelCooldowns, p95_ms
from app.core.sync.snapshot import conflict_summary
from app.core.sync.webdav_sync import SyncService
from app.core.updater import Updater, ReleaseInfo


class ResilienceTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_cooldown_expiry_and_nearest_rank(self):
        table = ModelCooldowns()
        with patch("app.core.proxy_throttle.time.monotonic") as now:
            now.return_value = 100
            table.block("url", "model")
            self.assertEqual(table.remaining("url", "model"), 30)
            self.assertEqual(table.remaining("url2", "model"), 0)
            now.return_value = 129.9
            self.assertEqual(table.remaining("url", "model"), 1)
            now.return_value = 130
            self.assertEqual(table.remaining("url", "model"), 0)
        self.assertEqual(p95_ms(deque(range(1, 21))), 19000)

    def test_same_version_release_manifest_and_cache(self):
        for host in ("github", "gitee"):
            updater = Updater(current_version="2.5.1", current_build_id=1, source=host)
            api = ReleaseInfo.from_json({"tag_name": "v2.5.1"})
            manifest = ReleaseInfo.from_manifest({"version": "2.5.1", "build_id": "2"})
            suffix = "_gitee" if host == "gitee" else ""
            with (patch("app.core.updater.time.time", return_value=123.9999),
                  patch.object(updater, "_cache_path", return_value=self.root / host),
                  patch.object(updater, "latest" + suffix, return_value=api) as fetch,
                  patch.object(updater, "manifest" + suffix, return_value=manifest)):
                status = updater.check(force=True)
                self.assertTrue(status.available)
                self.assertEqual(updater.check().release.build_id, 2)
                self.assertEqual(fetch.call_count, 1)
                updater.current_build_id = 2
                self.assertFalse(updater.check().available)
                self.assertEqual(fetch.call_count, 2)

    def test_new_gitee_version_uses_matching_manifest_assets(self):
        updater = Updater(current_version="2.5.1", current_build_id=9, source="gitee")
        api = ReleaseInfo.from_json({"tag_name": "v2.5.2", "assets": [
            {"name": "win64.zip", "browser_download_url": "old-url"},
        ]})
        manifest = ReleaseInfo.from_manifest({"version": "2.5.2", "build_id": 1, "assets": [
            {"name": "win64.zip", "url": "new-url", "sha256": "a" * 64, "size": 200},
        ]})
        with patch.object(updater, "manifest_gitee", return_value=manifest):
            release = updater._enrich_assets(api)
        self.assertTrue(updater._status(release).available)
        self.assertEqual(release.build_id, 1)
        self.assertEqual(release.folder_asset().url, "new-url")
        self.assertEqual(release.folder_asset().digest, "a" * 64)

    def test_version_precedes_build(self):
        updater = Updater(current_version="2.5.1", current_build_id=4)
        for version, build, expected in (("2.5.2", 0, True), ("2.4.9", 1000, False),
                                         ("2.5.1", None, False), ("2.5.1", "bad", False)):
            release = ReleaseInfo.from_manifest({"version": version, "build_id": build})
            self.assertEqual(updater._status(release).available, expected)

    def test_conflict_pauses_before_writes(self):
        db = GlossaryDB(self.root / "terms.db")
        self.addCleanup(db.close)
        settings = Mock()
        settings.values.return_value = {}
        settings.get.side_effect = lambda key, default: default
        service = SyncService(db, meta_path=self.root / "meta.db", db_path=db.path,
                              settings_store=settings, device="here")
        self.addCleanup(service.close)
        db.upsert("time", "时间")
        with patch("app.core.sync.snapshot._now", return_value=100):
            snapshot = service._snapshot()
        term = next(row for row in snapshot["records"] if row["kind"] == "glossary_term")
        term["updated_at"] = 111
        term["data"]["translation"] = "时刻"
        db.upsert("time", "计时")
        with (patch.object(service, "_client") as client,
              patch("app.core.sync.snapshot._now", return_value=110)):
            client.return_value.download.return_value = json.dumps(snapshot).encode()
            result = service.sync_now()
            self.assertFalse(result.ok)
            self.assertIn("time", result.conflicts)
            self.assertIn("1.0s", result.conflicts)
            self.assertFalse(service.sync_now(confirm=lambda _: False).ok)
            client.return_value.upload.assert_not_called()
            self.assertEqual(db.get("time"), "计时")
            self.assertTrue(service.sync_now(confirm=lambda _: True).ok)
            self.assertEqual(db.get("time"), "时刻")
            backup = GlossaryDB(self.root / "terms.db.bak")
            self.addCleanup(backup.close)
            self.assertEqual(backup.get("time"), "计时")

    def test_first_pull_keeps_remote_preferences_and_other_groups(self):
        db = GlossaryDB(self.root / "terms.db")
        self.addCleanup(db.close)
        db.upsert("test", "测试", "A")
        db.upsert("test", "试验", "B")
        settings = Mock()
        settings.values.return_value = {"target_lang": DEFAULTS["target_lang"]}
        settings.get.side_effect = lambda key, default: default
        service = SyncService(db, meta_path=self.root / "meta.db", db_path=db.path,
                              settings_store=settings, device="here")
        self.addCleanup(service.close)
        remote = {"version": 1, "records": [
            dict(kind="pref", key="target_lang", updated_at=100, data={"key": "target_lang", "value": "fr"}),
            dict(kind="glossary_term", key="a|test", updated_at=500, deleted=True, data={}),
        ]}
        with (patch.object(service, "_client") as client,
              patch("app.core.sync.snapshot._now", return_value=400)):
            client.return_value.download.return_value = json.dumps(remote).encode()
            self.assertTrue(service.pull().ok)
        settings.set.assert_any_call("target_lang", "fr")
        self.assertIsNone(db.get("test", "A"))
        self.assertEqual(db.get("test", "B"), "试验")

    def test_conflict_window_and_tombstones(self):
        row = dict(kind="pref", key="instruction", deleted=False, updated_at=123, data={"value": "private"})
        local = {"records": [row]}
        self.assertFalse(conflict_summary(local, local))
        self.assertFalse(conflict_summary(local, {"records": [dict(row, updated_at=184, data={})]}))
        report = conflict_summary(local, {"records": [dict(row, deleted=True, updated_at=124)]})
        self.assertIn("删除", report)
        self.assertNotIn("private", report)

    def test_mirror_independent_and_permission_probe(self):
        self.assertIn("可写", preflight.probe_directory(self.root))
        self.assertFalse(list(self.root.iterdir()))
        with patch.object(preflight.tempfile, "TemporaryDirectory", side_effect=PermissionError):
            self.assertIn("权限", preflight.probe_directory(self.root))
        source = "https://raw.githubusercontent.com/a/b/main/catalog.json"
        with patch.object(preflight, "_get", side_effect=[TimeoutError(), Mock(status_code=200, content=b"[]")]):
            results = preflight.probe_catalog(source, lambda: False)
        self.assertIn("TimeoutError", results[0])
        self.assertIn("jsdelivr", results[1])
        self.assertIn("目录可用", results[1])

    def test_package_verification_and_missing_dependencies(self):
        item = Mock()
        item.client.return_value.ping.return_value = {"deps": {"one": True, "two": False}}
        self.assertIn("two", preflight.probe_dependency(item))
        item.client.return_value.stop.assert_called_once()
        with patch.object(preflight, "new_client") as client:
            response = client.return_value.__enter__.return_value.stream.return_value.__enter__.return_value
            response.status_code = 200
            response.iter_bytes.return_value = [b"a", b"b"]
            for digest, expected in [(hashlib.sha256(b"ab").hexdigest(), "OK"), ("0" * 64, "校验失败")]:
                entry = CatalogEntry("id", "test", "1.0.0", "url", digest)
                self.assertIn(expected, preflight.verify_package(entry, lambda: False))
