"""Focused preflight regressions; no compilers, installs or global env mutations."""
from pathlib import Path
import runpy
import tempfile
import unittest
import os
from types import SimpleNamespace
from unittest.mock import patch

SCRIPT = Path(__file__).with_name("build_setup.py")


class BuildSetup(unittest.TestCase):
    def test_old_python_relaunches_with_a_compatible_interpreter_and_preserves_arguments(self):
        runtime = runpy.run_path(str(SCRIPT.with_name("python_runtime.py")))
        with patch.object(runtime["sys"], "version_info", (3, 8)), \
             patch.dict(runtime["ensure"].__globals__, candidates=lambda: iter([["old"], ["compatible"]])), \
             patch("subprocess.run", side_effect=[SimpleNamespace(returncode=1), SimpleNamespace(returncode=0)]), \
             patch("subprocess.call", return_value=7) as execute:
            with self.assertRaises(SystemExit) as result:
                runtime["ensure"]()
            self.assertEqual(result.exception.code, 7)
            self.assertEqual(execute.call_args.args[0], ["compatible"] + runtime["sys"].argv)

    def test_no_compatible_python_names_the_prerequisite(self):
        runtime = runpy.run_path(str(SCRIPT.with_name("python_runtime.py")))
        with patch.object(runtime["sys"], "version_info", (3, 8)), \
             patch.dict(runtime["ensure"].__globals__, candidates=lambda: iter([])):
            with self.assertRaisesRegex(SystemExit, "KYUBI_TEST_PLUGIN_PYTHON"):
                runtime["ensure"]()

    @unittest.skipUnless(os.name == "nt", "Windows environment-name semantics")
    def test_compiler_path_cannot_shadow_child_path(self):
        setup = runpy.run_path(str(SCRIPT))
        with tempfile.TemporaryDirectory() as root:
            compiler = Path(root) / "compiler.cmd"
            compiler.touch()
            policy = {"windows": {"compilers": [{"path": str(compiler), "generator": "fixture"}],
                                  "paths": []}, "environment": {}, "tools": {}}
            with patch.dict(setup["environment"].__globals__, {"POLICY": policy}), \
                 patch("subprocess.run", return_value=SimpleNamespace(stdout="Path=compiler-path\n", returncode=0)):
                env = setup["environment"]()
            self.assertNotIn("Path", env)
            self.assertEqual(env["PATH"], "compiler-path")

    def test_python_child_uses_the_checked_interpreter(self):
        setup = runpy.run_path(str(SCRIPT))
        with patch.dict(setup["main"].__globals__, {"environment": lambda *_: {"PATH": ""}}), \
             patch.object(setup["sys"], "argv", [str(SCRIPT), "--", "python", "-V"]), \
             patch("subprocess.call", return_value=0) as execute:
            self.assertEqual(setup["main"](), 0)
            self.assertEqual(execute.call_args.args[0][0], setup["sys"].executable)

    def test_missing_tools_are_named_before_a_build_starts(self):
        setup = runpy.run_path(str(SCRIPT))
        with patch("shutil.which", return_value=None):
            with self.assertRaisesRegex(RuntimeError, "Missing build tool"):
                setup["environment"]()

    def test_prior_task_and_temporary_tools_are_not_a_build_dependency(self):
        setup = runpy.run_path(str(SCRIPT))
        with tempfile.TemporaryDirectory() as root:
            with patch.dict(setup["os"].environ, {"TEMP": root}):
                self.assertTrue(setup["temporary_tool"](Path(root) / "cmake.exe"))
        self.assertTrue(setup["temporary_tool"](SCRIPT.parents[1] / "target/task-017-cmake/bin/cmake.exe"))
        self.assertFalse(setup["temporary_tool"](SCRIPT.parents[1] / ".build-tools/cmake/bin/cmake.exe"))

    @unittest.skipIf(os.name == "nt", "Linux linker and POSIX file limits")
    def test_host_settings_reach_only_the_environment_and_only_on_linux(self):
        setup = runpy.run_path(str(SCRIPT))
        host = {"linker": "mold", "link_threads": 3, "jobs": 6, "split_debuginfo": "unpacked",
                "sccache_dir": "~/c", "sccache_gb": 20}
        env = {"PATH": "x"}
        triple = SimpleNamespace(stdout="host: x86_64-unknown-linux-gnu\n", returncode=0)
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"HOME": home}), \
                patch.object(setup["sys"], "platform", "linux"), patch("subprocess.run", return_value=triple), \
                patch("shutil.which", side_effect=lambda name, path=None: "/bin/" + name if name in ("mold", "ld.mold") else None):
            setup["host_environment"](env, host)
        flags = env["CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS"]
        self.assertIn("-fuse-ld=mold", flags)
        self.assertIn("--thread-count=3", flags)
        self.assertEqual((env["CARGO_BUILD_JOBS"], env["CARGO_PROFILE_DEV_SPLIT_DEBUGINFO"], env["SCCACHE_CACHE_SIZE"]),
                         ("6", "unpacked", "20G"))
        for platform in ("darwin", "win32"):
            other = {"PATH": "x"}
            with patch.object(setup["sys"], "platform", platform):
                setup["host_environment"](other, host)
            self.assertFalse([key for key in other if key.endswith("RUSTFLAGS") or "SPLIT" in key], platform)

    @unittest.skipIf(os.name == "nt", "Linux linker and POSIX file limits")
    def test_a_linker_and_sccache_outside_path_are_found_in_tool_dirs_or_the_build_fails(self):
        setup = runpy.run_path(str(SCRIPT))
        triple = SimpleNamespace(stdout="host: x86_64-unknown-linux-gnu\n", returncode=0)
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"HOME": home}):
            tools = Path(home) / "tools/bin"
            tools.mkdir(parents=True)
            for name in ("mold", "sccache"):
                (tools / name).write_text("#!/bin/sh\n")
                (tools / name).chmod(0o755)
            host = {"name": "t", "linker": "mold", "tool_dirs": ["~/tools/bin"],
                    "linker_shim_dir": "~/shims", "sccache_dir": "~/c"}
            env = {"PATH": "/nonexistent"}
            with patch.object(setup["sys"], "platform", "linux"), patch("subprocess.run", return_value=triple):
                setup["host_environment"](env, host)
            flags = env["CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS"]
            shim = Path(home) / "shims/mold"
            self.assertIn(f"-Clink-arg=-B{shim}", flags)
            self.assertEqual(os.readlink(shim / "ld.mold"), str(tools / "mold"))
            self.assertEqual(setup["find_tool"]("sccache", env, host), str(tools / "sccache"))
            # Without the folder named, the linker is missing and the build says so.
            for broken in ({**host, "tool_dirs": []}, {**host, "tool_dirs": ["~/nowhere"]}):
                with patch.object(setup["sys"], "platform", "linux"), patch("subprocess.run", return_value=triple):
                    with self.assertRaisesRegex(RuntimeError, "Missing build tool: the linker"):
                        setup["host_environment"]({"PATH": "/nonexistent"}, broken)

    @unittest.skipIf(os.name == "nt", "Linux linker and POSIX file limits")
    def test_an_ordinary_file_where_the_linker_link_goes_is_a_clear_error_and_kept(self):
        setup = runpy.run_path(str(SCRIPT))
        triple = SimpleNamespace(stdout="host: x86_64-unknown-linux-gnu\n", returncode=0)
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"HOME": home}):
            tools = Path(home) / "tools/bin"
            tools.mkdir(parents=True)
            (tools / "mold").write_text("#!/bin/sh\n")
            (tools / "mold").chmod(0o755)
            occupied = Path(home) / "shims/mold/ld.mold"
            occupied.parent.mkdir(parents=True)
            occupied.write_text("mine")
            host = {"name": "t", "linker": "mold", "tool_dirs": ["~/tools/bin"], "linker_shim_dir": "~/shims"}
            with patch.object(setup["sys"], "platform", "linux"), patch("subprocess.run", return_value=triple):
                with self.assertRaisesRegex(RuntimeError, "Missing build tool: .*ld.mold is a file"):
                    setup["host_environment"]({"PATH": "/nonexistent"}, host)
            self.assertEqual(occupied.read_text(), "mine")

    @unittest.skipIf(os.name == "nt", "flock slots")
    def test_two_slots_hold_two_builds_and_a_third_waits_then_fails(self):
        setup = runpy.run_path(str(SCRIPT))
        with tempfile.TemporaryDirectory() as root:
            host = {"slots_dir": root, "concurrent_builds": 2}
            first, second = {}, {}
            with setup["build_slot"](host, first):
                with setup["build_slot"](host, second):
                    self.assertEqual({Path(first["CARGO_TARGET_DIR"]).name, Path(second["CARGO_TARGET_DIR"]).name},
                                     {"slot-1", "slot-2"})
                    with self.assertRaisesRegex(RuntimeError, "busy"):
                        with setup["build_slot"](host, {}, wait_seconds=0, poll_seconds=0):
                            pass
            again = {}
            with setup["build_slot"](host, again):
                self.assertEqual(Path(again["CARGO_TARGET_DIR"]).name, "slot-1")
            own = {"CARGO_TARGET_DIR": "mine"}
            with setup["build_slot"](host, own):
                self.assertEqual(own["CARGO_TARGET_DIR"], "mine")

    @unittest.skipIf(os.name == "nt", "POSIX file limits")
    def test_a_file_limit_below_the_floor_that_cannot_be_raised_refuses(self):
        setup = runpy.run_path(str(SCRIPT))
        import resource
        with patch("resource.getrlimit", return_value=(256, 256)), patch("resource.setrlimit"):
            with self.assertRaisesRegex(RuntimeError, "8192"):
                setup["open_files"]()
        with patch("resource.getrlimit", side_effect=[(256, resource.RLIM_INFINITY), (65536, resource.RLIM_INFINITY)]),              patch("resource.setrlimit") as raised:
            setup["open_files"]()
            self.assertEqual(raised.call_args.args[1][0], 8192)


if __name__ == "__main__":
    unittest.main()
