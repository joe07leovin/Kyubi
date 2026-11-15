"""The load tool must retain failures and release its owned workers."""
import json
import ctypes
from pathlib import Path
import runpy
import tempfile
import tomllib
import unittest
from unittest.mock import Mock, patch
import contextlib
import io

RUN = runpy.run_path(str(Path(__file__).with_name("repeat-load.py")))

class Repeat(unittest.TestCase):
    def test_windows_power_request_is_released_on_failure(self):
        state = Mock(return_value=0x80000000)
        library = Mock(SetThreadExecutionState=state)
        with patch.object(RUN["os"], "name", "nt"), patch("ctypes.WinDLL", return_value=library, create=True):
            with self.assertRaisesRegex(RuntimeError, "fixture failure"):
                with RUN["awake"](True):
                    raise RuntimeError("fixture failure")
        self.assertEqual([call.args[0] for call in state.call_args_list], [0x80000001, 0x80000000])

    def test_windows_power_request_restores_the_callers_existing_request(self):
        state = Mock(return_value=0x80000001)
        library = Mock(SetThreadExecutionState=state)
        with patch.object(RUN["os"], "name", "nt"), patch("ctypes.WinDLL", return_value=library, create=True):
            with RUN["awake"](True):
                pass
        self.assertEqual([call.args[0] for call in state.call_args_list], [0x80000001, 0x80000001])

    def test_nonfinite_deadline_is_refused_before_any_process_or_evidence(self):
        policy = tomllib.loads(Path(__file__).with_name("repeat-load.toml").read_text())
        policy["run_timeout_seconds"] = float("inf")
        evidence = Mock(side_effect=AssertionError("Invalid policy created evidence"))
        shared = dict(RUN["SMOKE"], STORAGE={"Evidence":evidence})
        with patch.dict(RUN["run"].__globals__, SMOKE=shared):
            with self.assertRaisesRegex(ValueError, "Invalid load/time budget"):
                RUN["run"](policy, next(iter(policy["case"])), False)
        evidence.assert_not_called()

    def test_failed_runs_are_all_kept_and_workers_stop(self):
        self.exercise(False)

    def test_deadline_is_failure_and_releases_workers(self):
        self.exercise(True)

    def test_load_exit_during_last_run_cannot_report_a_pass(self):
        self.exercise(False, True)

    def exercise(self, timed_out, load_exit=False):
        processes = []
        with tempfile.TemporaryDirectory() as directory:
            class Evidence:
                path = Path(directory)
                def enforce(self): pass
                def finish(self, success):
                    self.success = success
            class Process:
                def __init__(self, status): self.status = status
                def poll(self): return self.status
            class Owned:
                def __init__(self, argv, path):
                    self.path = path
                    self.output = path.open("wb")
                    self.worker = "--worker" in argv
                    self.process = Process(None if self.worker else (0 if load_exit else 1))
                    self.stopped = False
                    if self.worker:
                        kind = argv[argv.index("--worker") + 1]
                        (Evidence.path / (kind + ".ready")).touch()
                    else:
                        self.output.write(b"first failing output")
                    processes.append(self)
                def stop(self):
                    self.stopped = True
                    self.output.close()
                    if load_exit and not self.worker:
                        processes[0].process.status = 1
            policy = dict(runs=1 if load_exit else 2, prevent_sleep=True, cpu_workers=1, cpu_duty=0.5, cpu_period_seconds=1,
                          cpu_block_bytes=1, disk_block_bytes=1, disk_pause_seconds=1,
                          run_timeout_seconds=1, poll_seconds=0.01, ready_timeout_seconds=1,
                          output_preview_bytes=100, path="fixture.toml",
                          case={"fixture":dict(command=["inert"] )})
            shared = dict(RUN["SMOKE"], Owned=Owned, STORAGE={"Evidence":Evidence})
            output = io.StringIO()
            @contextlib.contextmanager
            def awake(enabled):
                self.assertTrue(enabled)
                try:
                    yield
                finally:
                    self.assertTrue(all(p.stopped for p in processes), "Power request ended before owned cleanup")
            overrides = dict(SMOKE=shared, awake=awake)
            if timed_out:
                overrides["wait"] = lambda *args: None
            with patch.dict(RUN["run"].__globals__, overrides), contextlib.redirect_stdout(output):
                if load_exit:
                    with self.assertRaisesRegex(RuntimeError, "Load worker exited"):
                        RUN["run"](policy, "fixture", False)
                else:
                    self.assertEqual(RUN["run"](policy, "fixture", False), 1)
            self.assertTrue(all(p.stopped for p in processes))
            if load_exit:
                self.assertFalse((Evidence.path / "result.json").exists())
                self.assertTrue((Evidence.path / "run-1.log").exists())
                return
            result = json.loads((Evidence.path / "result.json").read_text())
            self.assertEqual((result["runs"], result["failures"]), (2, 2))
            self.assertEqual(result["first_failure"]["timed_out"], timed_out)
            self.assertIn("first failing output", output.getvalue())
            self.assertTrue(all(Path(row["output"]).exists() for row in result["results"]))

if __name__ == "__main__": unittest.main()
