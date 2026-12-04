"""Tests for the 2.4.0 navigation changes: 关于 page wording and the theme switch.

No Qt window is created here — the pieces worth pinning are pure data / pure
functions that can regress silently (a missing locale key shows the raw key in
the sidebar; a reversed toggle makes the button do nothing when the system theme
already matches).
"""

from __future__ import annotations

import json
import unittest
from pathlib import Path

from app.ui.theme import toggle_target

LOCALES = Path(__file__).resolve().parent.parent / "app" / "locales"


class LocaleTests(unittest.TestCase):
    def test_every_locale_has_about_nav(self) -> None:
        files = sorted(LOCALES.glob("*.json"))
        self.assertGreaterEqual(len(files), 3)
        for path in files:
            with self.subTest(locale=path.name):
                data = json.loads(path.read_text("utf-8"))
                self.assertIn("nav.about", data)
                self.assertTrue(data["nav.about"].strip())

    def test_about_nav_differs_from_settings(self) -> None:
        for path in sorted(LOCALES.glob("*.json")):
            data = json.loads(path.read_text("utf-8"))
            with self.subTest(locale=path.name):
                self.assertNotEqual(data["nav.about"], data["nav.settings"])

    def test_locales_have_the_same_keys(self) -> None:
        keys = None
        for path in sorted(LOCALES.glob("*.json")):
            data = json.loads(path.read_text("utf-8"))
            if keys is None:
                keys = set(data)
                continue
            with self.subTest(locale=path.name):
                self.assertEqual(keys, set(data))


class ThemeToggleTests(unittest.TestCase):
    def test_dark_goes_light(self) -> None:
        self.assertEqual(toggle_target(True), "light")

    def test_light_goes_dark(self) -> None:
        self.assertEqual(toggle_target(False), "dark")

    def test_targets_are_settings_values(self) -> None:
        # 这两个字符串会直接写进 settings["theme"]，必须是「外观」下拉里的值。
        self.assertIn("light", {"auto", "light", "dark"})
        self.assertIn(toggle_target(True), {"auto", "light", "dark"})
        self.assertIn(toggle_target(False), {"auto", "light", "dark"})


if __name__ == "__main__":
    unittest.main()
