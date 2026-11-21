"""The release packager: every connector card lands in the planned catalogue, from data only."""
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


if __name__ == "__main__":
    unittest.main()
