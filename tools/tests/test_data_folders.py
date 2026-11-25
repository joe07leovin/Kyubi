"""Every data folder the program reads at run time is shipped beside it (packaging/data-folders.toml)."""

from __future__ import annotations

import re
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import data_folders  # noqa: E402

# The one run-time lookup of a data folder, beside the program else the repository's.
LOOKUP = ROOT / "crates/kyubi-collector/src/deploy_folder.rs"
# Crates that are not part of the program (benches and test support).
NOT_SHIPPED = {"kyubi-context-bench"}
# The simulated plant (the `test-support` feature only, never in a release).
SIMULATOR = {"crates/kyubi-front-door/src/fake_plant.rs", "crates/kyubi-front-door/src/fake.rs", "crates/kyubi-front-door/src/fake_tags.rs"}


def run_time_source(path: Path) -> str:
    """A Rust file without its tests: test files, and everything from `#[cfg(test)]` on."""
    if path.name in ("tests.rs",) or path.name.endswith("_tests.rs") or "tests" in path.parts:
        return ""
    text = path.read_text(encoding="utf-8", errors="replace")
    return text.split("#[cfg(test)]")[0]


def sources():
    for path in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        if path.relative_to(ROOT / "crates").parts[0] not in NOT_SHIPPED:
            yield path, run_time_source(path)


class DataFolders(unittest.TestCase):
    def test_every_folder_the_code_looks_up_is_shipped(self):
        named = {entry["path"] for entry in data_folders.folders()}
        looked_up = set()
        for path, text in sources():
            for name in re.findall(r'data_folder\(\s*"([^"]+)"', text):
                looked_up.add(name)
        self.assertTrue({"deploy", "context"} <= looked_up, looked_up)
        self.assertEqual(looked_up - named, set(), "looked up at run time but not shipped")

    def test_run_time_code_reads_repository_folders_only_through_the_one_lookup(self):
        tops = {p.name for p in ROOT.iterdir() if p.is_dir()}
        found = []
        for path, text in sources():
            if path == LOOKUP or path.relative_to(ROOT).as_posix() in SIMULATOR:
                continue
            for top in re.findall(r'CARGO_MANIFEST_DIR"\)\)?\s*\.join\(\s*"\.\./\.\./([A-Za-z0-9_-]+)', text):
                if top in tops:
                    found.append(f"{path.relative_to(ROOT)}: {top}")
        self.assertEqual(found, [], "use kyubi_collector::deploy_folder::data_folder and name it in data-folders.toml")

    def test_the_copy_holds_the_schema_packs_and_the_ask_providers_and_leaves_tests_out(self):
        into = Path(tempfile.mkdtemp())
        data_folders.copy(into)
        self.assertTrue(any((into / "context/schema").glob("*.toml")))
        self.assertTrue((into / "context/templates").is_dir())
        self.assertTrue((into / "deploy/packs").is_dir())
        self.assertTrue((into / "connectors/ask-claude/provider.toml").is_file())
        self.assertTrue(any((into / "config/learning").glob("*.toml")))
        self.assertFalse((into / "config/runtime-defaults.toml").exists())
        self.assertFalse((into / "context/bench").exists())
        self.assertFalse((into / "connectors/native-mqtt").exists())

    def test_every_release_form_is_made_from_the_archive_that_carries_them(self):
        release = (ROOT / "tools/package-release.ps1").read_text(encoding="utf-8")
        self.assertIn("data_folders.py", release)
        self.assertIn("first-run schemas", release)


if __name__ == "__main__":
    unittest.main()
