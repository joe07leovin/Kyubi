"""Build budgets: the target folder is cleaned only on low disk, and budgets fail plainly."""
from pathlib import Path
from types import SimpleNamespace
import runpy
import tempfile
import unittest
from unittest.mock import patch

BUDGET = runpy.run_path(str(Path(__file__).with_name("build_budget.py")))
GB = 1024 ** 3
VALUES = {"min_free_gb": 30, "max_target_gb": 8, "max_merge_minutes": 30, "max_release_minutes": 15}


def disk(free_gb):
    return patch.dict(BUDGET["clean_if_low"].__globals__,
                      shutil=SimpleNamespace(disk_usage=lambda _: SimpleNamespace(free=free_gb * GB),
                                             rmtree=BUDGET["shutil"].rmtree))


class BuildBudget(unittest.TestCase):
    def target(self, root):
        target = Path(root) / "target"
        (target / "debug").mkdir(parents=True)
        (target / "debug" / "artifact").write_bytes(b"x" * 1024)
        return target

    def test_low_disk_cleans_the_target_folder_with_a_log_line(self):
        with tempfile.TemporaryDirectory() as root:
            target, said = self.target(root), []
            with disk(12):
                self.assertTrue(BUDGET["clean_if_low"](target, VALUES, said.append))
            self.assertFalse(target.exists())
            self.assertIn("12.0 GB < 30 GB", said[0])

    def test_enough_disk_keeps_the_target_folder(self):
        with tempfile.TemporaryDirectory() as root:
            target = self.target(root)
            with disk(31):
                self.assertFalse(BUDGET["clean_if_low"](target, VALUES, print))
            self.assertTrue(target.exists())

    def test_a_folder_that_is_not_a_cargo_target_is_never_removed(self):
        with tempfile.TemporaryDirectory() as root:
            other = Path(root) / "documents"
            other.mkdir()
            said = []
            with disk(1):
                self.assertFalse(BUDGET["clean_if_low"](other, VALUES, said.append))
            self.assertTrue(other.exists())
            self.assertIn("not cleaned", said[0])

    def test_budgets_name_what_was_exceeded(self):
        with tempfile.TemporaryDirectory() as root:
            target = self.target(root)
            small = dict(VALUES, max_target_gb=0)
            broken = BUDGET["check"]("merge", 31, target, small)
            self.assertEqual(len(broken), 2)
            self.assertIn("max_merge_minutes 30", broken[1])
            self.assertEqual(BUDGET["check"]("release", 14.9, target, VALUES), [])

    def test_shipped_settings_are_valid(self):
        values = BUDGET["settings"]()
        self.assertEqual(values["max_target_gb"], 8)


if __name__ == "__main__":
    unittest.main()
