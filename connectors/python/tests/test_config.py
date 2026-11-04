import json
import unittest
from selvedge_connector.config import load_config


class ConfigTests(unittest.TestCase):
    def profile(self):
        return dict(version=1, scope="plant-a", instance="cmms-1", plugin="fixture_cmms",
                    base_url="https://example.invalid/api/", resources=["work_orders"],
                    poll_seconds=30, bearer_env="SELVEDGE_CMMS_TOKEN", limits={"attempts": 2})

    def test_secret_references_and_stable_config_digest(self):
        profile = self.profile()
        a = load_config(json.dumps(profile).encode())
        b = load_config(json.dumps(profile, indent=4).encode())
        self.assertEqual(a.digest, b.digest)
        self.assertEqual(a.credential_headers({"SELVEDGE_CMMS_TOKEN": "secret-value"}), {"Authorization": "Bearer secret-value"})
        self.assertNotIn("secret-value", repr(a))
        with self.assertRaisesRegex(ValueError, "secret"):
            a.credential_headers({})

    def test_invalid_profiles_refused(self):
        for key, value in [("version", True), ("plugin", "../../evil.py"), ("poll_seconds", 0),
                           ("base_url", "https://user:secret@example.invalid"),
                           ("resources", ["a", "a"]), ("limits", {"attempts": True}),
                           ("bearer_env", "secret-value")]:
            profile = dict(self.profile(), **{key: value})
            with self.subTest(key=key), self.assertRaises(ValueError):
                load_config(json.dumps(profile).encode())
        with self.assertRaises(ValueError):
            load_config(b'{"version":1,"version":1}')
