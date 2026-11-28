"""Count durable receipts as input observations without expanding lost intermediate values."""
import json
from pathlib import Path
import runpy
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
SMOKE = runpy.run_path(str(ROOT / "tools/smoke/run.py"))
sys.path.insert(0, str(ROOT / "tools/smoke"))
REPORTING = runpy.run_path(str(ROOT / "tools/smoke/store_changes.py"))


class ReportingTests(unittest.TestCase):
    def test_folded_counts_keep_exact_last_value_and_real_evidence_reference(self):
        source = [dict(kind="reading", record=2, name="point", value=10),
                  dict(kind="folded", record=3, name="point", value=11, received=27),
                  dict(kind="other", record=4, text="metadata")]
        rows = SMOKE["rows"](lambda *args: "\n".join(map(json.dumps, source)))
        self.assertEqual(len(rows), 3)
        self.assertEqual(rows[1]["record"], 3)
        self.assertEqual(rows[1]["sealed_kind"], "folded")
        self.assertEqual(rows[1]["value"], 11)
        self.assertEqual(SMOKE["fresh_counts"](rows, 1)["point"], 28)
        self.assertEqual(SMOKE["fresh_counts"](rows, 2)["point"], 27)
        self.assertEqual(SMOKE["fresh_counts"](rows, 3)["point"], 0)
        self.assertEqual(source[1]["kind"], "folded")

    def test_context_starts_a_full_baseline_but_never_hides_a_band_violation(self):
        reading = lambda value: dict(kind="reading", value=value)
        receipt = lambda value: dict(kind="reading", sealed_kind="folded", value=value, received=2)
        records = [reading(1), dict(kind="context"), reading(2), receipt(4), reading(13)]
        changes, receipts = REPORTING["check_history"](records)
        self.assertEqual([r["value"] for r in changes], [1, 2, 13])
        self.assertEqual(len(receipts), 1)
        for bad in [
            [reading(1), reading(2)],
            [reading(1), dict(kind="context"), receipt(2)],
            [reading(1), receipt(12)],
        ]:
            with self.assertRaises(AssertionError):
                REPORTING["check_history"](bad)


if __name__ == "__main__":
    unittest.main()
