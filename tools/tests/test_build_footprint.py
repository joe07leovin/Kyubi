"""Build footprint guard, with synthetic manifests. No compilers."""
from __future__ import annotations

import json
from pathlib import Path
import sys
import unittest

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


class Shipped(unittest.TestCase):
    def test_the_record_names_its_measures(self):
        record = json.loads(footprint.RECORD.read_text(encoding="utf-8"))
        self.assertLessEqual(record["integration_executables"], record["test_link_targets"])


if __name__ == "__main__":
    unittest.main()
