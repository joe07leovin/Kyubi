"""Build budgets: the cache is kept when the next build fits, stale parts go first, a running
build is never cleaned under, and budgets fail plainly."""
from pathlib import Path
import os
import runpy
import subprocess
import sys
import tempfile
import unittest

BUDGET = runpy.run_path(str(Path(__file__).with_name("build_budget.py")))
GB = 1024 ** 3
VALUES = {"reserve_gb": 2, "warm_build_gb": 3, "cold_build_gb": 12, "max_target_gb": 8,
          "max_merge_minutes": 30, "max_release_minutes": 15}


def disk(free_gb):
    """A fake free-disk function: the real disk is never asked."""
    return lambda _path: int(free_gb * GB)


def sparse(path: Path, gb: float):
    """A file that counts `gb` toward the target's size without using disk."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as handle:
        handle.truncate(int(gb * GB))


def profile(target: Path, name: str, deps_gb: float, incremental_gb: float = 0.0) -> Path:
    folder = target / name
    (folder / ".fingerprint").mkdir(parents=True, exist_ok=True)
    (folder / ".cargo-lock").touch()
    sparse(folder / "deps" / "artifact", deps_gb)
    if incremental_gb:
        sparse(folder / "incremental" / "cache", incremental_gb)
    return folder


class BuildBudget(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.target = Path(self.root.name) / "target"
        self.target.mkdir()
        self.said = []

    def tearDown(self):
        self.root.cleanup()

    def clean(self, free_gb, building, **kw):
        return BUDGET["clean_if_low"](self.target, VALUES, self.said.append, profile=building,
                                      free=disk(free_gb), **kw)

    def test_17_gb_free_with_an_11_gb_target_keeps_release(self):
        profile(self.target, "release", 9, 1)
        profile(self.target, "debug", 1)
        self.assertFalse(self.clean(17, "release"))
        self.assertTrue((self.target / "release" / "deps" / "artifact").exists())
        self.assertTrue((self.target / "release" / "incremental").exists())
        self.assertTrue((self.target / "debug").exists())
        self.assertIn("cache kept", self.said[-1])

    def test_stale_profiles_go_first_and_the_building_profile_stays(self):
        profile(self.target, "release", 6)
        profile(self.target, "debug", 4, 2)
        # 1 GB free, a warm release build needs 5: the debug incremental (2) and debug (4) go.
        self.assertTrue(self.clean(1, "release"))
        self.assertFalse((self.target / "debug").exists())
        self.assertTrue((self.target / "release" / "deps" / "artifact").exists())
        self.assertIn("incremental cache of the debug profile", self.said[0])
        self.assertIn("the debug profile, not building now", self.said[1])

    def test_only_what_is_needed_goes(self):
        profile(self.target, "release", 6)
        profile(self.target, "debug", 4, 3)
        # 3 GB free, needs 5: the debug incremental cache (3) is enough; debug itself stays.
        self.assertTrue(self.clean(3, "release"))
        self.assertFalse((self.target / "debug" / "incremental").exists())
        self.assertTrue((self.target / "debug" / "deps" / "artifact").exists())

    def test_a_tiny_disk_still_cleans_and_says_why(self):
        profile(self.target, "release", 1, 0.5)
        self.assertTrue(self.clean(0.2, "release"))
        self.assertFalse((self.target / "release").exists())
        self.assertTrue(any("cannot hold its build otherwise" in line for line in self.said))
        self.assertIn("may run out of disk", self.said[-1])

    def test_a_cold_build_needs_more_room_than_a_warm_one(self):
        profile(self.target, "debug", 2)
        # 10 GB free: a warm debug build (5) fits; a cold release build (14) does not.
        self.assertFalse(self.clean(10, "debug"))
        self.assertTrue(self.clean(10, "release"))
        self.assertFalse((self.target / "debug").exists())

    def test_a_held_lock_means_nothing_is_removed(self):
        if os.name == "nt":
            self.skipTest("the lock is held through flock here; Windows locks are tested on Windows")
        profile(self.target, "release", 1)
        lock = profile(self.target, "debug", 4) / ".cargo-lock"
        holder = subprocess.Popen(
            [sys.executable, "-c",
             "import fcntl,sys,time;f=open(sys.argv[1],'a');fcntl.flock(f,fcntl.LOCK_EX);"
             "print('held',flush=True);time.sleep(60)", str(lock)],
            stdout=subprocess.PIPE, text=True)
        try:
            self.assertEqual(holder.stdout.readline().strip(), "held")
            self.assertFalse(self.clean(0.1, "release"))
            self.assertTrue((self.target / "debug" / "deps" / "artifact").exists())
            self.assertIn("a cargo build is running", self.said[-1])
        finally:
            holder.kill()
            holder.wait()

    def test_a_dry_run_says_what_would_go_and_removes_nothing(self):
        profile(self.target, "debug", 4)
        profile(self.target, "release", 1)
        self.assertTrue(self.clean(0.1, "release", dry_run=True))
        self.assertTrue((self.target / "debug" / "deps" / "artifact").exists())
        self.assertIn("would remove", self.said[0])

    def test_a_folder_that_is_not_a_cargo_target_is_never_removed(self):
        other = Path(self.root.name) / "documents"
        other.mkdir()
        said = []
        self.assertFalse(BUDGET["clean_if_low"](other, VALUES, said.append, free=disk(0)))
        self.assertTrue(other.exists())
        self.assertIn("not cleaned", said[0])

    def test_the_profile_a_command_builds(self):
        of = BUDGET["profile_of"]
        self.assertEqual(of(["cargo", "build", "--release", "-p", "kyubi-bin"]), "release")
        self.assertEqual(of(["cargo", "test", "--workspace"]), "debug")
        self.assertEqual(of(["cargo", "build", "--profile", "dist"]), "dist")
        self.assertEqual(of(["cargo", "build", "--profile=dev"]), "debug")

    def test_budgets_name_what_was_exceeded(self):
        profile(self.target, "debug", 0.001)
        small = dict(VALUES, max_target_gb=0)
        broken = BUDGET["check"]("merge", 31, self.target, small)
        self.assertEqual(len(broken), 2)
        self.assertIn("max_merge_minutes 30", broken[1])
        self.assertEqual(BUDGET["check"]("release", 14.9, self.target, VALUES), [])

    def test_shipped_settings_are_valid(self):
        values = BUDGET["settings"]()
        self.assertEqual(values["max_target_gb"], 8)
        self.assertLess(values["reserve_gb"] + values["warm_build_gb"], 17,
                        "a laptop with 17 GB free must keep a built release cache")

    def test_a_host_is_a_named_table_and_never_a_path(self):
        self.assertEqual(BUDGET["host_settings"]({}), {})
        server = BUDGET["host_settings"]({"KYUBI_BUILD_HOST": "server"})
        self.assertEqual((server["concurrent_builds"], server["jobs"], server["link_threads"]), (2, 6, 3))
        for name in ("../server", "server/x", "nowhere"):
            with self.assertRaises(ValueError):
                BUDGET["host_settings"]({"KYUBI_BUILD_HOST": name})

    def test_host_settings_that_could_not_work_are_refused(self):
        bad = {"linker": "gold", "jobs": 0, "open_files": 256, "link_threads": "3"}
        for key, value in bad.items():
            with tempfile.TemporaryDirectory() as root:
                path = Path(root) / "budget.toml"
                path.write_text(f"[hosts.x]\n{key} = {value!r}\n".replace("'", '"'), encoding="utf-8")
                with self.assertRaises(ValueError, msg=key):
                    BUDGET["host_settings"]({"KYUBI_BUILD_HOST": "x"}, path)
        for table in ('linker = "mold"\n', 'linker = "mold"\nlinker_shim_dir = 3\n'):
            with tempfile.TemporaryDirectory() as root:
                path = Path(root) / "budget.toml"
                path.write_text("[hosts.x]\n" + table, encoding="utf-8")
                with self.assertRaises(ValueError, msg=table):
                    BUDGET["host_settings"]({"KYUBI_BUILD_HOST": "x"}, path)
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "budget.toml"
            path.write_text('[hosts.x]\nlinker = "mold"\nlinker_shim_dir = "~/s"\n', encoding="utf-8")
            self.assertEqual(BUDGET["host_settings"]({"KYUBI_BUILD_HOST": "x"}, path)["linker_shim_dir"], "~/s")
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "budget.toml"
            path.write_text("[hosts.x]\nconcurrent_builds = 2\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                BUDGET["host_settings"]({"KYUBI_BUILD_HOST": "x"}, path)


if __name__ == "__main__":
    unittest.main()
