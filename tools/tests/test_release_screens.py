"""The release checks refuse a program whose screens were built from another commit."""
import importlib.util
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("common", ROOT / "packaging/tests/common.py")
common = importlib.util.module_from_spec(spec)
spec.loader.exec_module(common)


class ScreensAreFrom(unittest.TestCase):
    def test_the_same_commit_passes(self):
        page = b'<head><meta name="kyubi-build" content="abc123"></head>'
        self.assertEqual(common.screens_are_from(page, "abc123"), "abc123")

    def test_another_commit_is_a_stale_web_build(self):
        page = b'<head><meta name="kyubi-build" content="old999"></head>'
        with self.assertRaisesRegex(AssertionError, "stale web build"):
            common.screens_are_from(page, "abc123")

    def test_no_marker_is_refused(self):
        with self.assertRaisesRegex(AssertionError, "no build marker"):
            common.screens_are_from(b"<head></head>", "abc123")

    def test_the_release_ps1_refuses_another_commit(self):
        script = (ROOT / "tools/package-release.ps1").read_text()
        self.assertIn('name="kyubi-build" content=', script)
        self.assertIn("rebuild the web", script)


if __name__ == "__main__":
    unittest.main()
