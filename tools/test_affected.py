"""The affected gate preserves its checks when Windows needs smaller argv."""
import pathlib
import unittest
from unittest.mock import patch

from tools import affected


class WorkspaceFormatting(unittest.TestCase):
    def test_every_package_keeps_the_same_formatter_check(self):
        packages = {name: pathlib.Path(name) for name in ("second", "first")}
        with patch.object(affected, "step", return_value=True) as check:
            self.assertTrue(affected.format_workspace(packages))
        self.assertEqual(check.call_args_list, [
            unittest.mock.call("fmt first", ["cargo", "fmt", "-p", "first", "--check"]),
            unittest.mock.call("fmt second", ["cargo", "fmt", "-p", "second", "--check"]),
        ])

    def test_one_failure_does_not_skip_the_remaining_packages(self):
        packages = {name: pathlib.Path(name) for name in ("first", "second")}
        with patch.object(affected, "step", side_effect=[False, True]) as check:
            self.assertFalse(affected.format_workspace(packages))
        self.assertEqual(check.call_count, len(packages))

    def test_no_packages_cannot_claim_a_formatting_pass(self):
        self.assertFalse(affected.format_workspace({}))


if __name__ == "__main__":
    unittest.main()
