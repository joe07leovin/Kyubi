"""Every data folder the program reads at run time is shipped beside it (packaging/data-folders.toml)."""

from __future__ import annotations

import json
import os
import re
import shutil
import sys
import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import data_folders  # noqa: E402

# The one run-time lookup of a data folder, beside the program else the repository's.
LOOKUP = ROOT / "crates/kyubi-base/src/deploy_folder.rs"
# Crates that are not part of the program (benches and test support).
NOT_SHIPPED = {"kyubi-context-bench"}
# The simulated plant (the `test-support` feature only, never in a release).
SIMULATOR = {"crates/kyubi-front-door/src/fake_plant.rs", "crates/kyubi-front-door/src/fake.rs", "crates/kyubi-front-door/src/fake_tags.rs", "crates/kyubi-front-door/src/fake_contracts.rs"}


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
        self.assertEqual(found, [], "use kyubi_base::deploy_folder::data_folder and name it in data-folders.toml")

    def test_the_copy_holds_the_schema_packs_and_the_ask_providers_and_leaves_tests_out(self):
        into = Path(tempfile.mkdtemp())
        data_folders.copy(into)
        self.assertTrue(any((into / "context/schema").glob("*.toml")))
        self.assertTrue((into / "context/templates").is_dir())
        self.assertTrue((into / "deploy/packs").is_dir())
        self.assertTrue((into / "connectors/ask-claude/provider.toml").is_file())
        self.assertFalse((into / "context/bench").exists())
        self.assertFalse((into / "connectors/native-mqtt").exists())

    def test_every_release_form_is_made_from_the_archive_that_carries_them(self):
        release = (ROOT / "tools/package-release.ps1").read_text(encoding="utf-8")
        self.assertIn("data_folders.py", release)
        self.assertIn("first-run schemas", release)


NOW = datetime(2026, 11, 30, 9, 15, 0, tzinfo=timezone.utc)
ASIDE = ".site-edit-20261130T091500Z"


class Release:
    """A repository with its own packaging/data-folders.toml: one release of the data folders."""

    def __init__(self, test: unittest.TestCase, files: dict[str, str]):
        self.root = Path(tempfile.mkdtemp())
        test.addCleanup(shutil.rmtree, self.root, True)
        (self.root / "packaging").mkdir()
        (self.root / "packaging/data-folders.toml").write_text(
            '[[folders]]\npath = "context"\nleave_out = ["bench"]\n\n'
            '[[folders]]\npath = "connectors"\nonly = ["ask-*"]\n',
            encoding="utf-8",
        )
        self.set(files)

    def set(self, files: dict[str, str]) -> None:
        for top in ("context", "connectors"):
            shutil.rmtree(self.root / top, ignore_errors=True)
            (self.root / top).mkdir()
        for name, text in files.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")


FIRST = {
    "context/edge/postgres-context.toml": "postgres = 1\n",
    "context/edge/mqtt-context.toml": "mqtt = 1\n",
    "context/schema/isa95.toml": "isa95 = 1\n",
    "context/bench/case.toml": "bench\n",
    "connectors/ask-claude/provider.toml": "ask = 1\n",
    "connectors/native-mqtt/adapter.toml": "not shipped\n",
}
POSTGRES = "context/edge/postgres-context.toml"


def without(*names: str, **changed: str) -> dict[str, str]:
    files = {k: v for k, v in FIRST.items() if k not in names}
    files.update({k.replace("__", "/"): v for k, v in changed.items()})
    return files


def unlink_link(link: Path) -> None:
    """Remove a folder link or junction itself, never what it points to."""
    if not os.path.lexists(link):
        return
    if sys.platform == "win32":
        os.rmdir(link)
    else:
        os.unlink(link)


class ExactCopy(unittest.TestCase):
    """An update makes every shipped folder match the release; the site's own files stay."""

    def setUp(self):
        self.release = Release(self, FIRST)
        self.site = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.site, True)

    def copy(self):
        return data_folders.copy(self.site, root=self.release.root, now=NOW)

    def manifest(self):
        return json.loads((self.site / data_folders.MANIFEST).read_text(encoding="utf-8"))

    def test_first_install_with_no_manifest_writes_the_release_and_its_manifest(self):
        done = self.copy()
        self.assertEqual((self.site / POSTGRES).read_text(), "postgres = 1\n")
        self.assertFalse((self.site / "context/bench").exists())
        self.assertFalse((self.site / "connectors/native-mqtt").exists())
        files = self.manifest()["files"]
        self.assertEqual(sorted(files), sorted(n for n in FIRST if "bench" not in n and "native" not in n))
        self.assertEqual(files["context/schema/isa95.toml"], data_folders.digest(self.site / "context/schema/isa95.toml"))
        self.assertEqual((done.removed, done.kept_aside), ([], []))

    def test_a_file_the_release_no_longer_ships_goes(self):
        self.copy()
        self.release.set(without(POSTGRES))
        done = self.copy()
        self.assertFalse((self.site / POSTGRES).exists())
        self.assertTrue((self.site / "context/edge/mqtt-context.toml").is_file())
        self.assertEqual(done.removed, [POSTGRES])
        self.assertNotIn(POSTGRES, self.manifest()["files"])

    def test_a_folder_left_empty_goes_and_the_shipped_folder_stays(self):
        self.copy()
        self.release.set(without(POSTGRES, "context/edge/mqtt-context.toml"))
        self.copy()
        self.assertFalse((self.site / "context/edge").exists())
        self.assertTrue((self.site / "context/schema").is_dir())

    def test_a_site_made_file_stays_even_beside_removed_ones(self):
        self.copy()
        mine = self.site / "context/edge/site-own.toml"
        mine.write_text("mine\n", encoding="utf-8")
        settings = self.site / "kyubi.toml"
        settings.write_text("settings\n", encoding="utf-8")
        self.release.set(without(POSTGRES, "context/edge/mqtt-context.toml"))
        done = self.copy()
        self.assertEqual(mine.read_text(), "mine\n")
        self.assertEqual(settings.read_text(), "settings\n")
        self.assertEqual(done.removed, ["context/edge/mqtt-context.toml", POSTGRES])
        self.assertNotIn("context/edge/site-own.toml", self.manifest()["files"])

    def test_an_edited_shipped_file_is_kept_aside_and_reported(self):
        self.copy()
        edited = self.site / "context/schema/isa95.toml"
        edited.write_text("isa95 = 'site'\n", encoding="utf-8")
        self.release.set(without("context/schema/isa95.toml", **{"context__schema__isa95.toml": "isa95 = 2\n"}))
        done = self.copy()
        self.assertEqual(edited.read_text(), "isa95 = 2\n")
        aside = self.site / ("context/schema/isa95.toml" + ASIDE)
        self.assertEqual(aside.read_text(), "isa95 = 'site'\n")
        self.assertEqual(done.kept_aside, [("context/schema/isa95.toml", "context/schema/isa95.toml" + ASIDE)])
        # The kept copy is the site's from now on: a later update never touches it.
        self.release.set(FIRST)
        self.assertEqual(self.copy().kept_aside, [])
        self.assertTrue(aside.is_file())

    def test_an_edited_file_the_release_dropped_is_kept_aside_out_of_the_loaders_reach(self):
        self.copy()
        edited = self.site / POSTGRES
        edited.write_text("postgres = 'site'\n", encoding="utf-8")
        self.release.set(without(POSTGRES))
        done = self.copy()
        self.assertFalse(edited.exists())
        self.assertEqual(list((self.site / "context/edge").glob("*.toml")), [self.site / "context/edge/mqtt-context.toml"])
        self.assertEqual(done.removed, [])
        self.assertEqual(done.kept_aside, [(POSTGRES, POSTGRES + ASIDE)])
        self.assertEqual((self.site / (POSTGRES + ASIDE)).read_text(), "postgres = 'site'\n")

    def test_a_site_file_where_the_release_now_ships_one_is_kept_aside(self):
        self.copy()
        clash = self.site / "context/schema/b2mml.toml"
        clash.write_text("site\n", encoding="utf-8")
        self.release.set(without(**{"context__schema__b2mml.toml": "b2mml = 1\n"}))
        done = self.copy()
        self.assertEqual(clash.read_text(), "b2mml = 1\n")
        self.assertEqual(done.kept_aside, [("context/schema/b2mml.toml", "context/schema/b2mml.toml" + ASIDE)])

    def test_an_install_from_before_the_manifest_removes_nothing_and_keeps_changed_files_aside(self):
        # A site filled by the old copy: no manifest yet.
        for name, text in FIRST.items():
            if "bench" not in name and "native" not in name:
                (self.site / name).parent.mkdir(parents=True, exist_ok=True)
                (self.site / name).write_text(text, encoding="utf-8")
        self.release.set(without(POSTGRES, "context/schema/isa95.toml", **{"context__schema__isa95.toml": "isa95 = 2\n"}))
        done = self.copy()
        self.assertTrue((self.site / POSTGRES).is_file(), "named in no manifest: never removed")
        self.assertEqual(done.removed, [])
        self.assertEqual([n for n, _ in done.kept_aside], ["context/schema/isa95.toml"])
        self.assertIn("context/schema/isa95.toml", self.manifest()["files"])
        # From now on the manifest knows what was shipped.
        self.release.set(without(POSTGRES, "context/edge/mqtt-context.toml"))
        self.assertEqual(self.copy().removed, ["context/edge/mqtt-context.toml"])

    def test_an_unchanged_update_writes_nothing(self):
        self.copy()
        before = {p: p.stat().st_mtime_ns for p in self.site.rglob("*.toml")}
        done = self.copy()
        self.assertEqual((done.written, done.removed, done.kept_aside), ([], [], []))
        self.assertEqual({p: p.stat().st_mtime_ns for p in self.site.rglob("*.toml")}, before)

    def test_a_file_renamed_only_in_case_ends_with_the_release_bytes(self):
        self.copy()
        self.release.set(without("context/schema/isa95.toml", **{"context__schema__ISA95.toml": "isa95 = 3\n"}))
        done = self.copy()
        names = [p.name for p in (self.site / "context/schema").iterdir()]
        self.assertEqual(names, ["ISA95.toml"])
        self.assertEqual((self.site / "context/schema/ISA95.toml").read_text(), "isa95 = 3\n")
        self.assertEqual(done.kept_aside, [])

    def test_manifest_paths_use_forward_slashes_on_every_platform(self):
        self.release.set(without(**{"context__templates__water__site plan é.toml": "t = 1\n"}))
        self.copy()
        names = list(self.manifest()["files"])
        self.assertIn("context/templates/water/site plan é.toml", names)
        self.assertTrue(all("\\" not in n for n in names))
        on_disk = self.site / "context" / "templates" / "water" / "site plan é.toml"
        self.assertEqual(on_disk.read_text(encoding="utf-8"), "t = 1\n")
        # Removed again through its forward-slash name, whatever this platform's separator.
        self.release.set(FIRST)
        self.assertEqual(self.copy().removed, ["context/templates/water/site plan é.toml"])
        self.assertFalse((self.site / "context/templates").exists())

    def test_a_hostile_manifest_never_leads_a_removal_outside_the_shipped_folders(self):
        self.copy()
        victim_root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, victim_root, True)
        victim = victim_root / "victim.toml"
        victim.write_text("keep\n", encoding="utf-8")
        settings = self.site / "kyubi.toml"
        settings.write_text("keep\n", encoding="utf-8")
        sha = data_folders.digest(victim)
        document = self.manifest()
        for name in ("../victim.toml", "kyubi.toml", str(victim), victim.as_posix(),
                     "context\\..\\kyubi.toml", "C:/Windows/victim.toml", "/etc/victim.toml",
                     "context//x.toml", "context/./x.toml", "context", "", "context/\0"):
            document["files"][name] = sha
        document["files"]["context/../kyubi.toml"] = data_folders.digest(settings)
        document["files"]["context/schema/isa95.toml"] = 7
        (self.site / data_folders.MANIFEST).write_text(json.dumps(document), encoding="utf-8")
        done = self.copy()
        self.assertEqual(victim.read_text(), "keep\n")
        self.assertEqual(settings.read_text(), "keep\n")
        self.assertEqual(done.removed, [])

    def test_a_link_in_a_shipped_folder_is_never_followed(self):
        def symlink(target: Path, link: Path) -> None:
            try:
                os.symlink(target, link, target_is_directory=True)
            except (OSError, NotImplementedError):
                self.skipTest("this account cannot make links")
        self.check_link_is_never_followed(symlink)

    @unittest.skipUnless(sys.platform == "win32", "junctions are Windows folders")
    def test_a_junction_in_a_shipped_folder_is_never_followed(self):
        # A junction needs no privilege, so this runs on every Windows machine; is_symlink() is
        # False for it.
        import _winapi

        def junction(target: Path, link: Path) -> None:
            _winapi.CreateJunction(str(target), str(link))
            self.assertFalse(link.is_symlink())
        self.check_link_is_never_followed(junction)

    @unittest.skipUnless(sys.platform == "win32", "junctions are Windows folders")
    def test_a_junction_as_the_manifest_or_a_temporary_file_is_refused(self):
        import _winapi
        self.copy()
        victim_root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, victim_root, True)
        for n, name in enumerate((f".{data_folders.MANIFEST}.new", ".isa95.toml.data-folders-new")):
            link = self.site / ("context/schema/" if "isa95" in name else "") / name
            _winapi.CreateJunction(str(victim_root), str(link))
            self.release.set(without("context/schema/isa95.toml", **{"context__schema__isa95.toml": f"isa95 = {n + 9}\n"}))
            with self.subTest(name=name), self.assertRaises(SystemExit):
                self.copy()
            unlink_link(link)
        self.assertEqual(list(victim_root.iterdir()), [])

    def check_link_is_never_followed(self, make_link):
        self.copy()
        victim_root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, victim_root, True)
        (victim_root / "postgres-context.toml").write_text("postgres = 1\n", encoding="utf-8")
        shutil.rmtree(self.site / "context/edge")
        link = self.site / "context/edge"
        make_link(victim_root, link)
        self.addCleanup(unlink_link, link)
        self.release.set(without(POSTGRES, "context/edge/mqtt-context.toml"))
        self.assertEqual(self.copy().removed, [])
        self.assertTrue((victim_root / "postgres-context.toml").is_file())
        self.release.set(FIRST)
        with self.assertRaises(SystemExit):
            self.copy()
        self.assertEqual(sorted(p.name for p in victim_root.iterdir()), ["postgres-context.toml"])

    def test_an_unreadable_manifest_stops_the_copy_and_changes_nothing(self):
        for broken in ("{not json", "[]", '{"format": 99, "files": {}}', '{"format": 1, "files": []}'):
            with self.subTest(broken=broken):
                self.release.set(FIRST)
                self.copy()
                (self.site / data_folders.MANIFEST).write_text(broken, encoding="utf-8")
                self.release.set(without(POSTGRES))
                with self.assertRaises(SystemExit) as stop:
                    self.copy()
                self.assertIn(data_folders.MANIFEST, str(stop.exception))
                self.assertTrue((self.site / POSTGRES).is_file())
                (self.site / data_folders.MANIFEST).unlink()

    def test_a_copy_cut_short_is_finished_by_running_it_again(self):
        self.copy()
        self.release.set(without(POSTGRES, "context/schema/isa95.toml", **{
            "context__schema__isa95.toml": "isa95 = 2\n", "context__schema__b2mml.toml": "b = 1\n"}))
        real = data_folders.write
        calls = []

        def failing(source, target):
            calls.append(target)
            if len(calls) == 2:
                raise OSError("disk full")
            real(source, target)

        data_folders.write = failing
        try:
            with self.assertRaises(OSError):
                self.copy()
        finally:
            data_folders.write = real
        done = self.copy()
        self.assertEqual(done.kept_aside, [], "a half-done update is not mistaken for site edits")
        self.assertEqual((self.site / "context/schema/isa95.toml").read_text(), "isa95 = 2\n")
        self.assertEqual((self.site / "context/schema/b2mml.toml").read_text(), "b = 1\n")
        self.assertFalse((self.site / POSTGRES).exists())
        self.assertEqual(sorted(self.manifest()["files"]), sorted(
            ["context/edge/mqtt-context.toml", "context/schema/isa95.toml", "context/schema/b2mml.toml",
             "connectors/ask-claude/provider.toml"]))

    def update_work(self, size: int) -> tuple[int, int, int, int]:
        """An update of a `size`-file release that changes 1 in 100 files and drops 1 in 200:
        the files it hashed, wrote and removed, and the files the release and manifest name."""
        shutil.rmtree(self.site, ignore_errors=True)
        self.site.mkdir()
        many = {f"context/pack{i % 40}/file{i}.toml": f"v = {i}\n" for i in range(size)}
        many["connectors/ask-claude/provider.toml"] = "ask = 1\n"
        self.release.set(many)
        self.copy()
        changed = dict(many)
        for i in range(0, size, 100):
            changed[f"context/pack{i % 40}/file{i}.toml"] = f"v = {i} new\n"
        for i in range(1, size, 200):
            del changed[f"context/pack{i % 40}/file{i}.toml"]
        self.release.set(changed)
        counts = {"digest": 0, "write": 0}
        real_digest, real_write = data_folders.digest, data_folders.write

        def digest(path):
            counts["digest"] += 1
            return real_digest(path)

        def write(source, target):
            counts["write"] += 1
            real_write(source, target)

        data_folders.digest, data_folders.write = digest, write
        try:
            done = self.copy()
        finally:
            data_folders.digest, data_folders.write = real_digest, real_write
        self.assertEqual(done.kept_aside, [])
        self.assertEqual(counts["write"], len(done.written))
        self.assertEqual(sum(1 for p in self.site.rglob("*.toml")), len(changed))
        return counts["digest"], len(done.written), len(done.removed), len(changed) + len(many)

    def test_a_release_sized_update_does_work_in_proportion_and_rewrites_only_what_changed(self):
        # Bounded by the work done, not by a clock: each file is hashed at most once per side
        # (release and install), and only changed or dropped files are written or removed.
        small, large = 1000, 2000
        hashed, written, removed, named = self.update_work(small)
        self.assertEqual((written, removed), (small // 100, small // 200))
        self.assertLessEqual(hashed, named)
        hashed2, written2, removed2, named2 = self.update_work(large)
        self.assertEqual((written2, removed2), (2 * written, 2 * removed))
        self.assertLessEqual(hashed2, named2)
        self.assertLessEqual(hashed2, 2 * hashed)

    def test_the_command_reports_what_it_kept_aside(self):
        self.copy()
        (self.site / POSTGRES).write_text("site\n", encoding="utf-8")
        self.release.set(without(POSTGRES, "context/edge/mqtt-context.toml"))
        import contextlib
        import io
        out, err = io.StringIO(), io.StringIO()
        real = data_folders.copy
        data_folders.copy = lambda into: real(into, root=self.release.root, now=NOW)
        argv = sys.argv
        sys.argv = ["data_folders.py", "copy", str(self.site)]
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                self.assertEqual(data_folders.main(), 0)
        finally:
            data_folders.copy, sys.argv = real, argv
        self.assertIn(f"kept aside (changed on this site): {POSTGRES} -> {POSTGRES}{ASIDE}", out.getvalue())
        self.assertIn("removed (no longer shipped): context/edge/mqtt-context.toml", out.getvalue())
        self.assertIn("kept aside", err.getvalue())


if __name__ == "__main__":
    unittest.main()
