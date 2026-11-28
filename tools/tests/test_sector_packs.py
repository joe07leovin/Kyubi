"""Cross-platform site pack admission, activation, upgrade and load proof."""

import contextlib
import io
import json
import os
from pathlib import Path
import platform
import sys
import tempfile
import time
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "ontology"))
from pack_format import AXES, MAX_FILE, admit, discover, pack_path, validator
from site_catalog import connect
from site_packs import main
from unittest.mock import patch


def peak_memory():
    if os.name != "nt":
        import resource

        size = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        return size / (1024**2 if sys.platform == "darwin" else 1024)
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (field, ctypes.c_size_t)
            for field in (
                "peak",
                "working",
                "peakPaged",
                "paged",
                "peakNonpaged",
                "nonpaged",
                "pagefile",
                "peakPagefile",
            )
        ]

    stats = Counters()
    stats.cb = ctypes.sizeof(stats)
    if not ctypes.windll.psapi.GetProcessMemoryInfo(
        ctypes.c_void_p(-1), ctypes.byref(stats), stats.cb
    ):
        raise ctypes.WinError()
    return stats.peak / 1024**2


class Packs(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.base = Path(self.temp.name)
        self.site = self.base / "site"
        self.root = self.base / "packs"
        self.root.mkdir()

    def command(self, *args):
        stdout = io.StringIO()
        with (
            patch.object(
                sys,
                "argv",
                [
                    "site_packs",
                    "--site",
                    str(self.site),
                    "--root",
                    str(self.root),
                    *map(str, args),
                ],
            ),
            contextlib.redirect_stdout(stdout),
        ):
            main()
        return stdout.getvalue()

    def fixture(self):
        directory = self.root / "trial"
        directory.mkdir()
        term = dict(
            name="separator-a",
            description="Trial separator",
            label="Trial separator",
            kind="class",
            source="site-authored",
            licence="site-owned",
            source_version="1",
            source_iri="urn:kyubi:site:" + "a" * 32 + ":" + "b" * 32,
        )
        data = dict(
            id="trial",
            version="1",
            equipment_classes=[term],
            signal_properties=[],
            units=[],
        )
        path = directory / "pack.json"
        path.write_text(json.dumps(data), encoding="utf8")
        return path, data

    def test_setup_evidence_dormancy_approval_promotion_upgrade(self):
        path, data = self.fixture()
        cfg = self.base / "first.toml"
        cfg.write_text('[edge]\nid="trial"\n', encoding="utf8")
        self.command("setup", "--packs", "trial", "--new-config", cfg)
        self.assertEqual(json.loads(self.command("list")), [])
        self.assertEqual(
            json.loads(self.command("search", "Trial separator"))[0][0], "separator-a"
        )
        csv = self.base / "tags.csv"
        csv.write_text("name\nTrial Separator\nNew Site Vessel XYZ\n", encoding="utf8")
        self.command("sync", "--tags", csv)
        ranked = json.loads(self.command("list"))
        self.assertEqual(ranked[0][3], 1)
        # A genuinely unmatched tag requires an explicit human decision.
        csv.write_text("name\nTrial Separator\nZylotron\n", encoding="utf8")
        self.assertIn(["Zylotron", ""], json.loads(self.command("kind-proposals")))
        self.command("approve", "Zylotron", "equipment_classes", "site-zylotron")
        self.assertNotIn(["Zylotron", ""], json.loads(self.command("kind-proposals")))
        dest = self.root / "shared"
        self.command("promote", "site-zylotron", dest)
        self.assertEqual(
            json.loads((dest / "pack.json").read_bytes())["equipment_classes"][0][
                "name"
            ],
            "site-zylotron",
        )
        data["equipment_classes"][0].update(name="renamed", label="New Separator")
        data["version"] = "2"
        path.write_text(json.dumps(data), encoding="utf8")
        self.command("setup", "--packs", "trial", "shared")
        self.assertEqual(
            json.loads(self.command("search", "New Separator"))[0][0], "separator-a"
        )
        directory = Path(tomllib.loads(cfg.read_text())["dictionary"]["directory"])
        runtime = tomllib.loads((directory / "active.toml").read_text(encoding="utf8"))
        self.assertNotIn("base_language", runtime)
        self.assertNotIn("language_folder", runtime)
        tank = next(row for row in runtime["equipment_classes"] if row["name"] == "tank")
        self.assertIn("tnk", tank["synonyms"])
        names = {item["name"] for item in runtime["equipment_classes"]}
        self.assertTrue({"separator-a", "site-zylotron", "tank"} <= names)
        self.assertNotIn("renamed", names)

    def test_hostile_and_held_files_roll_back(self):
        path, data = self.fixture()
        self.command("setup", "--packs", "trial")
        for change in [
            {"licence": "reference only"},
            {"source_iri": "file:///etc/passwd"},
            {"source": "external", "licence": "MIT"},
            {"name": "../escape"},
            {"unexpected": True},
            {"parent": "separator-a"},
            {"parent": "absent"},
        ]:
            row = data["equipment_classes"][0] | change
            path.write_text(
                json.dumps(data | {"equipment_classes": [row]}), encoding="utf8"
            )
            with self.assertRaises(SystemExit):
                self.command("sync")
            self.assertTrue(json.loads(self.command("search", "Trial")))
        path.write_text('{"id":1,"id":2}', encoding="utf8")
        with self.assertRaises(SystemExit):
            self.command("sync")
        with path.open("wb") as file:
            file.truncate(MAX_FILE + 1)
        with self.assertRaises(SystemExit):
            self.command("sync")
        with self.assertRaises(ValueError):
            pack_path(self.root, "../bad")
        path.unlink()
        try:
            path.symlink_to(ROOT / "ontology/ont-001.json")
        except OSError:
            return
        with self.assertRaises(SystemExit):
            self.command("sync")

    def test_schema_and_regular_folder_discovery(self):
        path, document = self.fixture()
        term = document["equipment_classes"][0]
        unit = {k: v for k, v in term.items() if k not in ("name", "description")}
        unit.update(
            code="kg/m3", display="kg/mÂ³", source_iri=term["source_iri"][:-1] + "c"
        )
        document["units"].append(unit)
        self.assertEqual(
            len(list(admit(json.dumps(document), "trial", validator(), set()))), 2
        )
        self.assertEqual(discover(self.root), ["trial"])
        for field in ("source", "source_iri", "licence", "source_version"):
            with self.subTest(field=field):
                broken = document | {
                    "equipment_classes": [{k: v for k, v in term.items() if k != field}]
                }
                with self.assertRaises(ValueError):
                    list(admit(json.dumps(broken), "trial", validator(), set()))

    def test_all_packs_time_memory_and_cached_index(self):
        self.root = ROOT / "ontology/packs"
        counts = json.loads(
            (ROOT / "docs/research/public-models/counts.json").read_bytes()
        )["sectors"]
        selected = discover(self.root)
        self.assertTrue(set(counts) <= set(selected))
        start = time.monotonic()
        self.command("setup", "--packs", *selected)
        elapsed = time.monotonic() - start
        with contextlib.closing(connect(self.site)) as db:
            sizes = dict(db.execute("SELECT pack,count(*) FROM entry GROUP BY pack"))
            for pack, data in counts.items():
                self.assertEqual(sizes[pack], data["proposals"])
            self.assertGreater(
                db.execute("SELECT count(*) FROM vocabulary").fetchone()[0], 0
            )
        with patch(
            "site_catalog.admit", side_effect=AssertionError("unchanged pack reindexed")
        ):
            self.command("sync")
        print(
            f"PACK LOAD {platform.system()} {platform.machine()} | {len(selected)} packs | "
            f"{sum(sizes[p] for p in selected)} entries | {elapsed:.2f}s | {peak_memory():.1f} MiB peak process RSS"
        )


if __name__ == "__main__":
    unittest.main()
