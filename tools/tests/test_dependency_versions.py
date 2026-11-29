"""Duplicate-version ratchet controls; no compilers, downloads or real checkout changes."""
import contextlib
import io
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

from tools import dependency_versions as check


class Versions(unittest.TestCase):
    def test_build_target_repetitions_are_not_extra_versions(self):
        tree = "one v1.2.3\n\none v1.2.3\none v2.0.0 (proc-macro)\nother v1.0.0\n"
        self.assertEqual(check.counts(tree), {"one": 2})
        self.assertEqual(check.counts(""), {})

    def test_malformed_tree_is_refused_instead_of_under_counted(self):
        for value in ["not a package", "one v1.0.0\nerror: unreadable graph", "one"]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                check.counts(value)

    def test_existing_and_new_duplicate_growth_are_both_refused(self):
        for value in [{"one": 3}, {"one": 2, "new": 2}]:
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "grew"):
                check.verify(value, {"one": 2})
        check.verify({"one": 2}, {"one": 2})

    def test_a_reduction_must_lower_the_policy_before_it_can_land(self):
        with self.assertRaisesRegex(ValueError, "shrink"):
            check.verify({}, {"one": 2})
        check.no_growth({}, {"one": 2})
        with self.assertRaises(ValueError):
            check.no_growth({"one": 2}, {})

    def test_malformed_limits_are_not_accepted(self):
        for value in ['version=true\n[duplicates]',
                      'version=1\n[duplicates]\none=true',
                      'version=1\n[duplicates]\none=1',
                      'version=1\n[duplicates]\none="2"',
                      'version=1\nextra=2\n[duplicates]']:
            with self.subTest(value=value), self.assertRaises(ValueError):
                check.policy(value)

    def test_policy_growth_is_refused_even_after_commit(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            def git(*args):
                return subprocess.run(["git", *args], cwd=root, check=True,
                                      capture_output=True, text=True)
            git("init", "-q")
            path = root / check.POLICY
            path.parent.mkdir()
            path.write_text('version=1\n[duplicates]\none=2\n', encoding="utf-8")
            def commit():
                git("add", check.POLICY)
                git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                    "-c", "commit.gpgsign=false", "commit", "-qm", "version fixture")
            commit()
            check.history(root, {"one": 2})
            path.write_text('version=1\n[duplicates]\none=3\n', encoding="utf-8")
            commit()
            with self.assertRaisesRegex(ValueError, "grew"):
                check.history(root, {"one": 3})

    def test_independent_branch_reductions_do_not_look_like_growth(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            def git(*args):
                return subprocess.run(["git", "-c", "user.name=Fixture", "-c",
                    "user.email=fixture@example.invalid", *args], cwd=root, check=True,
                    capture_output=True, text=True).stdout.strip()
            git("init", "-q")
            path = root / check.POLICY
            path.parent.mkdir()
            def snapshot(table, parents):
                path.write_text('version=1\n[duplicates]\n' + ''.join(
                    f'{key}={value}\n' for key, value in table.items()), encoding="utf-8")
                git("add", check.POLICY)
                tree = git("write-tree")
                return git("commit-tree", tree, *[arg for parent in parents for arg in ("-p", parent)],
                           "-m", "branch fixture")
            base = snapshot({"a": 2, "b": 2}, [])
            left = snapshot({"b": 2}, [base])
            right = snapshot({"a": 2}, [base])
            merged = snapshot({}, [left, right])
            git("update-ref", "HEAD", merged)
            check.history(root, {})

    def test_missing_or_failed_graph_never_reports_a_pass(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            path = root / check.POLICY
            path.parent.mkdir()
            path.write_text('version=1\n[duplicates]\none=2\n', encoding="utf-8")
            with mock.patch.object(check, "history"), mock.patch.object(
                check.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "cargo")
            ), contextlib.redirect_stderr(io.StringIO()) as error:
                self.assertEqual(check.main(["--root", name]), 1)
            self.assertIn("REFUSED", error.getvalue())


if __name__ == "__main__":
    unittest.main()
