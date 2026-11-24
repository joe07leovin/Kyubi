"""The release packager: every connector card lands in the planned catalogue, from data only."""
import os
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

from tools import package_adapters

ROOT = Path(__file__).resolve().parents[2]


class PackageAdapters(unittest.TestCase):
    def test_every_card_lands_in_the_catalogue(self):
        planned = package_adapters.plan()
        landed = {p["card"].parent.name for p in planned} | {f.name for p in planned for f in p["profiles"]}
        cards = {c.parent.name for c in (ROOT / "connectors").glob("*/card.toml")}
        self.assertEqual(cards - landed, set())
        self.assertEqual(len({p["name"] for p in planned}), len(planned))

    def test_the_bundle_reports_which_must_ship_read_adapters_are_missing(self):
        """Modbus, OPC UA, MQTT/Sparkplug, S7 and SQL reads ship; EtherNet/IP and OPC DA are
        the ones still to build (packaging/must-ship.toml)."""
        missing = package_adapters.coverage(package_adapters.plan())
        self.assertEqual(missing, ["Rockwell EtherNet/IP (CIP)", "OPC DA (Windows)"])
        # A bundle with every package named is whole; without the Modbus read it is not.
        must = tomllib.loads((ROOT / "packaging/must-ship.toml").read_text())["read"]
        every = [{"name": n} for w in must for n in w["packages"]]
        self.assertEqual(package_adapters.coverage(every), [])
        without = [p for p in every if p["name"] != "native-modbus-read"]
        self.assertEqual(package_adapters.coverage(without), ["Modbus TCP and RTU"])
        said = subprocess.run(["python3", str(ROOT / "tools/package_adapters.py"), "--coverage"],
                              capture_output=True, text=True)
        self.assertEqual(said.returncode, 1)
        self.assertIn("missing read adapter: Rockwell EtherNet/IP (CIP)", said.stdout)

    def test_the_catalogue_fits_the_install_limit(self):
        limit = tomllib.loads((ROOT / "config/host-defaults.toml").read_text())["packages"]["versions"]
        self.assertLessEqual(len(package_adapters.plan()), limit)

    def test_each_crate_and_binary_named_exists(self):
        for entry in package_adapters.plan():
            crate = ROOT / "crates" / entry["crate"]
            manifest = tomllib.loads((crate / "Cargo.toml").read_text())
            # Declared binaries, src/bin/*.rs, and src/main.rs as the package's own name.
            binaries = {b["name"] for b in manifest.get("bin", [])}
            binaries |= {f.stem for f in (crate / "src/bin").glob("*.rs")}
            if (crate / "src/main.rs").is_file():
                binaries.add(manifest["package"]["name"])
            self.assertIn(entry["binary"], binaries, entry["name"])


    def test_every_packaged_manifest_is_accepted_by_install_bundled(self):
        """The release check's own path: every carded package built, packaged by this tool, and
        installed from the catalogue beside the program by `kyubi workspace use`."""
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        crates = sorted({p["crate"] for p in package_adapters.plan()})
        command = ["cargo", "build", "--locked", "-p", "kyubi-bin"]
        for crate in crates:
            command += ["-p", crate]
        subprocess.run(command, cwd=ROOT, check=True)
        suffix = ".exe" if os.name == "nt" else ""
        with tempfile.TemporaryDirectory(prefix="kyubi-bundled-") as work:
            work = Path(work)
            dist = work / "dist"
            dist.mkdir()
            shutil.copy2(target / "debug" / ("kyubi" + suffix), dist / ("kyubi" + suffix))
            subprocess.run(["python3" if os.name != "nt" else "python", str(ROOT / "tools/package_adapters.py"),
                            "--out", str(dist / "adapters"), "--built", str(target / "debug")],
                           cwd=ROOT, check=True, capture_output=True)
            workspace = work / "ws"
            (workspace / "raw").mkdir(parents=True)
            (workspace / "channels.toml").write_text(
                "[edge]\nid = 'bundled'\n"
                f"state_dir = {str(workspace / 'state')!r}\nlog_dir = {str(workspace / 'raw')!r}\n".replace("\\", "/"),
                encoding="utf-8")
            environment = dict(os.environ, XDG_CONFIG_HOME=str(work / "home"), APPDATA=str(work / "home"))
            done = subprocess.run([str(dist / ("kyubi" + suffix)), "workspace", "use", str(workspace)],
                                  capture_output=True, text=True, env=environment)
            self.assertEqual(done.returncode, 0, done.stderr)
            installed = list((workspace / "state").rglob("adapter.toml"))
            self.assertGreaterEqual(len(installed), len(package_adapters.plan()), done.stdout)


if __name__ == "__main__":
    unittest.main()
