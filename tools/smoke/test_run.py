"""Small contract checks for the data-driven rehearsal, not simulator substitutes."""
import json
import contextlib
import io
from pathlib import Path
import runpy
import subprocess
import tempfile
import tomllib
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[2]
RUN = runpy.run_path(str(Path(__file__).with_name("run.py")))


class Contract(unittest.TestCase):
    def test_transient_snapshot_error_does_not_hide_an_unmet_condition(self):
        clock = Mock()
        clock.monotonic.side_effect = [0, 0, 1, 2]
        check = Mock(side_effect=[PermissionError("brief snapshot replacement"), False])
        policy = dict(RUN["POLICY"], deadline_seconds=2)
        with patch.dict(RUN["wait"].__globals__, time=clock, POLICY=policy):
            with self.assertRaisesRegex(RuntimeError, "^deadline elapsed$"):
                RUN["wait"](check)

    def test_exact_number_feature_cannot_leak_into_shared_serde_codecs(self):
        for path in [ROOT / "Cargo.toml", *(ROOT / "crates").glob("*/Cargo.toml")]:
            document = tomllib.loads(path.read_text(encoding="utf-8"))
            groups = [document, document.get("workspace", {})]
            groups.extend(document.get("target", {}).values())
            for group in groups:
                for section in ("dependencies", "dev-dependencies", "build-dependencies"):
                    for name, dependency in group.get(section, {}).items():
                        if isinstance(dependency, dict) and dependency.get("package", name) == "serde_json":
                            self.assertNotIn("arbitrary_precision", dependency.get("features", []),
                                             f"{path}: keep exact numbers at the payload boundary; this feature changes unrelated codecs")

    def test_smoke_uses_shipping_readiness_without_a_fixture_override(self):
        self.assertNotIn("workspace_settings", RUN["POLICY"])
        shipped = tomllib.loads((ROOT / "config/runtime-defaults.toml").read_text())
        source = tomllib.loads((ROOT / "config/source-process-defaults.toml").read_text())
        self.assertGreaterEqual(shipped["runtime"]["handover_timeout_ms"], source["request_timeout_ms"])

    def test_incremental_read_requests_start_after_the_previous_observed_record(self):
        cli = Mock(side_effect=['{"record":17}\n{"record":19}\n', '{"record":20}\n', ''])
        first = RUN["rows"](cli, 17)
        second = RUN["rows"](cli, first[-1]["record"] + 1)
        third = RUN["rows"](cli, second[-1]["record"] + 1)
        self.assertEqual([r["record"] for r in first + second + third], [17, 19, 20])
        self.assertEqual([call.args[2] for call in cli.call_args_list], ["17", "20", "21"])

    def test_failed_command_keeps_both_output_streams(self):
        output = io.StringIO()
        result = subprocess.CompletedProcess(["fixture"], 7, "test evidence\n", "cause\n")
        with patch("subprocess.run", return_value=result), contextlib.redirect_stdout(output):
            with self.assertRaisesRegex(RuntimeError, "exited 7: cause"):
                RUN["command"](["fixture"])
        self.assertEqual(output.getvalue(), "test evidence\ncause\n")

    def test_timed_out_command_keeps_partial_bytes_and_original_error(self):
        output = io.StringIO()
        error = subprocess.TimeoutExpired(["fixture"], 1, output=b"partial \xff\n", stderr=b"cause\n")
        with patch("subprocess.run", side_effect=error), contextlib.redirect_stdout(output):
            with self.assertRaises(subprocess.TimeoutExpired) as caught:
                RUN["command"](["fixture"])
        self.assertIs(caught.exception, error)
        self.assertEqual(output.getvalue(), "partial \ufffd\ncause\n")

    def test_successful_command_returns_exact_output_without_printing_it(self):
        output = io.StringIO()
        result = subprocess.CompletedProcess(["fixture"], 0, '{"exact":true}\n', "")
        with patch("subprocess.run", return_value=result), contextlib.redirect_stdout(output):
            self.assertEqual(RUN["command"](["fixture"]), result.stdout)
        self.assertEqual(output.getvalue(), "")

    def test_main_distinguishes_pass_skip_and_failure(self):
        for outcomes, expected in (([None, None], 0),
                                   ([RUN["Skip"]("missing tool"), None], 2),
                                   ([RuntimeError("broken fixture"), None], 1),
                                   ([RUN["Skip"]("missing tool"), RuntimeError("broken fixture")], 1)):
            with self.subTest(expected=expected), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                connector = root / "connectors" / "fixture"
                connector.mkdir(parents=True)
                (connector / "smoke.toml").write_text('[[case]]\nid = "fixture"\n')
                evidence = Mock(path=root, owner="fixture-owner")
                storage = dict(expire=Mock(), Evidence=Mock(return_value=evidence))
                execute = Mock(side_effect=outcomes)
                with patch.dict(RUN["main"].__globals__, ROOT=root, STORAGE=storage,
                                trim_build=Mock(), build_contract=Mock(),
                                validate_images=Mock(), execute=execute), \
                     patch("sys.argv", ["run.py", "--no-build"]), \
                     contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(RUN["main"](), expected)
                self.assertEqual(execute.call_count, 2)

    def test_declared_contract_target_and_build_deduplication(self):
        with tempfile.TemporaryDirectory() as directory:
            artifact = Path(directory) / "contract"
            compiled = Path(directory) / "built"
            compiled.write_bytes(b"inert fixture")
            calls = []
            def build(argv, **kwargs):
                calls.append(argv)
                return json.dumps(dict(reason="compiler-artifact", executable=str(compiled), target=dict(name="business_contract")))
            case = dict(contract_package="example-package", contract_test="business_contract", contract_artifact=str(artifact))
            with patch.dict(RUN["build_contract"].__globals__, command=build, PREBUILT=False, CONTRACTS_BUILT=set()):
                RUN["build_contract"](case)
                RUN["build_contract"](case)
            self.assertEqual(len(calls), 1)
            self.assertIn("example-package", calls[0])
            self.assertIn("business_contract", calls[0])
            self.assertEqual(artifact.read_bytes(), compiled.read_bytes())

    def test_housekeeping_failure_warns_once_and_does_not_stop_smoke(self):
        for error in ("Cargo lock busy", "limit cannot be met\nprotected artifacts retained"):
            output = io.StringIO()
            result = subprocess.CompletedProcess(["fixture"], 1, "cleanup diagnostic\n", error)
            with patch("subprocess.run", return_value=result), contextlib.redirect_stdout(output):
                RUN["trim_build"]()
                continued = True
            self.assertTrue(continued)
            self.assertEqual(len(output.getvalue().splitlines()), 1)
            self.assertTrue(output.getvalue().startswith("WARNING: build cleanup deferred:"))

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
                for field in (("artifact", "settings") if "names" in case else ("artifact", "simulator_command", "ready_line", "settings")):
                    self.assertIn(field, case)
                self.assertTrue("package_command" in case or "manifest_command" in case)
                if "contract_package" in case:
                    self.assertTrue("business" in case or "names" in case, "The resource table must belong to its case, not the TOML root")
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

    def test_restart_counts_only_new_records_even_when_old_names_differ(self):
        old = [{"kind":"reading", "record":1, "name":"old-label"}]
        opened = [{"kind":"other", "record":2}]
        self.assertEqual(RUN["fresh_counts"](old + opened, 1), {})
        fresh = [{"kind":"reading", "record":3, "name":"new-label"}]
        self.assertEqual(RUN["fresh_counts"](old + opened + fresh, 1), {"new-label":1})

    def test_delivery_waits_for_a_fixed_fresh_snapshot_while_the_live_head_advances(self):
        capture = RUN["snapshot_target"]
        fence = None
        ready = []
        for head in (2, 3, 4):
            current = [{"record": n} for n in range(1, head + 1)]
            fence = capture(fence, current, 1)
            remote = set(range(1, head))  # Independent observer is always one poll behind.
            target = {row["record"] for row in fence[1]}
            ready.append(target.issubset(remote))
        self.assertEqual(ready, [False, True, True])
        self.assertEqual(target, {1, 2})
        self.assertFalse(target.issubset({2, 3, 4}))  # A lost target record still fails.
        restarted = capture(fence, [{"record": 5}, {"record": 6}], 5)
        self.assertEqual(restarted, (5, [{"record": 5}, {"record": 6}]))
        self.assertEqual(capture(None, [{"record": 7}], 5), (5, [{"record": 7}]))

    def test_a_context_record_is_not_expected_on_the_evidence_stream(self):
        # A destination publishes a context snapshot apart from sealed evidence, or not at all.
        current = [{"kind": "other", "record": 1}, {"kind": "context", "record": 2},
                   {"kind": "reading", "record": 3}]
        for path in (ROOT / "connectors").glob("*/smoke.toml"):
            for case in tomllib.loads(path.read_text())["case"]:
                if "feed" in case:
                    self.assertNotIn("context", case["consumed_kinds"], case["id"])
        relevant = {row["record"] for row in current if row["kind"] in ("reading", "gap", "other")}
        self.assertTrue(relevant.issubset({1, 3}))

    def test_the_acknowledged_position_must_cover_the_target(self):
        status = {"faces": [{"name": "other-destination", "acknowledged": 9},
                            {"name": "destination", "acknowledged": 40}]}
        current = [{"record": n} for n in range(1, 44)]
        self.assertEqual(RUN["acknowledged_by"](status, "destination"), 40)
        self.assertFalse(RUN["covers"](40, current))
        self.assertTrue(RUN["covers"](43, current))
        self.assertFalse(RUN["covers"](RUN["acknowledged_by"]({"faces": []}, "destination"), current))

    def test_only_declared_identical_refreshes_can_repeat(self):
        rows = [{"kind":"reading", "record":1}, {"kind":"reading", "record":2}]
        messages = [{"sequence":1,"payload":[1]}, {"sequence":2,"payload":[2]}, {"sequence":1,"payload":[1]}]
        case = {"consumed_kinds":["reading"]}
        with self.assertRaisesRegex(RuntimeError, "duplicate"):
            RUN["check_delivery"](case, rows, messages)
        case["duplicates"] = "identical-state"
        RUN["check_delivery"](case, rows, messages)
        with self.assertRaisesRegex(RuntimeError, "changed"):
            RUN["check_delivery"](case, rows, messages[:-1]+[{"sequence":1,"payload":[9]}])

    def test_a_second_log_at_the_same_sequence_is_not_a_repeat(self):
        rows = [{"kind":"reading", "record":1}, {"kind":"reading", "record":2}]
        messages = [{"log":"policy","sequence":1,"evidence":[7]},
                    {"log":"main","sequence":1,"evidence":[1]}, {"log":"main","sequence":2,"evidence":[2]}]
        case = {"consumed_kinds":["reading"], "duplicates":"identical-evidence"}
        self.assertEqual(RUN["check_delivery"](case, rows, messages), {"unique":3,"replayed":0,"policy":"identical-evidence"})
        case["duplicates"] = "reject"
        RUN["check_delivery"](case, rows, messages)
        with self.assertRaisesRegex(RuntimeError, "duplicate"):
            RUN["check_delivery"](case, rows, messages + [{"log":"main","sequence":2,"evidence":[2]}])
        with self.assertRaisesRegex(RuntimeError, "missing or reordered"):
            RUN["check_delivery"](case, rows, [messages[0], messages[2], messages[1]])

    def test_replay_preserves_metric_evidence_and_reports_ambiguity(self):
        case={"consumed_kinds":["reading"],"duplicates":"identical-evidence"}
        rows=[{"kind":"reading","record":1}]
        messages=[{"sequence":1,"payload":[1],"evidence":[9]},{"sequence":1,"payload":[2],"evidence":[9]}]
        self.assertEqual(RUN["check_delivery"](case,rows,messages),{"unique":1,"replayed":1,"policy":"identical-evidence"})
        messages[1]["evidence"]=[8]
        with self.assertRaisesRegex(RuntimeError,"changed"):
            RUN["check_delivery"](case,rows,messages)

    def test_refresh_policy_cannot_hide_missing_or_reordered_new_records(self):
        case = {"consumed_kinds":["reading"], "duplicates":"identical-state"}
        rows = [{"kind":"reading","record":1}, {"kind":"reading","record":2}]
        for messages in [[{"sequence":1}], [{"sequence":2},{"sequence":1}]]:
            with self.assertRaisesRegex(RuntimeError, "missing or reordered"):
                RUN["check_delivery"](case, rows, messages)

    def test_recovered_tail_and_previous_worker_cannot_satisfy_restart(self):
        selected = ["source"]
        self.assertIsNone(RUN["reading_floor"]({"sources":[{"device":"source","epoch":1}]},21,selected))
        floor = RUN["reading_floor"]({"sources":[{"device":"source","epoch":35}]},21,selected)
        recovered = [{"kind":"reading","record":22,"name":"point"}, {"kind":"other","record":35}]
        self.assertEqual(RUN["fresh_counts"](recovered, floor), {})
        self.assertEqual(RUN["fresh_counts"](recovered+[{"kind":"reading","record":37,"name":"point"}],floor), {"point":1})


if __name__ == "__main__":
    unittest.main()
