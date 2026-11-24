"""The release SBOM: it lists exactly what ships, and its verifier refuses any difference."""
import json
import shutil
import tempfile
import unittest
from pathlib import Path

from tools import sbom


class Sbom(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = Path(tempfile.mkdtemp())
        cls.target = sbom.host_triple()
        cls.path = sbom.write("edge-screen", cls.target, cls.folder / "kyubi.cdx.json")
        cls.document = json.loads(cls.path.read_text())

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.folder)

    def copy(self, change=None):
        path = Path(tempfile.mkdtemp()) / "k.cdx.json"
        self.addCleanup(shutil.rmtree, path.parent)
        document = json.loads(json.dumps(self.document))
        if change:
            change(document)
        text = json.dumps(document, indent=1, sort_keys=True) + "\n"
        encoded = text.encode("utf-8")
        path.write_bytes(encoded)
        sbom_sum = __import__("hashlib").sha256(encoded).hexdigest()
        path.with_name(path.name + ".sha256").write_text(f"{sbom_sum}  {path.name}\n",
                                                       encoding="ascii", newline="\n")
        return path

    def test_it_lists_the_program_every_package_and_the_screens_npm_parts(self):
        names = {c["name"] for c in self.document["components"]}
        self.assertIn("kyubi-bin", names)
        self.assertIn("native-notify", names)
        self.assertTrue(any(c["purl"].startswith("pkg:npm/react@") for c in self.document["components"]))
        # Proc-macros run at build time and do not ship.
        self.assertNotIn("serde_derive", names)
        # Every registry crate carries its locked checksum.
        for c in self.document["components"]:
            if c["purl"].startswith("pkg:cargo/") and "workspace" not in c["purl"]:
                self.assertEqual(c["hashes"][0]["alg"], "SHA-256", c["purl"])
        self.assertEqual(sbom.problems(self.path, "edge-screen", self.target), [])

    def test_a_profile_without_the_screens_ships_no_npm_part(self):
        edge = sbom.bom("edge", self.target)
        self.assertFalse(any(c["purl"].startswith("pkg:npm/") for c in edge["components"]))

    def test_a_missing_extra_or_altered_component_is_refused(self):
        def drop(d):
            d["components"] = [c for c in d["components"] if c["name"] != "tokio"]

        def add(d):
            d["components"].append({"type": "library", "name": "evil", "version": "1.0.0", "purl": "pkg:cargo/evil@1.0.0"})

        def alter(d):
            for c in d["components"]:
                if c["name"] == "tokio":
                    c["hashes"] = [{"alg": "SHA-256", "content": "0" * 64}]

        for change, said in [(drop, "ships but is not listed: pkg:cargo/tokio@"),
                             (add, "listed but does not ship: pkg:cargo/evil@1.0.0"),
                             (alter, "hash differs: pkg:cargo/tokio@")]:
            found = sbom.problems(self.copy(change), "edge-screen", self.target)
            self.assertTrue(any(line.startswith(said) for line in found), (said, found))

    def test_a_changed_sbom_or_its_checksum_is_refused(self):
        path = self.copy()
        path.write_text(path.read_text().replace('"version": 1', '"version": 2', 1))
        self.assertIn("the checksum file does not match the SBOM", sbom.problems(path, "edge-screen", self.target))
        path.with_name(path.name + ".sha256").unlink()
        self.assertTrue(any(p.startswith("no checksum file") for p in sbom.problems(path, "edge-screen", self.target)))
        path.write_text("not json")
        self.assertIn("not JSON", sbom.problems(path, "edge-screen", self.target))

    def test_the_same_shipped_set_gets_the_same_document(self):
        again = sbom.bom("edge-screen", self.target)
        self.assertEqual(again["serialNumber"], self.document["serialNumber"])


if __name__ == "__main__":
    unittest.main()
