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

    def test_only_keeps_the_listed_ids_and_refuses_unknown_ones(self):
        planned = package_adapters.plan()
        kept = package_adapters.only(planned, "native-mqtt-in")
        self.assertEqual([p["id"] for p in kept], ["native-mqtt-in"])
        self.assertEqual(package_adapters.only(planned, None), planned)
        with self.assertRaises(SystemExit) as refused:
            package_adapters.only(planned, "native-mqtt-in,no-such-adapter")
        self.assertIn("no-such-adapter", str(refused.exception))
    def test_the_bundle_reports_which_must_ship_read_adapters_are_missing(self):
        """Every must-ship read adapter ships (packaging/must-ship.toml); one taken away is
        reported by its protocol and fails the check."""
        self.assertEqual(package_adapters.coverage(package_adapters.plan()), [])
        must = tomllib.loads((ROOT / "packaging/must-ship.toml").read_text())["read"]
        every = [{"name": n} for w in must for n in w["packages"]]
        self.assertEqual(package_adapters.coverage(every), [])
        without = [p for p in every if p["name"] != "native-modbus-read"]
        self.assertEqual(package_adapters.coverage(without), ["Modbus TCP and RTU"])
        said = subprocess.run(["python3", str(ROOT / "tools/package_adapters.py"), "--coverage"],
                              capture_output=True, text=True)
        self.assertEqual(said.returncode, 0, said.stdout)
        self.assertIn("every must-ship read adapter is in the bundle", said.stdout)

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

            # One identity: the catalogue's id is each package's own (its manifest's), and the
            # installer's "everything" ticks exactly every shipped id.
            catalogue = tomllib.loads((dist / "adapters/catalog.toml").read_text(encoding="utf-8"))
            ids = []
            for entry in catalogue["packages"]:
                made = tomllib.loads((dist / "adapters" / entry["directory"] / "adapter.toml").read_text())
                self.assertEqual(entry["id"], made["id"], entry["directory"])
                ids.append(entry["id"])
            from tools import package_install
            keys = list(tomllib.loads((ROOT / "crates/kyubi-bin/profiles.toml").read_text())["profiles"])
            everything = sorted({p for c in package_install.adapter_choices(dist / "adapters/catalog.toml", keys)
                                 if "everything" in c["roles"] for p in c["packages"]})
            self.assertEqual(everything, sorted(ids))

            # The installer's Modify as an administrator: the settings and keys the service owns
            # cannot be opened here (both unreadable as stored); packages still install.
            used = work / "used"
            (used / "raw").mkdir(parents=True)
            (used / "state").mkdir()
            config = used / "channels.toml"
            config.write_text(
                "[edge]\nid = 'used'\n"
                f"state_dir = {str(used / 'state')!r}\nlog_dir = {str(used / 'raw')!r}\n".replace("\\", "/"),
                encoding="utf-8")
            state = used / "state"
            (state / "settings.db").write_bytes(b"not a settings database")
            (state / "keyring.json").write_text("not a key ring")
            kyubi = [str(dist / ("kyubi" + suffix)), "--config", str(config), "adapters", "bundled"]
            # One name this program does not ship: the others are installed, it is named with
            # the ids that are, and the exit says not all went in.
            done = subprocess.run(kyubi + ["--set", ",".join(ids + ["not-shipped"])],
                                  capture_output=True, text=True, env=environment)
            self.assertNotEqual(done.returncode, 0, done.stdout)
            self.assertIn("failed not-shipped", done.stdout)
            self.assertIn(ids[0], done.stdout.split("these are:")[1])
            listed = subprocess.run(kyubi + ["--json"], capture_output=True, text=True, env=environment)
            self.assertEqual(listed.returncode, 0, listed.stderr)
            import json
            rows = json.loads(listed.stdout)
            self.assertEqual(sorted(r["id"] for r in rows if r["installed"]), sorted(ids))


if __name__ == "__main__":
    unittest.main()
