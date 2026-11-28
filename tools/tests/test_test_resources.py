"""Real process admission tests, no Cargo or plant/network services required."""
from __future__ import annotations
import contextlib
import errno
import functools
import io
import json
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import affected
import test_resources as resources

# The actual pre-fix driver, not a duplicate implementation or weakened fixture.
BEFORE = "32b81fb3"
DRIVER = r"""
import functools,runpy,sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
import test_resources as resources
source=Path(sys.argv[2]).read_text(encoding='utf-8')
ns={'__file__':str(Path(sys.argv[1])/'affected.py'),'__name__':'fixture_driver','__package__':''}
exec(compile(source,ns['__file__'],'exec'),ns)
ns['ROOT']=Path(sys.argv[4])
ns['phase']=functools.partial(resources.phase,policy_file=Path(sys.argv[3]))
raise SystemExit(0 if ns['step'](sys.argv[5],[sys.executable,'-c',sys.argv[6]]) else 1)
"""
HOLDER = r"""
import sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
from test_resources import phase
with phase('tests',Path(sys.argv[2])):
 print('HOLDER ENTERED',flush=True)
 sys.stdin.readline()
"""


class NetworkAdmission(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="kyubi-check-resources-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.lock = self.root / "shared.lock"
        self.policy = self.root / "policy.toml"
        self.write_policy()
        self.source = self.root / "driver.py"
        self.source.write_text((ROOT / "tools/affected.py").read_text(encoding="utf-8"), encoding="utf-8")

    def write_policy(self, **changes):
        values = dict(lock_file=str(self.lock), wait_seconds=10, poll_seconds=0.01,
                      parallel_steps=["fmt", "clippy"])
        values.update(changes)
        self.policy.write_text("[test_resources]\n" + "".join(
            f"{name} = {json.dumps(value)}\n" for name, value in values.items()), encoding="utf-8")

    def start(self, command):
        process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   stderr=subprocess.STDOUT, text=True, encoding="utf-8")
        self.addCleanup(self.stop, process)
        output = queue.Queue()
        def read():
            for line in process.stdout:
                output.put(line.rstrip())
            output.put(None)
        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        self.addCleanup(reader.join, 10)
        return process, output

    @staticmethod
    def stop(process):
        if process.poll() is None:
            # Closing stdin releases the disposable worker's handshake; no orphan child.
            process.stdin.close()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=10)
        if process.stdin and not process.stdin.closed:
            process.stdin.close()
        process.stdout.close()

    @staticmethod
    def until(output, prefixes):
        lines = []
        while True:
            line = output.get(timeout=10)
            if line is None:
                raise AssertionError(f"worker exited before handshake: {lines}")
            lines.append(line)
            if any(line.startswith(prefix) for prefix in prefixes):
                return line

    def driver(self, label, hold=False, status=0, title="tests", source=None):
        directory = self.root / label
        directory.mkdir(exist_ok=True)
        marker = directory / "entered"
        worker = ("from pathlib import Path;import sys\n"
                  f"with Path({str(marker)!r}).open('a',encoding='utf-8') as receipt:\n"
                  " receipt.write('entered\\n')\n"
                  f"print('WORKENTER {label}',flush=True)\n" +
                  ("sys.stdin.readline()\n" if hold else "") + f"raise SystemExit({status})")
        process, output = self.start([sys.executable, "-c", DRIVER, str(ROOT / "tools"),
            str(source or self.source), str(self.policy), str(directory), title, worker])
        return process, output, marker

    def prove_serial(self, source=None, second_phase="tests"):
        first, messages, _ = self.driver("left", hold=True, source=source)
        self.until(messages, ["WORKENTER left"])
        second, messages, marker = self.driver("right", source=source, title=second_phase)
        observed = self.until(messages, ["Waiting for shared network-test lease:", "WORKENTER right"])
        try:
            self.assertTrue(observed.startswith("Waiting for"), observed)
            self.assertFalse(marker.exists(), "second checkout ran a network-capable command concurrently")
        finally:
            first.stdin.write("release\n")
            first.stdin.flush()
        self.assertEqual(first.wait(timeout=10), 0)
        self.assertEqual(second.wait(timeout=10), 0)
        self.assertTrue(marker.exists())

    def test_actual_driver_excludes_network_checks_across_two_checkouts(self):
        self.prove_serial()

    def test_web_and_external_checks_share_the_same_network_budget(self):
        self.prove_serial(second_phase="web")

    def test_same_concurrency_assertion_fails_on_actual_old_driver(self):
        old = self.root / "old-driver.py"
        old.write_bytes(subprocess.check_output(["git", "show", BEFORE + ":tools/affected.py"], cwd=ROOT))
        with self.assertRaises(AssertionError):
            self.prove_serial(old)
        print("NEGATIVE CONTROL: actual old affected.step admits concurrent network phases")

    def test_compilation_can_run_while_another_checkout_tests(self):
        holder, messages = self.start([sys.executable, "-c", HOLDER, str(ROOT / "tools"), str(self.policy)])
        self.until(messages, ["HOLDER ENTERED"])
        for title in ["fmt", "clippy"]:
            worker, messages, marker = self.driver(title, title=title)
            self.until(messages, ["WORKENTER " + title])
            self.assertEqual(worker.wait(timeout=10), 0)
            self.assertTrue(marker.exists())
        holder.stdin.write("release\n")
        holder.stdin.flush()
        self.assertEqual(holder.wait(timeout=10), 0)

    def test_a_failed_command_runs_once_and_releases_its_lease(self):
        worker, messages, marker = self.driver("failed", status=23)
        self.until(messages, ["WORKENTER failed"])
        self.assertEqual(worker.wait(timeout=10), 1)
        self.assertEqual(marker.read_text(encoding="utf-8"), "entered\n")
        with resources.phase("tests", self.policy):
            pass

    def test_terminated_lease_owner_does_not_leave_a_stale_pid_lock(self):
        holder, messages = self.start([sys.executable, "-c", HOLDER, str(ROOT / "tools"), str(self.policy)])
        self.until(messages, ["HOLDER ENTERED"])
        holder.kill()
        holder.wait(timeout=10)
        with resources.phase("tests", self.policy):
            pass
        self.assertTrue(self.lock.exists(), "the shared lease inode must never be removed")

    def test_raised_or_cancelled_phase_releases_the_existing_native_lease(self):
        for error in [RuntimeError("fixture failed"), KeyboardInterrupt()]:
            with self.assertRaises(type(error)):
                with resources.phase("tests", self.policy):
                    raise error
            with resources.phase("tests", self.policy):
                pass

    def test_budget_exhaustion_refuses_without_running_or_retrying_a_test(self):
        self.write_policy(wait_seconds=0.02)
        with mock.patch.object(resources, "lease", side_effect=BlockingIOError(errno.EAGAIN, "busy")), \
             contextlib.redirect_stdout(io.StringIO()):
            entered = False
            with self.assertRaises(TimeoutError):
                with resources.phase("tests", self.policy):
                    entered = True
            self.assertFalse(entered)

    def test_invalid_policy_and_inaccessible_lease_fail_closed(self):
        for change in [dict(wait_seconds=True), dict(wait_seconds=0), dict(poll_seconds=-1),
                       dict(poll_seconds=11), dict(lock_file="checkout-local.lock"),
                       dict(parallel_steps="tests")]:
            self.write_policy(**change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                with resources.phase("tests", self.policy):
                    self.fail("invalid policy admitted a test")
        self.write_policy()
        with mock.patch.object(resources, "lease", side_effect=OSError(errno.EIO, "unavailable")), \
             self.assertRaises(OSError):
            with resources.phase("tests", self.policy):
                self.fail("failed lease admitted a test")

    def test_inaccessible_lock_file_refuses_without_spending_the_wait_budget(self):
        original = Path.open
        def checked_open(path, *args, **kwargs):
            if path == self.lock:
                raise PermissionError("fixture access refused")
            return original(path, *args, **kwargs)
        with mock.patch.object(Path, "open", checked_open), \
             mock.patch.object(resources, "lease") as native, \
             mock.patch.object(resources.time, "sleep") as sleep, \
             self.assertRaises(PermissionError):
            with resources.phase("tests", self.policy):
                self.fail("an inaccessible lease admitted work")
        native.assert_not_called()
        sleep.assert_not_called()

    def test_linked_lock_is_refused_before_native_acquisition(self):
        with mock.patch.object(Path, "is_symlink", return_value=True), \
             mock.patch.object(resources, "lease") as native, \
             self.assertRaises(ValueError):
            with resources.phase("tests", self.policy):
                self.fail("linked lease admitted work")
        native.assert_not_called()

    def test_many_phases_keep_one_lock_file_without_growing_state(self):
        identities = set()
        for _ in range(100):
            with resources.phase("tests", self.policy):
                identities.add(self.lock.stat().st_ino)
        self.assertEqual(len(identities), 1)
        self.assertEqual({p.name for p in self.root.iterdir()},
                         {"policy.toml", "driver.py", "shared.lock"})

    def test_actual_step_refuses_an_invalid_budget_without_starting_subprocess(self):
        self.write_policy(lock_file="per-checkout.lock")
        with mock.patch.object(affected, "phase", functools.partial(resources.phase, policy_file=self.policy)), \
             mock.patch.object(affected.subprocess, "run") as run, \
             contextlib.redirect_stdout(io.StringIO()):
            self.assertFalse(affected.step("tests", ["must-not-run"]))
            run.assert_not_called()

    def test_shipped_budget_is_shared_across_checkout_locations(self):
        policy, lock = resources.settings()
        self.assertTrue(lock.is_absolute())
        self.assertNotIn(str(ROOT), str(lock))
        self.assertEqual(set(policy["parallel_steps"]), {"fmt", "clippy"})
