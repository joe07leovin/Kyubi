"""Idle build-cache cap: only disposable artifacts are removed, never a real target."""
from contextlib import redirect_stderr
import io
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
CLI = runpy.run_path(str(ROOT / "tools/trim_target.py"))
TRIM = CLI["TRIM"]
STORAGE = TRIM["STORAGE"]


class CacheCap(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.target = Path(self.temp.name) / "target"
        (self.target / "debug/deps").mkdir(parents=True)
        (self.target / "debug/.fingerprint").mkdir()

    def artifact(self, name, count=4, used=1, folder="debug/deps"):
        path = self.target / folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"x" * count)
        os.utime(path, (used, used))
        return path

    def trim(self, cap, keep, busy=lambda: False, **kwargs):
        return TRIM["trim_cache"](self.target, cap, keep, 100, busy, **kwargs)

    def test_over_cap_removes_oldest_deps_to_keep_and_preserves_all_other_output(self):
        old = self.artifact("old", used=1)
        middle = self.artifact("middle", used=2)
        recent = self.artifact("recent", used=3)
        protected = [self.artifact("program", 2, folder="debug"),
                     self.artifact("output", 2, folder="debug/build/ffi"),
                     self.artifact("metadata", 2, folder="debug/.fingerprint/unit"),
                     self.artifact("incremental", 2, folder="debug/incremental"),
                     self.artifact("evidence.log", 2, folder=".")]
        before = TRIM["size"](self.target)
        result = self.trim(before - 1, before - 8)
        self.assertEqual((result["before"], result["after"], result["removed"]),
                         (before, before - 8, 8))
        self.assertFalse(old.exists())
        self.assertFalse(middle.exists())
        self.assertTrue(recent.exists())
        self.assertTrue(all(path.exists() for path in protected))

    def test_recorded_reads_keep_old_but_recently_used_dependencies(self):
        read = self.artifact("recently-read", used=1)
        os.utime(read, (4, 1))
        untouched = self.artifact("untouched", used=2)
        self.trim(7, 4)
        self.assertTrue(read.exists())
        self.assertFalse(untouched.exists())

    def test_at_cap_is_a_noop_and_dry_run_never_unlinks(self):
        artifact = self.artifact("kept", count=8)
        self.assertEqual(self.trim(8, 4)["removed"], 0)
        result = self.trim(7, 4, dry_run=True)
        self.assertEqual(result["after"], 0)
        self.assertTrue(result["dry_run"])
        self.assertEqual(artifact.read_bytes(), b"x" * 8)

    def test_running_unknown_or_newly_started_cargo_stops_before_removal(self):
        artifact = self.artifact("kept", count=8)
        for busy in (lambda: True, lambda: (_ for _ in ()).throw(OSError("unknown process state"))):
            with self.assertRaises((RuntimeError, OSError)):
                self.trim(7, 4, busy)
            self.assertEqual(artifact.stat().st_size, 8)
        answers = iter([False, False, True])
        with self.assertRaisesRegex(RuntimeError, "Cargo is running"):
            self.trim(7, 4, lambda: next(answers))
        self.assertTrue(artifact.exists())

    def test_real_cargo_profile_lock_and_concurrent_trimmer_refuse_without_deletion(self):
        artifact = self.artifact("kept", count=8)
        for lock in [self.target / "debug/.cargo-lock", self.target / ".kyubi-trim-lock"]:
            with STORAGE["lease"](lock):
                with self.assertRaises(OSError):
                    self.trim(7, 4)
            self.assertTrue(artifact.exists())

    def test_nested_profiles_are_leased_and_can_be_trimmed(self):
        nested = self.artifact("cross", count=8, folder="triple/custom/deps")
        lock = nested.parent.parent / ".cargo-lock"
        lock.touch()
        with STORAGE["lease"](lock):
            with self.assertRaises(OSError):
                self.trim(7, 4)
        self.assertTrue(nested.exists())
        self.trim(7, 4)
        self.assertFalse(nested.exists())
        self.assertTrue(lock.exists())

    def test_unreachable_keep_and_invalid_budgets_preserve_every_file(self):
        artifact = self.artifact("kept", count=8)
        protected = self.artifact("protected", count=9, folder="debug/build")
        with self.assertRaisesRegex(RuntimeError, "Protected build output"):
            self.trim(16, 4)
        for cap, keep, entries in [(0, 1, 10), (8, 8, 10), (8, -1, 10), (8, 4, 0), (True, 1, 10)]:
            with self.assertRaises(ValueError):
                TRIM["trim_cache"](self.target, cap, keep, entries, lambda: False)
        self.assertTrue(artifact.exists() and protected.exists())

    def test_inventory_budget_refuses_before_deleting(self):
        artifact = self.artifact("kept", count=8)
        with self.assertRaisesRegex(RuntimeError, "entry budget"):
            TRIM["trim_cache"](self.target, 7, 4, 1, lambda: False)
        self.assertTrue(artifact.exists())

    def test_linked_tree_is_refused_and_foreign_content_survives(self):
        foreign = Path(self.temp.name) / "foreign"
        foreign.mkdir()
        precious = foreign / "precious"
        precious.write_bytes(b"untouched")
        link = self.target / "debug/deps/foreign"
        if os.name == "nt":
            subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(foreign)],
                           check=True, capture_output=True)
        else:
            link.symlink_to(foreign, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "linked"):
            self.trim(7, 4)
        self.assertEqual(precious.read_bytes(), b"untouched")
        # Remove only this disposable link; never recurse through it.
        link.rmdir() if os.name == "nt" else link.unlink()

    def test_artifact_changed_after_scan_refuses_instead_of_deleting_replacement(self):
        artifact = self.artifact("kept", count=8)
        calls = []
        def busy():
            calls.append(None)
            if len(calls) == 3:
                artifact.write_bytes(b"replacement")
            return False
        with self.assertRaisesRegex(RuntimeError, "changed during trim"):
            self.trim(7, 4, busy)
        self.assertEqual(artifact.read_bytes(), b"replacement")

    def test_replacement_with_same_length_and_timestamp_is_still_refused(self):
        artifact = self.artifact("kept", count=8)
        replacement = self.artifact("kept.next", count=8)
        calls = []
        def busy():
            calls.append(None)
            if len(calls) == 3:
                os.replace(replacement, artifact)
            return False
        with self.assertRaisesRegex(RuntimeError, "changed during trim"):
            self.trim(15, 8, busy)
        self.assertEqual(artifact.stat().st_size, 8)

    def test_missing_target_is_a_noop(self):
        result = TRIM["trim_cache"](self.target / "absent", 8, 4, 100, lambda: False)
        self.assertEqual(result["removed"], 0)
        self.assertFalse((self.target / "absent").exists())


class ProcessAndPolicy(unittest.TestCase):
    def test_native_process_probe_is_read_only_and_exercises_this_platform(self):
        timeout = CLI["cache_policy"](ROOT / "tools/build-budget.toml")[3]
        self.assertIsInstance(CLI["cargo_running"](timeout), bool)

    def test_linux_names_exit_race_and_deadline(self):
        with tempfile.TemporaryDirectory() as folder:
            proc = Path(folder)
            (proc / "12").mkdir()
            self.assertFalse(CLI["linux_cargo"](time.monotonic() + 5, proc))
            (proc / "12/comm").write_bytes(b"cargo\n")
            self.assertTrue(CLI["linux_cargo"](time.monotonic() + 5, proc))
            with self.assertRaises(TimeoutError):
                CLI["linux_cargo"](0, proc)
            with patch.object(Path, "read_bytes", side_effect=PermissionError("unknown")):
                with self.assertRaises(PermissionError):
                    CLI["linux_cargo"](time.monotonic() + 5, proc)

    def test_macos_exit_status_and_unavailable_probe_fail_closed(self):
        globals_ = CLI["cargo_running"].__globals__
        with patch.object(globals_["os"], "name", "posix"), patch.object(globals_["sys"], "platform", "darwin"):
            for status, expected in [(0, True), (1, False)]:
                with patch.object(globals_["subprocess"], "run", return_value=SimpleNamespace(returncode=status)):
                    self.assertEqual(CLI["cargo_running"](1), expected)
            for failure in [FileNotFoundError("missing"), subprocess.TimeoutExpired("pgrep", 1)]:
                with patch.object(globals_["subprocess"], "run", side_effect=failure):
                    with self.assertRaises(type(failure)):
                        CLI["cargo_running"](1)
            with patch.object(globals_["subprocess"], "run", return_value=SimpleNamespace(returncode=2)):
                with self.assertRaisesRegex(RuntimeError, "Cannot establish"):
                    CLI["cargo_running"](1)

    def test_shipped_and_invalid_settings_and_external_target_refusal(self):
        original = (ROOT / "tools/build-budget.toml").read_text(encoding="utf-8")
        cap, keep, entries, timeout = CLI["cache_policy"](ROOT / "tools/build-budget.toml")
        self.assertTrue(cap > keep > 0 and entries > 0 and timeout > 0)
        with tempfile.TemporaryDirectory() as folder:
            settings = Path(folder) / "settings.toml"
            for bad in ['keep_gb = nan', 'keep_gb = 8', 'keep_gb = true']:
                settings.write_text(original.replace('keep_gb = 6', bad), encoding="utf-8")
                with self.assertRaises(ValueError):
                    CLI["cache_policy"](settings)
            with patch.dict(os.environ, {"CARGO_TARGET_DIR": folder}), redirect_stderr(io.StringIO()) as error:
                self.assertEqual(CLI["main"](["--dry-run"]), 2)
                self.assertIn("external targets preserved", error.getvalue())
            self.assertFalse((Path(folder) / "debug").exists())

    def test_external_cargo_target_with_its_marker_is_trimmed_and_others_refused(self):
        # A CARGO_TARGET_DIR elsewhere is a Cargo target when Cargo's own marker is there.
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        external = Path(temp.name) / "elsewhere-target"
        (external / "debug/deps").mkdir(parents=True)
        (external / "CACHEDIR.TAG").write_text("Signature: 8a477f597d28d172789f06886806bc55\n")
        self.assertEqual(CLI["cargo_target"](external), external.resolve())
        stranger = Path(temp.name) / "not-a-target"
        stranger.mkdir()
        with self.assertRaisesRegex(ValueError, "external targets preserved"):
            CLI["cargo_target"](stranger)
        with redirect_stderr(io.StringIO()) as error:
            status = CLI["main"](["--dry-run", "--target", str(stranger), "--target", str(external)])
        # One refused target fails the run without stopping the others.
        self.assertEqual(status, 2)
        self.assertIn(str(stranger), error.getvalue())

    def test_a_held_lock_on_this_target_refuses_and_another_targets_build_does_not(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        target = Path(temp.name) / "target"
        (target / "debug").mkdir(parents=True)
        lock = target / "debug/.cargo-lock"
        lock.touch()
        other = Path(temp.name) / "other-target"
        (other / "debug").mkdir(parents=True)
        other_lock = other / "debug/.cargo-lock"
        other_lock.touch()
        self.assertFalse(CLI["target_busy"](target))
        with STORAGE["lease"](other_lock):
            # Another target's build is running: this one is still free to trim.
            self.assertFalse(CLI["target_busy"](target))
        with STORAGE["lease"](lock):
            self.assertTrue(CLI["target_busy"](target))


if __name__ == "__main__":
    unittest.main()
