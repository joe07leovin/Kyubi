"""An upgrade that replaces the program replaces its adapters too: the installers' own command,
`kyubi adapters bundled --set`, run after the program changed, installs the bundled bytes of an
adapter already installed with other bytes of the same version, and `kyubi run` says so until
it is run. The path every installer takes (Windows kyubi.nsi, macOS postinstall, Linux
choose-role.sh all run `adapters bundled --set` on every install and upgrade)."""
import os
import shutil
import subprocess
import tempfile
import time
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ADAPTER = "native-mqtt-in"


def registry(state: Path) -> list:
    """The installed packages as the registry keeps them."""
    path = state / "adapter-packages" / "installed.toml"
    return tomllib.loads(path.read_text(encoding="utf-8")).get("packages", [])


class BundledUpgrade(unittest.TestCase):
    def test_set_after_an_upgrade_replaces_the_installed_bytes_and_run_says_until_then(self):
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        subprocess.run(["cargo", "build", "--locked", "-p", "kyubi-bin", "-p", ADAPTER],
                       cwd=ROOT, check=True)
        suffix = ".exe" if os.name == "nt" else ""
        python = "python3" if os.name != "nt" else "python"
        with tempfile.TemporaryDirectory(prefix="kyubi-upgrade-") as work:
            work = Path(work)
            program = work / "program"
            program.mkdir()
            kyubi = program / ("kyubi" + suffix)
            shutil.copy2(target / "debug" / ("kyubi" + suffix), kyubi)

            def package(built: Path):
                shutil.rmtree(program / "adapters", ignore_errors=True)
                subprocess.run([python, str(ROOT / "tools/package_adapters.py"), "--only", ADAPTER,
                                "--out", str(program / "adapters"), "--built", str(built)],
                               cwd=ROOT, check=True, capture_output=True)

            package(target / "debug")
            site = work / "site"
            (site / "raw").mkdir(parents=True)
            config = site / "kyubi.toml"
            config.write_text("[edge]\nid = 'upgrade'\n"
                              f"state_dir = {str(site / 'state')!r}\nlog_dir = {str(site / 'raw')!r}\n"
                              .replace("\\", "/"), encoding="utf-8")
            state = site / "state"
            env = dict(os.environ, XDG_CONFIG_HOME=str(work / "home"), APPDATA=str(work / "home"))
            bundled = [str(kyubi), "--config", str(config), "adapters", "bundled", "--set", ADAPTER]
            done = subprocess.run(bundled, capture_output=True, text=True, env=env)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertIn(f"installed {ADAPTER}", done.stdout)
            before = [p for p in registry(state) if p["manifest"]["id"] == ADAPTER]
            self.assertEqual(len(before), 1)

            # The upgrade: a new program brings other bytes of the same adapter and version.
            rebuilt = work / "rebuilt"
            rebuilt.mkdir()
            binary = ADAPTER + suffix
            shutil.copy2(target / "debug" / binary, rebuilt / binary)
            with open(rebuilt / binary, "ab") as grown:
                grown.write(b"\0a newer build")
            package(rebuilt)

            # Until the adapters are set again, every start says which differs and what to run.
            run = subprocess.Popen([str(kyubi), "--config", str(config), "run"],
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)
            try:
                said = ""
                end = time.monotonic() + 60
                while time.monotonic() < end and "differs from the bundled" not in said:
                    line = run.stderr.readline()
                    if not line and run.poll() is not None:
                        break
                    said += line
            finally:
                run.kill()
                run.communicate()
            self.assertIn(f"installed {ADAPTER}", said)
            self.assertIn("differs from the bundled", said)
            self.assertIn("adapters bundled --set", said)

            # The installers' command replaces it: the registry pins the new bytes, the same
            # version, and that is what a run starts.
            done = subprocess.run(bundled, capture_output=True, text=True, env=env)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertIn(f"replaced {ADAPTER}", done.stdout)
            after = [p for p in registry(state) if p["manifest"]["id"] == ADAPTER]
            self.assertEqual(len(after), 1, after)
            self.assertNotEqual(after[0]["digest"], before[0]["digest"])
            self.assertEqual(after[0]["manifest"]["version"], before[0]["manifest"]["version"])
            installed = state / "adapter-packages" / "objects" / after[0]["digest"] / binary
            self.assertEqual(installed.read_bytes(), (rebuilt / binary).read_bytes())
            # Set again: nothing left to replace.
            done = subprocess.run(bundled, capture_output=True, text=True, env=env)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertNotIn("replaced", done.stdout)


if __name__ == "__main__":
    unittest.main()
