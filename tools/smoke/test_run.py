"""Small contract checks for the data-driven rehearsal, not simulator substitutes."""
import json
from pathlib import Path
import runpy
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
RUN = runpy.run_path(str(Path(__file__).with_name("run.py")))


class Contract(unittest.TestCase):
    def test_runner_does_not_name_an_adapter_or_protocol(self):
        text = Path(__file__).with_name("run.py").read_text().lower()
        for name in ("opcua", "opc ua", "iec104", "iec 104", "fins", "plc4x",
                     "modbus", "kafka", "mqtt", "sparkplug"):
            self.assertNotIn(name, text)

    def test_expansion_preserves_embedded_data_braces(self):
        self.assertEqual(RUN["expand"](["{root}/file", '{"op":"read"}'], {"root": "fixture"}),
                         ["fixture/file", '{"op":"read"}'])

    def test_all_cases_are_data_and_have_a_real_readiness_and_inventory(self):
        names = set()
        for path in (ROOT / "connectors").glob("*/smoke.toml"):
            for case in tomllib.loads(path.read_text())["case"]:
                self.assertNotIn(case["id"], names)
                names.add(case["id"])
                for field in ("artifact", "simulator_command", "ready_line", "settings"):
                    self.assertIn(field, case)
                self.assertTrue("package_command" in case or "manifest_command" in case)
        self.assertTrue(names)

    def test_shared_config_uses_current_sections_and_empty_selections(self):
        with tempfile.TemporaryDirectory() as directory:
            document = tomllib.loads(RUN["CONFIG"]("fixture", Path(directory)))
            self.assertEqual(set(document), {"edge", "context", "naming"})
            self.assertEqual(set(document["edge"]), {"id", "state_dir", "log_dir"})
            self.assertEqual(document["context"]["packs"], [])
            self.assertEqual(document["naming"]["packs"], [])

    def test_receipts_do_not_admit_partial_lines(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "receipts"
            path.write_text(json.dumps({"sequence": 1}) + '\n{"sequence":')
            self.assertEqual(RUN["receipts"]({"receipts": path}), [1])


if __name__ == "__main__":
    unittest.main()
