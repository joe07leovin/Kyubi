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
            # Windows putenv removes an empty value from the native environment. Restoring
            # the real environ can therefore break later Git children even when its Python
            # mapping looks unchanged. This path-only fixture needs no process mutation.
            with patch.dict(setup["temporary_tool"].__globals__,
                            {"os": SimpleNamespace(environ={"TEMP": root})}):
                self.assertTrue(setup["temporary_tool"](Path(root) / "cmake.exe"))
        self.assertTrue(setup["temporary_tool"](SCRIPT.parents[1] / "target/task-017-cmake/bin/cmake.exe"))
        self.assertFalse(setup["temporary_tool"](SCRIPT.parents[1] / ".build-tools/cmake/bin/cmake.exe"))


if __name__ == "__main__":
    unittest.main()
