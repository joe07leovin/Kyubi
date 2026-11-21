"""The card packer: a connector's card.toml becomes one more inventory file named `card`."""
import hashlib
import tempfile
import tomllib
import unittest
from pathlib import Path

from tools import package_card

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = 'id = "reader"\nversion = "1.0.0"\n\n[[files]]\npath = "reader.bin"\nsha256 = "00"\nbytes = 1\n'


class PackageCard(unittest.TestCase):
    def pack(self, manifest):
        folder = Path(tempfile.mkdtemp())
        (folder / "adapter.toml").write_text(manifest, encoding="utf-8")
        card = ROOT / "connectors/native-postgres/card.toml"
        package_card.add(folder, card)
        packed = tomllib.loads((folder / "adapter.toml").read_text(encoding="utf-8"))
        raw = card.read_bytes()
        self.assertEqual((folder / "card.toml").read_bytes(), raw)
        self.assertEqual(packed["data"]["card"], "card.toml")
        entry = next(f for f in packed["files"] if f["path"] == "card.toml")
        self.assertEqual(entry, {"path": "card.toml", "sha256": hashlib.sha256(raw).hexdigest(), "bytes": len(raw)})
        return folder, packed

    def test_a_manifest_without_data_gains_the_card(self):
        _, packed = self.pack(MANIFEST)
        self.assertEqual(packed["data"], {"card": "card.toml"})
        self.assertEqual(len(packed["files"]), 2)

    def test_existing_runtime_documents_are_kept(self):
        _, packed = self.pack(MANIFEST + '\n[data]\nprofile = "profile.toml"\n')
        self.assertEqual(packed["data"], {"card": "card.toml", "profile": "profile.toml"})

    def test_a_package_is_never_packed_twice(self):
        folder, _ = self.pack(MANIFEST)
        with self.assertRaises(RuntimeError):
            package_card.add(folder, ROOT / "connectors/native-postgres/card.toml")


if __name__ == "__main__":
    unittest.main()
