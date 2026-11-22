"""The cloud harness without a cloud: its guards, its order, its teardown, its checks."""
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/cloud"))
import harness


class FakeShell:
    """Records every command; answers from a table of (program, word) -> text."""

    def __init__(self, answers=None):
        self.calls, self.answers = [], answers or {}

    def run(self, argv, **_):
        words = [str(a) for a in argv]
        self.calls.append(words)
        for key, answer in self.answers.items():
            if words[:len(key)] == list(key):
                if isinstance(answer, Exception):
                    raise answer
                return answer
        return ""


class Guards(unittest.TestCase):
    def test_the_operator_is_one_address_or_a_small_range_never_the_internet(self):
        self.assertEqual(harness.operator("203.0.113.7/32"), "203.0.113.7/32")
        self.assertEqual(harness.operator("203.0.113.0/24"), "203.0.113.0/24")
        for wide in ("0.0.0.0/0", "10.0.0.0/8", "203.0.0.0/16", "::/0"):
            with self.assertRaises(SystemExit, msg=wide):
                harness.operator(wide)

    def test_a_run_without_aws_keys_starts_nothing(self):
        choices = harness.settings()["aws"]["credentials"]
        self.assertEqual(harness.missing_credentials({}, choices), ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"])
        self.assertIsNone(harness.missing_credentials({"AWS_PROFILE": "test"}, choices))
        self.assertIsNotNone(harness.missing_credentials({"AWS_ACCESS_KEY_ID": "x"}, choices))
        shell = FakeShell()
        with mock.patch.object(harness, "Shell", return_value=shell), \
                mock.patch.dict("os.environ", {}, clear=True), \
                mock.patch("sys.stderr"):
            code = harness.main(["run", "--operator-cidr", "203.0.113.7/32"])
        self.assertEqual(code, 2)
        self.assertEqual(shell.calls, [])

    def test_the_settings_are_exactly_the_known_sections(self):
        text = (ROOT / "tools/cloud/harness.toml").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "h.toml"
            path.write_text(text + "\n[surprise]\nx = 1\n", encoding="utf-8")
            with self.assertRaises(SystemExit):
                harness.settings(path)
        config = harness.settings()
        # The layout's variables are all given from the settings (nothing hard-coded in the harness).
        variables = (ROOT / "deploy/cloud/aws/variables.tf").read_text(encoding="utf-8")
        for name in ("central_instance_type", "site_instance_type", "k3s_version", "lifetime_minutes", "volume_gb",
                     "vpc_cidr", "nexo_port", "sites"):
            self.assertIn(f'variable "{name}"', variables)
            self.assertIn(name, config["aws"])


class Order(unittest.TestCase):
    def steps(self, failing=None):
        done = []

        def step(name):
            def run():
                done.append(name)
                if name == failing:
                    raise harness.StepFailed(f"{name} broke")
            return run
        return done, {name: step(name) for name in harness.STEPS}

    def test_every_step_in_order_then_teardown_with_nothing_left(self):
        done, steps = self.steps()
        torn, said = [], []
        self.assertTrue(harness.orchestrate(steps, lambda: torn.append(1) or [], False, said.append))
        self.assertEqual(done, list(harness.STEPS))
        self.assertEqual(torn, [1])
        self.assertEqual(said[-1], "== teardown: ok, nothing left")

    def test_a_failing_step_is_named_the_rest_skipped_and_still_torn_down(self):
        done, steps = self.steps(failing="outage")
        torn, said = [], []
        self.assertFalse(harness.orchestrate(steps, lambda: torn.append(1) or [], False, said.append))
        self.assertEqual(done, ["up", "central", "sites", "cross-site", "outage"])
        self.assertIn("== outage: FAILED: outage broke", said)
        self.assertEqual(torn, [1])

    def test_kept_machines_are_not_torn_down_and_leftovers_fail_the_run(self):
        _, steps = self.steps()
        torn, said = [], []
        self.assertTrue(harness.orchestrate(steps, lambda: torn.append(1) or [], True, said.append))
        self.assertEqual(torn, [])
        self.assertIn("--keep", said[-1])
        self.assertFalse(harness.orchestrate(steps, lambda: ["aws_instance.central"], False, said.append))
        self.assertIn("aws_instance.central", said[-1])
        self.assertFalse(harness.orchestrate(steps, mock.Mock(side_effect=harness.StepFailed("API down")), False,
                                             said.append))
        self.assertIn("by hand", said[-1])


class Checks(unittest.TestCase):
    def test_a_wait_returns_the_first_answer_and_fails_naming_what_it_waited_for(self):
        now = [0.0]
        answers = iter([None, harness.StepFailed("not yet"), {"a": 1}])

        def check():
            value = next(answers)
            if isinstance(value, Exception):
                raise value
            return value
        clock, sleep = (lambda: now[0]), (lambda s: now.__setitem__(0, now[0] + s))
        self.assertEqual(harness.until("x", check, 60, 5, clock, sleep), {"a": 1})
        with self.assertRaises(harness.StepFailed) as said:
            harness.until("Nexo answering", lambda: None, 20, 5, clock, sleep)
        self.assertIn("Nexo answering not within 20 s", str(said.exception))

    def test_a_site_counts_as_resumed_only_when_its_head_moved(self):
        sites = ["site-a", "site-b"]
        self.assertTrue(harness.advanced({"site-a": 5, "site-b": 9}, {"site-a": 6, "site-b": 12}, sites))
        self.assertFalse(harness.advanced({"site-a": 5, "site-b": 9}, {"site-a": 5, "site-b": 12}, sites))
        self.assertFalse(harness.advanced({"site-a": 5}, {"site-a": 9}, sites))

    def test_terraform_runs_in_the_runs_own_folder_and_reports_what_is_left(self):
        with tempfile.TemporaryDirectory() as work:
            shell = FakeShell({("terraform", "output"): json.dumps({"central": {"value": "198.51.100.1"}}),
                               ("terraform", "state"): "aws_eip.site[\"site-a\"]\n"})
            terraform = harness.Terraform(shell, Path(work) / "terraform", {"run_id": "run-1"})
            self.assertEqual(terraform.up(), {"central": "198.51.100.1"})
            self.assertEqual(terraform.down(), ['aws_eip.site["site-a"]'])
            self.assertEqual([c[1] for c in shell.calls], ["init", "apply", "output", "destroy", "state"])
            self.assertFalse((Path(work) / "terraform/tests").exists())
            self.assertEqual(json.loads((Path(work) / "terraform/run.tfvars.json").read_text()), {"run_id": "run-1"})

    def test_nexos_certificate_names_its_public_address_and_nexos_values_hold_no_private_key(self):
        with tempfile.TemporaryDirectory() as work:
            evidence = Path(work)
            shell = harness.Shell(60)
            harness.pki(shell, evidence / "pki", "198.51.100.1", 2)
            text = subprocess.run(["openssl", "x509", "-in", evidence / "pki/server.pem", "-noout", "-text"],
                                  capture_output=True, text=True, check=True).stdout
            self.assertIn("IP Address:198.51.100.1", text)
            run = harness.Run.__new__(harness.Run)
            run.config, run.evidence = harness.settings(), evidence
            run.places = {"data": "/var/lib/kyubi", "settings": "/etc/kyubi", "program": "/opt/kyubi"}
            values = run.nexo_values("198.51.100.1")
            self.assertEqual(values["role"], "nexo")
            self.assertEqual(values["secretRefs"], ["nexo-keys"])
            document = tomllib.loads(values["settings"])
            self.assertEqual(document["door"]["bind"], "0.0.0.0:8443")
            self.assertEqual(document["engine"]["directory"], "/var/lib/kyubi/central")
            self.assertTrue(document["door"]["tls"]["private_key_reference"].startswith("env:"))
            everything = json.dumps(values)
            for key in ("ca.key", "server.key"):
                secret = (evidence / "pki" / key).read_text().strip().splitlines()[1]
                self.assertNotIn(secret, everything)


if __name__ == "__main__":
    unittest.main()
