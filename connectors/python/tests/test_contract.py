import json
from pathlib import Path
import unittest
from selvedge_connector.contract import submission, identity_digest

FIXTURES = Path(__file__).resolve().parents[3] / "fixtures" / "business"


class ContractTests(unittest.TestCase):
    def test_independent_known_answer(self):
        fixture = json.loads((FIXTURES / "submission-v1.json").read_text())
        expected = json.loads((FIXTURES / "known-answer-v1.json").read_text())
        actual = submission(scope="plant-a", instance="cmms-1", entity_kind="work_order",
                            external_id="WO-1042", revision="7", config_digest="00" * 32,
                            payload=b'{"id":"WO-1042","status":"Open"}')
        self.assertEqual(actual, fixture)
        self.assertEqual(identity_digest(actual), expected["identity_digest"])
        self.assertEqual(actual["content_digest"], expected["content_digest"])

    def test_metadata_does_not_create_revision(self):
        kwargs = dict(scope="a", instance="b", entity_kind="c", external_id="d", payload=b"{}")
        a = submission(**kwargs, config_digest="00" * 32)
        b = submission(**kwargs, config_digest="11" * 32, source_updated_at_ms=42)
        self.assertEqual(identity_digest(a), identity_digest(b))
        self.assertEqual(a["content_digest"], b["content_digest"])
        with self.assertRaises(ValueError):
            submission(**dict(kwargs, scope="bad\n"), config_digest="00" * 32)
        with self.assertRaises(ValueError):
            submission(**dict(kwargs, payload=b"NaN"), config_digest="00" * 32)


if __name__ == "__main__":
    unittest.main()
