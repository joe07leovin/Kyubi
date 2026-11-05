"""Pure vendor extraction and compatibility with pre-extraction fixture bytes."""
from io import BytesIO, StringIO
import json
from pathlib import Path
import unittest
from unittest.mock import patch
from urllib.parse import urlencode

from kyubi_openmaint.host import MAX_PROCESS_BYTES, exchange, main
from kyubi_openmaint.plugin import ADAPTERS, Profile
from kyubi_connector.http import ConnectorError

FIXTURES = Path(__file__).parent / "fixtures"


def fixture(name):
    return json.loads((FIXTURES / name).read_bytes())


def request(operation, **extra):
    params = {"profile_hex": (FIXTURES / "host-profile.json").read_bytes().hex(),
              "expected_profile_digest": fixture("host-expected.json")["profile_digest"], "token": None}
    params.update(extra)
    return {"version": 1, "request_id": "host-test", "operation": operation, "params": params}


class HostTests(unittest.TestCase):
    def test_pure_plan_decode_and_legacy_path_match_frozen_previous_runner(self):
        expected = fixture("host-expected.json")
        with patch.object(Profile, "reader", side_effect=AssertionError("plugin must not open HTTP")):
            plan = exchange(request("plan_read"))["result"]
            path = "/".join(plan["path"]) + "?" + urlencode([(q["name"], q["value"]) for q in plan["query"]])
            self.assertEqual(path, expected["legacy_path"])
            page = exchange(request("decode_page", response_hex=(FIXTURES / "host-response.json").read_bytes().hex()))["result"]
            self.assertEqual(page, {"submissions": expected["submissions"], "next_token": expected["next_token"]})
            next_plan = exchange(request("plan_read", token=page["next_token"]))["result"]
            self.assertEqual(next_plan["query"][0], {"name": "start", "value": "2"})
        profile = Profile.load((FIXTURES / "host-profile.json").read_bytes())
        plugin = ADAPTERS[profile.connection.plugin](profile)
        self.assertEqual(profile.digest, expected["profile_digest"])
        self.assertEqual(plugin.decode_page(fixture("host-response.json"), None).next_token, expected["next_token"])

    def test_workflow_plan_and_decoder_share_existing_vendor_semantics(self):
        profile = fixture("host-profile.json")
        profile["class_name"] = "CorrectiveMaint"
        profile["connection"].update(plugin="openmaint_v3_process_instances", resources=["CorrectiveMaint"])
        body = json.dumps(profile).encode()
        original = Profile.load(body)
        params = {"profile_hex": body.hex(), "expected_profile_digest": original.digest, "token": None}
        plan = exchange(dict(version=1, request_id="workflow", operation="plan_read", params=params))["result"]
        self.assertEqual(plan["path"], ["processes", "CorrectiveMaint", "instances"])
        self.assertEqual(json.loads(plan["query"][2]["value"]), [{"property": "_id", "direction": "ASC"}])
        rows = {"success": True, "data": [{"_id": 422907, "_type": "CorrectiveMaint", "Code": "CM-Execution"}], "meta": {"total": 1}}
        params["response_hex"] = json.dumps(rows).encode().hex()
        result = exchange(dict(version=1, request_id="workflow", operation="decode_page", params=params))["result"]
        self.assertEqual(result["submissions"], [ADAPTERS[original.connection.plugin](original).encode(rows["data"][0])])
        self.assertIsNone(result["next_token"])

    def test_stale_profile_mutation_extra_fields_bad_cursor_and_bad_source_are_refused(self):
        cases = [request("execute"), request("plan_read", expected_profile_digest="00" * 32),
                 request("plan_read", token="invalid"), request("plan_read", method="POST"),
                 request("decode_page", response_hex=b'{"success":true,"success":false,"data":[]}'.hex()),
                 request("decode_page", response_hex=json.dumps({"success": True, "data": [{"_id": 1, "_type": "Other"}]}).encode().hex())]
        for value in cases:
            with self.subTest(operation=value["operation"]), self.assertRaises((ValueError, ConnectorError)):
                exchange(value)

    def test_stdio_is_bounded_correlated_and_does_not_echo_sensitive_errors(self):
        output, error = BytesIO(), StringIO()
        value = request("plan_read")
        self.assertEqual(main(BytesIO(json.dumps(value).encode()), output, error), 0)
        self.assertEqual(json.loads(output.getvalue())["request_id"], value["request_id"])
        self.assertEqual(error.getvalue(), "")
        output, error = BytesIO(), StringIO()
        value["params"]["credential"] = "fixture-secret-must-not-appear"
        self.assertEqual(main(BytesIO(json.dumps(value).encode()), output, error), 1)
        self.assertEqual(output.getvalue(), b"")
        self.assertEqual(error.getvalue(), "openMAINT read plugin failed\n")
        self.assertNotIn("fixture-secret", error.getvalue())
        output, error = BytesIO(), StringIO()
        self.assertEqual(main(BytesIO(b'{"version":1,"version":1}'), output, error), 1)
        output, error = BytesIO(), StringIO()
        self.assertEqual(main(BytesIO(b" " * (MAX_PROCESS_BYTES + 1)), output, error), 1)
        self.assertEqual(output.getvalue(), b"")
        output, error = BytesIO(), StringIO()
        with patch("kyubi_openmaint.host.exchange", return_value={"oversized": "x" * MAX_PROCESS_BYTES}):
            self.assertEqual(main(BytesIO(b"{}"), output, error), 1)
        self.assertEqual(output.getvalue(), b"")
        self.assertEqual(error.getvalue(), "openMAINT read plugin failed\n")

    def test_describe_needs_no_profile_session_network_or_outbox(self):
        reply = exchange(dict(version=1, request_id="describe", operation="describe", params={}))
        self.assertEqual(reply["result"]["plugin_id"], "openmaint-rest-v3")
        self.assertEqual(reply["result"]["capabilities"], ["plan_read", "decode_page"])


if __name__ == "__main__":
    unittest.main()
