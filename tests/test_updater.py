"""自动更新的选包 / 版本比较 / 安装形态判断（不联网）。"""

from __future__ import annotations

import hashlib
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

from app.core.updater import Asset, ReleaseInfo, UpdateError, Updater, is_newer, version_key
from app.ui import update_worker


def _release(assets: list[Asset]) -> ReleaseInfo:
    return ReleaseInfo(
        tag="v9.9.9",
        version="9.9.9",
        name="9.9.9",
        notes="",
        page_url="https://example.invalid",
        assets=assets,
    )


FOLDER = Asset(name="IndexTranslate-desktop-9.9.9-win64.zip", url="u1", size=10)
ONEFILE = Asset(name="IndexTranslate-desktop-9.9.9-win64-onefile.exe", url="u2", size=20)
ASR = Asset(name="ext-live-asr-1.2.0.zip", url="u3", size=30)


class VersionTests(unittest.TestCase):
    def test_version_key(self) -> None:
        self.assertEqual(version_key("v2.2.0"), (2, 2, 0))
        self.assertEqual(version_key("2.10.3"), (2, 10, 3))
        self.assertEqual(version_key("nonsense"), (0, 0, 0))

    def test_is_newer(self) -> None:
        self.assertTrue(is_newer("2.10.0", "2.9.9"))
        self.assertFalse(is_newer("2.2.0", "2.2.0"))
        self.assertFalse(is_newer("v2.1.9", "2.2.0"))


class PickAssetTests(unittest.TestCase):
    def test_folder_prefers_zip(self) -> None:
        release = _release([ASR, ONEFILE, FOLDER])
        self.assertIs(update_worker.pick_asset(release, "folder"), FOLDER)

    def test_onefile_prefers_onefile_exe(self) -> None:
        release = _release([ASR, FOLDER, ONEFILE])
        self.assertIs(update_worker.pick_asset(release, "onefile"), ONEFILE)

    def test_never_install_extensions_or_cross_package_types(self) -> None:
        self.assertIsNone(update_worker.pick_asset(_release([ASR, FOLDER]), "onefile"))
        self.assertIsNone(update_worker.pick_asset(_release([ASR, ONEFILE]), "folder"))

    def test_no_assets(self) -> None:
        self.assertIsNone(update_worker.pick_asset(_release([]), "folder"))


class InstallKindTests(unittest.TestCase):
    def test_source_mode(self) -> None:
        with mock.patch.object(sys, "frozen", False, create=True):
            self.assertEqual(update_worker.install_kind(), "source")

    def test_folder_mode_detects_internal(self) -> None:
        fake_exe = Path(self.id().replace(".", "_") + "_app.exe")
        with mock.patch.object(sys, "frozen", True, create=True), mock.patch.object(
            sys, "executable", str(fake_exe)
        ), mock.patch("pathlib.Path.is_dir", return_value=True):
            self.assertEqual(update_worker.install_kind(), "folder")

    def test_onefile_mode_without_internal(self) -> None:
        fake_exe = Path("onefile_app.exe")
        with mock.patch.object(sys, "frozen", True, create=True), mock.patch.object(
            sys, "executable", str(fake_exe)
        ), mock.patch("pathlib.Path.is_dir", return_value=False):
            self.assertEqual(update_worker.install_kind(), "onefile")


class DownloadRouteTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.url = "https://github.com/4KAForever11/IndexTranslate-desktop/releases/download/v3/app.zip"
        self.asset = Asset("app.zip", self.url, 4, hashlib.sha256(b"good").hexdigest())
        self.proxy = "https://gh-proxy.gdpicp.top/" + self.url
        client = mock.patch("app.core.updater.new_client")
        self.stream = client.start().return_value.__enter__.return_value.stream
        self.addCleanup(client.stop)
        response = self.stream.return_value.__enter__.return_value
        response.status_code = 200
        self.chunks = response.iter_bytes

    def test_corrupt_proxy_retries_direct_and_verifies(self):
        self.chunks.side_effect = [[b"oops"], [b"good"]]
        output = Updater().download(self.asset, self.folder)
        self.assertEqual(output.read_bytes(), b"good")
        self.assertEqual([call.args[1] for call in self.stream.call_args_list], [self.proxy, self.url])

    def test_both_fail_preserves_previous_download(self):
        target = self.folder / self.asset.name
        target.write_bytes(b"previous")
        self.chunks.side_effect = [[b"no"], [b"oops"]]
        with self.assertRaises(UpdateError):
            Updater(source="github_proxy").download(self.asset, self.folder)
        self.assertEqual(target.read_bytes(), b"previous")
        self.assertFalse(target.with_suffix(".zip.part").exists())

    def test_cancel_does_not_fall_back(self):
        flag = mock.Mock()
        flag.is_set.side_effect = [False, True, True]
        self.chunks.return_value = [b"good"]
        with self.assertRaises(UpdateError):
            Updater().download(self.asset, self.folder, cancel=flag)
        self.assertEqual(self.stream.call_count, 1)

    def test_proxy_only_for_verified_github_payloads(self):
        self.chunks.return_value = [b"good"]
        for source, url, digest, expected in [
            ("github_proxy", self.url, self.asset.digest, self.proxy),
            ("github", self.url, self.asset.digest, self.url),
            ("auto", self.url, "", self.url),
            ("auto", "https://gitee.com/a", self.asset.digest, "https://gitee.com/a"),
        ]:
            Updater(source=source).download(Asset("app.zip", url, 4, digest), self.folder)
            self.assertEqual(self.stream.call_args.args[1], expected)


class WorkerSignalTests(unittest.TestCase):
    def test_download_without_asset_reports_failure(self) -> None:
        worker = update_worker.UpdateDownloadWorker(_release([]))
        seen: list[str] = []
        worker.failed.connect(seen.append)
        worker.run()
        self.assertTrue(seen)
        self.assertIn("安装包", seen[0])


if __name__ == "__main__":
    unittest.main()
