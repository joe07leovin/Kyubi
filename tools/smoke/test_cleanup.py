"""Cleanup safety: prove foreign state and active work survive beside owned fixtures."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import tomllib
import unittest
import uuid

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
STORAGE = runpy.run_path(str(HERE / "storage.py"))
TRIM = runpy.run_path(str(ROOT / "tools/trim_build.py"))


class Cleanup(unittest.TestCase):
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
