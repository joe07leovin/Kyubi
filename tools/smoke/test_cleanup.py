"""Cleanup safety: prove foreign state and active work survive beside owned fixtures."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest
import uuid

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
STORAGE = runpy.run_path(str(HERE / "storage.py"))
TRIM = runpy.run_path(str(ROOT / "tools/trim_build.py"))


class ImageAdmission(unittest.TestCase):
    def test_unpinned_and_latest_images_are_refused_before_any_docker_command(self):
        runner = runpy.run_path(str(HERE / "run.py"))
        with tempfile.TemporaryDirectory() as folder:
            image_file = Path(folder) / "image.toml"
            case = {"id": "fixture", "requires_commands": ["docker"], "image_files": [str(image_file)]}
            for image in ("registry:5000/fixture", "fixture:latest", "fixture", "fixture@sha256:bad"):
                image_file.write_text('image = "' + image + '"')
                with self.assertRaisesRegex(RuntimeError, "exact tag"):
                    runner["validate_images"](case)
            image_file.write_text('image = "registry:5000/fixture:1.2.3"')
            runner["validate_images"](case)
            with self.assertRaisesRegex(RuntimeError, "image_files"):
                runner["validate_images"]({"id": "fixture", "requires_commands": ["docker"]})


class Cleanup(unittest.TestCase):
    def test_invalid_limits_refuse_cleanup_before_removing_evidence(self):
        with tempfile.TemporaryDirectory() as temporary:
            evidence = STORAGE["Evidence"](temporary)
            evidence.finish(False)
            for seconds, size in [(-1, 1), (float("nan"), 1), (1, 0), (1, -1), (1, "bad")]:
                with self.assertRaisesRegex(ValueError, "Evidence retention and size limits"):
                    STORAGE["expire"](seconds, temporary, size)
                self.assertTrue(evidence.path.exists())

    def test_size_budget_evicts_oldest_inactive_evidence_even_before_expiry(self):
        with tempfile.TemporaryDirectory() as temporary:
            old, new, active = [STORAGE["Evidence"](temporary) for _ in range(3)]
            for index, evidence in enumerate((old, new, active)):
                (evidence.path / "payload").write_bytes(bytes(1024))
                marker = evidence.path / ".smoke-owner.json"
                data = json.loads(marker.read_text())
                data["created"] = time.time() + index
                marker.write_text(json.dumps(data))
            old.finish(False)
            new.finish(False)
            try:
                size = lambda path: sum(info.st_size for _, directory, info in STORAGE["inventory"](path) if not directory)
                budget = size(new.path) + size(active.path)
                STORAGE["expire"](86400, temporary, budget)
                self.assertFalse(old.path.exists())
                self.assertTrue(new.path.exists())
                self.assertTrue(active.path.exists())
                with self.assertRaisesRegex(RuntimeError, "active or unreadable evidence was preserved"):
                    STORAGE["expire"](86400, temporary, 1)
                self.assertTrue(active.path.exists())
            finally:
                active.finish(True)

    def test_process_fault_proxy_observes_a_deep_marker_and_reaps_its_child(self):
        runner = runpy.run_path(str(HERE / "run.py"))
        with tempfile.TemporaryDirectory() as temporary:
            evidence = STORAGE["Evidence"](temporary)
            marker = evidence.path / ("deep-directory/" * 24) / "fault"
            STORAGE["native_path"](marker.parent).mkdir(parents=True)
            proxy = ROOT / "crates/kyubi-source-process/tests/fixtures/outage_proxy.py"
            child = runner["Owned"]([sys.executable, "-I", str(proxy), str(marker), "0.01", "1000",
                sys.executable, "-u", "-c", "import sys\nfor line in sys.stdin: print(line.strip(),flush=True)"],
                evidence.path / "proxy.log")
            try:
                child.process.stdin.write(b"ready\n")
                child.process.stdin.flush()
                until = time.monotonic() + 5
                while "ready" not in child.path.read_text():
                    self.assertIsNone(child.process.poll())
                    self.assertLess(time.monotonic(), until)
                    time.sleep(0.01)
                STORAGE["native_path"](marker).write_text("fault")
                self.assertEqual(child.process.wait(timeout=5), 1)
            finally:
                child.stop()
                evidence.finish(True)

    def test_standalone_main_exits_nonzero_for_lock_and_protected_limit(self):
        with tempfile.TemporaryDirectory() as temporary:
            # Production ROOT is canonical; macOS temp paths can use the /var alias.
            root = Path(temporary).resolve()
            target = root / "target"
            profile = target / "debug"
            profile.mkdir(parents=True)
            (profile / "foreign-artifact").write_text("protected dependency output")
            metadata = json.dumps({"target_directory": str(target), "packages": []})
            script = (
                "import runpy,json; from pathlib import Path; "
                f"m=runpy.run_path({str(ROOT / 'tools/trim_build.py')!r}); "
                "g=m['main'].__globals__; "
                f"g['ROOT']=Path({str(root)!r}); "
                f"g['subprocess'].check_output=lambda *a,**k:{metadata!r}.encode(); "
                "g['POLICY']=dict(build_limit_bytes=1,build_stale_seconds=1); m['main']()"
            )
            with STORAGE["lease"](profile / ".cargo-lock"):
                locked = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True)
            self.assertNotEqual(locked.returncode, 0)
            self.assertIn("Error", locked.stderr)
            limited = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True)
            self.assertNotEqual(limited.returncode, 0)
            self.assertIn("fresh and third-party artifacts were preserved", limited.stderr)
            self.assertTrue((profile / "foreign-artifact").exists())

    def test_success_removes_deep_paths(self):
        with tempfile.TemporaryDirectory() as temporary:
            evidence = STORAGE["Evidence"](temporary)
            path = evidence.path / ("deep-directory/" * 24)
            native = STORAGE["native_path"](path)
            native.mkdir(parents=True)
            (native / "evidence").write_text("owned deep path")
            evidence.finish(True)
            self.assertFalse(evidence.path.exists())

    def test_shared_rehearsal_context_removes_success_and_keeps_failed_evidence(self):
        with STORAGE["temporary_evidence"]("kyubi-cleanup-test-") as successful:
            (successful / "result").write_text("ok")
        self.assertFalse(successful.exists())
        failed = None
        try:
            with self.assertRaisesRegex(RuntimeError, "fixture failure"):
                with STORAGE["temporary_evidence"]("kyubi-cleanup-test-") as failed:
                    raise RuntimeError("fixture failure")
            self.assertTrue(failed.exists())
        finally:
            if failed is not None:
                import shutil
                shutil.rmtree(failed)

    def test_pass_removes_own_evidence_failure_retains_and_expiry_spares_foreign_and_active(self):
        with tempfile.TemporaryDirectory() as temporary:
            parent = Path(temporary)
            foreign = parent / "kyubi-smoke-foreign"
            foreign.mkdir()
            (foreign / "precious").write_text("foreign")
            (foreign / ".smoke-owner.json").write_text(json.dumps({
                "directory": foreign.name, "created": 0,
                "owner": "kyubi-smoke-" + uuid.uuid4().hex, "workspace": "another checkout",
            }))
            good = STORAGE["Evidence"](parent)
            (good.path / "log").write_text("success")
            good.finish(True)
            self.assertFalse(good.path.exists())
            failed = STORAGE["Evidence"](parent)
            (failed.path / "log").write_text("failure")
            failed.finish(False)
            self.assertTrue(failed.path.exists())
            active = STORAGE["Evidence"](parent)
            try:
                for evidence in (failed, active):
                    marker = evidence.path / ".smoke-owner.json"
                    data = json.loads(marker.read_text())
                    data["created"] = 0
                    marker.write_text(json.dumps(data))
                STORAGE["expire"](1, parent)
                self.assertFalse(failed.path.exists())
                self.assertTrue(active.path.exists())
                self.assertEqual((foreign / "precious").read_text(), "foreign")
            finally:
                active.finish(True)

    def test_trim_only_stale_workspace_artifacts_and_never_a_running_build(self):
        with tempfile.TemporaryDirectory() as temporary:
            target = Path(temporary) / "target"
            profile = target / "debug"
            fingerprint = profile / ".fingerprint"
            deps = profile / "deps"
            deps.mkdir(parents=True)
            groups = ["own-1111111111111111", "foreign-2222222222222222", "own-3333333333333333"]
            for name in groups:
                (fingerprint / name).mkdir(parents=True)
                f = fingerprint / name / "lib-own.json"
                f.write_text("{}")
                output = deps / ("lib" + name + ".rlib")
                output.write_bytes(b"x" * 128)
                if name != groups[-1]:
                    os.utime(f, (0, 0))
                    os.utime(output, (0, 0))
            metadata = [{"name": "own", "targets": [{"name": "own"}]}]
            public = profile / "libown.rlib"
            os.link(deps / "libown-1111111111111111.rlib", public)
            before = TRIM["size"](target)
            with STORAGE["lease"](profile / ".cargo-lock"):
                with self.assertRaises(OSError):
                    TRIM["trim"](target, metadata, before - 1, 1)
                self.assertTrue((deps / "libown-1111111111111111.rlib").exists())
            result = TRIM["trim"](target, metadata, before - 1, 1)
            self.assertLess(result["after"], before)
            self.assertFalse((fingerprint / groups[0]).exists())
            self.assertFalse(public.exists())
            self.assertTrue((deps / "libforeign-2222222222222222.rlib").exists())
            self.assertTrue((deps / "libown-3333333333333333.rlib").exists())
            with self.assertRaisesRegex(RuntimeError, "preserved"):
                TRIM["trim"](target, metadata, 1, 1)

    def test_link_to_foreign_folder_is_refused(self):
        with tempfile.TemporaryDirectory() as temporary:
            parent = Path(temporary)
            foreign = parent / "foreign"
            foreign.mkdir()
            own = parent / "own"
            own.mkdir()
            link = own / "linked"
            if os.name == "nt":
                # Junction creation needs no administrator or Developer Mode.
                subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(foreign)],
                               check=True, capture_output=True)
            else:
                link.symlink_to(foreign, target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "linked"):
                STORAGE["plain_tree"](own)
            self.assertTrue(foreign.exists())

    @unittest.skipUnless(os.environ.get("KYUBI_TEST_CLEANUP_DOCKER") == "1", "explicit Docker safety fixture")
    def test_container_cleanup_removes_own_anonymous_volume_and_preserves_foreign(self):
        def docker(*args):
            return subprocess.check_output(["docker", *args], text=True).strip()
        image = tomllib.loads((ROOT / "connectors/native-mqtt/smoke-broker.toml").read_text())["image"]
        owner = "kyubi-smoke-" + uuid.uuid4().hex
        foreign = owner + "-foreign"
        docker("volume", "create", foreign)
        try:
            docker("create", "--name", foreign, "--volume", foreign + ":/foreign", image)
            docker("create", "--name", owner, "--label", "kyubi.smoke=" + owner,
                   "--volume", "/owned", "--volume", foreign + ":/foreign", image)
            mounts = json.loads(docker("inspect", owner))[0]["Mounts"]
            anonymous = {m["Name"] for m in mounts if m["Type"] == "volume" and m["Name"] != foreign}
            self.assertTrue(anonymous)
            # A foreign container has no ownership label, even if its name is supplied.
            rejected = subprocess.run([sys.executable, str(HERE / "cleanup_container.py"), foreign],
                                      capture_output=True)
            self.assertNotEqual(rejected.returncode, 0)
            subprocess.run([sys.executable, str(HERE / "cleanup_container.py"), owner], check=True)
            volumes = set(docker("volume", "ls", "--quiet").splitlines())
            self.assertFalse(anonymous & volumes)
            self.assertIn(foreign, volumes)
            docker("inspect", foreign)
        finally:
            for name in (owner, foreign):
                subprocess.run(["docker", "rm", "-f", "-v", name], capture_output=True)
            docker("volume", "rm", foreign)


if __name__ == "__main__":
    unittest.main()
