"""Build footprint guard, with synthetic manifests. No compilers."""
from __future__ import annotations

import json
import subprocess
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import build_footprint as footprint


T = "--" + "test"
N = "alarms"


def package(name, *targets):
    return {"name": name, "targets": [dict(name=n, kind=[k], test=t) for n, k, t in targets]}


PACKAGES = [
    package("many", ("many", "lib", True), ("main", "test", True), ("child", "test", True)),
    package("one", ("one", "lib", True), ("conformance", "test", True)),
]


class Stale(unittest.TestCase):
    def found(self, name, text):
        return footprint.stale_targets(PACKAGES, [(name, text)])

    def test_a_real_target_is_clean(self):
        self.assertEqual(self.found("a.md", f"cargo test -p many {T} main -- alarms::\n"), [])
        self.assertEqual(self.found("a.md", f"cargo test -p one {T} conformance\n"), [])
        self.assertEqual(self.found("a.md", f"cargo test -p many {T} child\n"), [])

    def test_a_file_that_became_a_module_is_found_in_each_form(self):
        self.assertEqual(len(self.found("a.md", f"cargo test -p many {T} alarms")), 1)
        self.assertEqual(len(self.found("a.toml", f'args = ["-p", "many", "{T}", "alarms"]')), 1)
        self.assertEqual(len(self.found("a.toml", 'contract_test = "alarms"')), 1)
        self.assertEqual(len(self.found("a.rs", f'test_program("many", "{N}")')), 1)
        self.assertEqual(len(self.found("a.py", f"if a['target']['name'] == '{N}':")), 1)
        self.assertEqual(len(self.found(".github/checks.toml", 'package = "many"\ntarget = "alarms"\nname = "x"')), 1)

    def test_a_target_of_another_package_is_not_this_packages(self):
        self.assertEqual(len(self.found("a.md", f"cargo test -p one {T} main")), 1)

    def test_an_exact_name_needs_its_module_in_a_crate_with_one_main(self):
        self.assertEqual(len(self.found("crates/many/tests/it/a.rs", 'args(["--exact", "child_probe"])')), 1)
        self.assertEqual(self.found("crates/one/tests/a.rs", 'args(["--exact", "child_probe"])'), [])
        self.assertEqual(len(self.found("a.ps1", f"cargo_exact child_probe --locked -p many {T} main")), 1)
        self.assertEqual(self.found("a.ps1", f"cargo_exact alarms::child_probe --locked -p many {T} main"), [])


NL = chr(10)


def lines(*rows):
    return NL.join(rows) + NL


class Pinned(unittest.TestCase):
    WORKSPACE = lines('tokio = { version = "1", features = ["rt"] }', 'kyubi-core = { path = "crates/kyubi-core" }')

    def tree(self, crate):
        import shutil
        import tempfile
        root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, root)
        (root / "Cargo.toml").write_text("[workspace.dependencies]" + NL + self.WORKSPACE, encoding="utf-8")
        (root / "crates/x").mkdir(parents=True)
        (root / "crates/x/Cargo.toml").write_text(crate, encoding="utf-8")
        return root

    def test_a_crate_that_adds_a_feature_or_pins_its_own_copy_is_named(self):
        for dependency in ('tokio = { workspace = true, features = ["net"] }', 'tokio = "1"',
                           'tokio = { workspace = true, default-features = false }'):
            root = self.tree(lines("[dependencies]", dependency))
            self.assertEqual(len(footprint.pinned_feature_violations(root)), 1, dependency)

    def test_the_one_allowance_is_test_util_on_tokio_in_dev_and_in_test_support(self):
        root = self.tree(lines("[dependencies]", "tokio.workspace = true",
                               'kyubi-core = { workspace = true, features = ["test-support"] }',
                               "[dev-dependencies]", 'tokio = { workspace = true, features = ["test-util"] }',
                               "[features]", 'test-support = ["tokio/test-util"]'))
        self.assertEqual(footprint.pinned_feature_violations(root), [])
        root = self.tree(lines("[dependencies]", 'tokio = { workspace = true, features = ["test-util"] }'))
        self.assertEqual(len(footprint.pinned_feature_violations(root)), 1)
        root = self.tree(lines("[dependencies]", "tokio.workspace = true", "[features]", 'other = ["tokio/test-util"]'))
        self.assertEqual(len(footprint.pinned_feature_violations(root)), 1)


class Guard(unittest.TestCase):
    def run_with(self, returncode, stderr, stdout=""):
        result = subprocess.CompletedProcess([], returncode, stdout=stdout, stderr=stderr)
        return patch.object(footprint, "tree", return_value=result)

    def test_a_provider_the_graph_does_not_contain_is_not_a_violation(self):
        message = "error: package ID specification `aws-lc-rs` did not match any packages"
        with self.run_with(101, message):
            self.assertEqual(footprint.provider_violations([{"name": "a"}], {"aws-lc-rs": None}), [])

    def test_a_bad_spec_or_broken_graph_fails_instead_of_passing(self):
        for message in ("error: invalid package ID specification: `!!`", "error: failed to load manifest",
                        "error: no matching package named `x` found", ""):
            with self.run_with(101, message):
                with self.assertRaises(RuntimeError):
                    footprint.provider_violations([{"name": "a"}], {"!!": None})

    def test_a_failing_per_package_tree_fails_too(self):
        calls = [subprocess.CompletedProcess([], 0, stdout="a v1.0.0\n", stderr=""),
                 subprocess.CompletedProcess([], 101, stdout="", stderr="error: could not resolve")]
        with patch.object(footprint, "tree", side_effect=calls):
            with self.assertRaises(RuntimeError):
                footprint.provider_violations([{"name": "a"}], {"ring": None})


class Shipped(unittest.TestCase):
    def test_the_record_names_its_measures(self):
        record = json.loads(footprint.RECORD.read_text(encoding="utf-8"))
        self.assertLessEqual(record["integration_executables"], record["test_link_targets"])
        self.assertIn("built_duplicate_versions", record)

    def test_the_shipped_manifests_have_one_feature_set_per_dependency(self):
        self.assertEqual(footprint.pinned_feature_violations(), [])


if __name__ == "__main__":
    unittest.main()
