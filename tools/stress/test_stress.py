"""Regression checks for the tool's ability to fail, not adapter substitutes."""
import contextlib
import copy
import importlib.util
import json
from pathlib import Path
import runpy
import tempfile
import threading
import unittest
from unittest.mock import Mock, patch

HERE = Path(__file__).resolve().parent
RUN = runpy.run_path(str(HERE / "run.py"))
COUNT = RUN["COUNT"]


class Counting(unittest.TestCase):
    def test_start_observes_resources_before_the_running_line(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)/"collector.log"
            path.write_text("")
            child = Mock(path=path)
            exercise = RUN["Exercise"](dict(id="fixture", fixture="fixture"), {},
                                       RUN["POLICY"], "short", Mock(path=Path(directory)), Mock())
            def observe():
                self.assertIs(exercise.collector, child)
                self.assertEqual(path.read_text(), "")
                path.write_text(RUN["SMOKE"]["POLICY"]["collector_ready_line"])
            def wait(check, children, observe):
                self.assertEqual(children, [child])
                observe()
                self.assertTrue(check())
            owned = []
            factory = Mock(return_value=child)
            environment = {"UNCHANGED": "yes"}
            with patch.dict(RUN["SMOKE"], Owned=factory, wait=wait):
                exercise.start(dict(binary="binary", config="config"), environment, owned, observe)
            self.assertEqual(owned, [child])
            self.assertEqual(factory.call_args.kwargs["env"], environment)
            self.assertEqual(environment, {"UNCHANGED": "yes"})

    def test_startup_safety_observation_escapes_the_shared_readiness_retry(self):
        check = Mock(return_value=False)
        observe = Mock(side_effect=RuntimeError("Low memory; no automatic restart"))
        with self.assertRaisesRegex(RuntimeError, "Low memory"):
            RUN["SMOKE"]["wait"](check, observe=observe)
        observe.assert_called_once()
        check.assert_not_called()

    def test_snapshot_retries_only_windows_replace_errors_and_never_partial_json(self):
        read = RUN["MEASURE"]["snapshot"]
        policy = dict(RUN["POLICY"], snapshot_read_attempts=2)
        for code in (5, 32):
            error = PermissionError("atomic replacement sharing race")
            error.winerror = code
            with tempfile.TemporaryDirectory() as directory:
                path = Path(directory) / "operations.json"
                path.write_text('{"raw_head":17}')
                original = RUN["MEASURE"]["cache_open"]
                calls = []
                def open_file(p, *args, **kwargs):
                    calls.append(p)
                    if len(calls) == 1:
                        raise error
                    return original(p, *args, **kwargs)
                with patch.dict(read.__globals__, cache_open=open_file):
                    self.assertEqual(read(path, policy), dict(raw_head=17))
                with patch.dict(read.__globals__, cache_open=Mock(side_effect=error)):
                    opened = read.__globals__["cache_open"]
                    with self.assertRaises(PermissionError):
                        read(path, policy)
                    self.assertEqual(opened.call_count, 2)
                for failure in (PermissionError("permanent permission"), FileNotFoundError(), OSError("disk")):
                    with patch.dict(read.__globals__, cache_open=Mock(side_effect=failure)):
                        opened = read.__globals__["cache_open"]
                        with self.assertRaises(type(failure)):
                            read(path, policy)
                        self.assertEqual(opened.call_count, 1)
                path.write_text('{"raw_head":')
                with self.assertRaises(json.JSONDecodeError):
                    read(path, policy)
                with self.assertRaisesRegex(RuntimeError, "input budget"):
                    read(path, dict(policy, maximum_line_bytes=1))

    def test_snapshot_reads_whole_files_during_atomic_publication(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "operations.json"
            path.write_text(json.dumps(dict(generation=0, values=[0]*256)))
            stop = threading.Event()
            errors = []
            def publish():
                try:
                    for generation in range(1, 201):
                        temporary = path.with_suffix(".tmp")
                        temporary.write_text(json.dumps(dict(generation=generation, values=[generation]*256)))
                        # Existing publication is replace, never truncate the live name.
                        # A Python reader may briefly deny replacement on Windows.
                        while not stop.is_set():
                            try:
                                temporary.replace(path)
                                break
                            except PermissionError:
                                RUN["MEASURE"]["time"].sleep(0.001)
                except BaseException as error:
                    errors.append(error)
                finally:
                    stop.set()
            writer = threading.Thread(target=publish)
            writer.start()
            reads = 0
            try:
                while not stop.is_set() or reads == 0:
                    row = RUN["MEASURE"]["snapshot"](path, RUN["POLICY"])
                    self.assertEqual(row["values"], [row["generation"]]*256)
                    reads += 1
            finally:
                stop.set()
                writer.join(timeout=5)
            self.assertFalse(writer.is_alive())
            self.assertEqual(errors, [])
            self.assertGreater(reads, 0)

    def test_case_duration_and_restart_reserve_are_captured_without_changing_defaults(self):
        case = next(case for case in RUN["cases"]() if "length_seconds" in case)
        original = copy.deepcopy(RUN["POLICY"])
        configured, _ = RUN["run_policy"](case, "short")
        self.assertEqual(configured["length"]["short"]["seconds"], case["length_seconds"]["short"])
        self.assertEqual(configured["restart_reserve_seconds"], case["restart_reserve_seconds"])
        self.assertEqual(sum(phase["kills"] for phase in configured["phase"]), 15)
        self.assertEqual(RUN["POLICY"], original)
        long, _ = RUN["run_policy"](case, "long")
        self.assertEqual(long["length"]["long"], original["length"]["long"])

    def test_integrity_failure_is_not_hidden_by_an_unrelated_resource_failure(self):
        result = dict(counting_complete=True, silently_lost=3, budget_error="CPU budget exceeded")
        cause = RUN["failure_cause"](result)
        self.assertTrue(cause.startswith("3 readings are not explained by sealed gaps"))
        self.assertIn("CPU budget exceeded", cause)
        result["counting_complete"] = False
        self.assertEqual(RUN["failure_cause"](result), "CPU budget exceeded")
        self.assertIn("Fresh channels", RUN["failure_cause"](dict(restart_readiness_complete=False)))

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.ledger = COUNT["Ledger"](Path(self.directory.name) / "counts.db", 100, "evidence")
        self.addCleanup(self.ledger.close)

    def fixture(self, sent=(1, 2, 3), sealed=(1, 2, 3), delivered=(1, 2, 3)):
        for value in sent:
            self.ledger.sent(dict(channel="source/point", value=value))
        for sequence in sealed:
            self.ledger.sealed(dict(record=sequence, kind="reading", name="source/point", value=sequence))
        for sequence in delivered:
            self.ledger.delivered(dict(sequence=sequence, evidence=[sequence]))

    def test_normal_store_forward_matches_all_three_independent_counts(self):
        self.fixture()
        result = self.ledger.compare()
        self.assertTrue(result["passed"])
        self.assertEqual([result[k] for k in ("sent", "in_log", "at_destination", "lost", "doubled", "out_of_order")], [3, 3, 3, 0, 0, 0])

    def test_readback_lag_can_confirm_the_deadline_prefix_but_later_data_cannot(self):
        self.fixture(sent=(1, 2), sealed=(1,), delivered=(1,))
        self.assertFalse(self.ledger.initial_ready(2, 2, through=2))
        self.ledger.sealed(dict(record=2, kind="reading", name="second", value=1))
        self.assertTrue(self.ledger.initial_ready(2, 2, through=2))
        self.ledger.sealed(dict(record=3, kind="reading", name="late", value=1))
        self.assertFalse(self.ledger.initial_ready(3, 3, through=2))
        self.assertTrue(self.ledger.initial_ready(3, 3, through=3))
        self.assertTrue(self.ledger.initial_ready(2, 2, since=1))
        self.assertFalse(self.ledger.initial_ready(3, 3, since=1))
        self.assertFalse(self.ledger.initial_ready(2, 2, since=2))

    def test_simulator_claims_more_than_arrives_at_the_log(self):
        self.fixture(sealed=(1, 3), delivered=(1, 3))
        result = self.ledger.compare()
        self.assertFalse(result["passed"])
        self.assertEqual(result["lost_before_seal"], 1)

    def test_destination_double_drops_one_and_is_caught(self):
        self.fixture(delivered=(1, 3))
        result = self.ledger.compare()
        self.assertFalse(result["passed"])
        self.assertEqual(result["lost_after_seal"], 1)

    def test_simulator_sending_fewer_than_it_claims_is_not_a_success(self):
        self.fixture(sent=(1, 2), sealed=(1, 2), delivered=(1, 2))
        self.assertFalse(self.ledger.compare(claimed_sent=3)["passed"])

    def gap(self, record=2, channel="source/point", start=10, end=20):
        self.ledger.sealed(dict(record=record, kind="gap", name=channel,
                                last_seen_ms=start, time_ms=end))

    def test_missing_send_between_sealed_values_is_declared_once_for_overlapping_gaps(self):
        for value in (1, 2, 3):
            self.ledger.sent(dict(channel="source/point", value=value))
        for sequence, value in ((1, 1), (4, 3)):
            self.ledger.sealed(dict(record=sequence, kind="reading", name="source/point", value=value))
            self.ledger.delivered(dict(sequence=sequence))
        self.gap(2)
        self.gap(3)
        self.gap(5, "other")
        result = self.ledger.compare()
        self.assertTrue(result["passed"])
        self.assertEqual((result["declared_lost"], result["silently_lost"], result["lost"]), (1, 0, 0))
        self.assertEqual((result["sealed_gaps"], result["gaps_covering_no_sent"]), (3, 1))
        self.assertEqual(list(self.ledger.missing()), [dict(channel="source/point", value=2,
                         time_ms=None, gap_record=2, classification="declared")])

    def test_wrong_channel_or_gap_outside_reading_order_cannot_hide_loss(self):
        self.fixture(sealed=(1, 3), delivered=(1, 3))
        self.gap(channel="other")
        self.gap(4)  # After the next sealed value, not over the missing value.
        result = self.ledger.compare()
        self.assertFalse(result["passed"])
        self.assertEqual((result["declared_lost"], result["silently_lost"]), (0, 1))

    def test_clocks_and_numeric_value_order_do_not_define_possible_loss(self):
        for value, clock in ((900, 30), (-5, 5), (1, 1)):
            self.ledger.sent(dict(channel="source/point", value=value, time_ms=clock))
        for sequence, value in ((1, 900), (3, 1)):
            self.ledger.sealed(dict(record=sequence, kind="reading", name="source/point", value=value))
            self.ledger.delivered(dict(sequence=sequence))
        self.gap(start=100, end=10)  # Receive clock moved backwards; order did not.
        result = self.ledger.compare()
        self.assertTrue(result["passed"])
        self.assertEqual((result["declared_lost"], result["silently_lost"]), (1, 0))

    def test_interleaved_channels_keep_their_own_gap_anchors(self):
        for channel in ("source/point", "other"):
            for value in (1, 2, 3):
                self.ledger.sent(dict(channel=channel, value=value))
        for sequence, channel, value in ((1, "source/point", 1), (2, "other", 1),
                                         (4, "other", 3), (5, "source/point", 3)):
            self.ledger.sealed(dict(record=sequence, kind="reading", name=channel, value=value))
            self.ledger.delivered(dict(sequence=sequence))
        self.gap(3)
        result = self.ledger.compare()
        self.assertEqual((result["declared_lost"], result["silently_lost"]), (1, 1))
        self.assertFalse(result["passed"])

    def test_open_gap_edges_extend_only_through_captured_sends(self):
        self.fixture(sealed=(1,), delivered=(1,))
        self.gap()
        self.assertEqual(self.ledger.compare()["declared_lost"], 2)
        self.ledger.sealed(dict(record=4, kind="reading", name="source/point", value=3))
        self.ledger.delivered(dict(sequence=4))
        self.ledger.sent(dict(channel="source/point", value=4))
        result = self.ledger.compare()
        self.assertEqual((result["declared_lost"], result["silently_lost"]), (1, 1))

    def test_unwitnessed_neighbour_cannot_be_skipped_for_an_older_anchor(self):
        self.fixture(sealed=(1,), delivered=(1,))
        self.ledger.sealed(dict(record=2, kind="reading", name="source/point", value=99))
        self.ledger.delivered(dict(sequence=2))
        self.gap(3)
        self.ledger.sealed(dict(record=4, kind="reading", name="source/point", value=3))
        self.ledger.delivered(dict(sequence=4))
        result = self.ledger.compare()
        self.assertEqual((result["declared_lost"], result["gaps_covering_no_sent"]), (0, 0))

    def test_gap_before_first_reading_accounts_for_earlier_captured_sends(self):
        self.fixture(sealed=(3,), delivered=(3,))
        self.gap(1)
        result = self.ledger.compare()
        self.assertTrue(result["passed"])
        self.assertEqual(result["declared_lost"], 2)

    def test_ambiguous_anchor_does_not_establish_a_loss_window(self):
        self.fixture(sealed=(1, 3), delivered=(1, 3))
        self.ledger.sent(dict(channel="source/point", value=1))
        self.gap()
        result = self.ledger.compare()
        self.assertFalse(result["passed"])
        self.assertEqual((result["declared_lost"], result["ambiguous_sent"]), (0, 1))

    def test_gap_never_excuses_a_destination_drop(self):
        self.fixture(delivered=(1, 3))
        self.ledger.db.execute("UPDATE sent SET time_ms=15")
        self.gap(4)
        result = self.ledger.compare()
        self.assertFalse(result["passed"])
        self.assertEqual((result["declared_lost"], result["silently_lost"]), (0, 1))

    def test_invalid_clock_metadata_is_still_refused(self):
        with self.assertRaisesRegex(ValueError, "gap clock metadata"):
            self.gap(start="30", end=20)
        with self.assertRaisesRegex(ValueError, "sent-ledger"):
            self.ledger.sent(dict(channel="a", value=1, time_ms="15"))

    def test_queue_retransmission_must_be_witnessed_and_declared(self):
        self.fixture()
        self.ledger.sent(dict(channel="source/point", value=3, replayed=True))
        self.assertFalse(self.ledger.compare()["passed"])
        result = self.ledger.compare(producer_replays=True)
        self.assertTrue(result["passed"])
        self.assertEqual((result["sent"], result["sent_attempts"]), (3, 4))
        with self.assertRaisesRegex(ValueError, "no independently witnessed"):
            self.ledger.sent(dict(channel="source/point", value=4, replayed=True))

    def test_reordered_delivery_is_not_hidden_by_equal_counts(self):
        self.fixture(delivered=(1, 3, 2))
        self.assertEqual(self.ledger.compare()["out_of_order"], 1)

    def test_repeats_require_an_explicit_policy_and_do_not_hide_loss(self):
        self.fixture(delivered=(1, 2, 2, 3))
        self.assertFalse(self.ledger.compare()["passed"])
        self.assertTrue(self.ledger.compare(destination_repeats=True)["passed"])
        self.ledger.db.execute("DELETE FROM delivered WHERE sequence=3")
        self.assertFalse(self.ledger.compare(destination_repeats=True)["passed"])

    def test_order_is_per_channel_not_a_false_global_value_sort(self):
        for channel in ("a", "b"):
            for value in (1, 2):
                self.ledger.sent(dict(channel=channel, value=value))
        for sequence, (channel, value) in enumerate((("a", 1), ("b", 1), ("b", 2), ("a", 2)), 1):
            self.ledger.sealed(dict(record=sequence, kind="reading", name=channel, value=value))
            self.ledger.delivered(dict(sequence=sequence))
        self.assertTrue(self.ledger.compare()["passed"])

    def test_allowed_replay_must_keep_identical_evidence(self):
        self.fixture(delivered=(1, 2, 2, 3))
        self.ledger.db.execute("UPDATE delivered SET stamp='changed' WHERE ordinal=3")
        result = self.ledger.compare(destination_repeats=True)
        self.assertFalse(result["passed"])
        self.assertEqual(result["changed_repeats"], 1)

    def test_internal_sql_never_interpolates_a_source_name(self):
        name = "a'); DROP TABLE sent; --"
        for value in (1, 2, 3):
            self.ledger.sent(dict(channel=name, value=value))
        for value in (1, 3):
            self.ledger.sealed(dict(record=value, kind="reading", name=name, value=value))
            self.ledger.delivered(dict(sequence=value))
        self.gap(channel=name)
        result = self.ledger.compare()
        self.assertTrue(result["passed"])
        self.assertEqual(result["declared_lost"], 1)

    def test_counter_budget_fails_plainly(self):
        self.ledger.maximum = 1
        self.ledger.sent(dict(channel="a", value=1))
        with self.assertRaisesRegex(RuntimeError, "record budget"):
            self.ledger.sent(dict(channel="a", value=2))

    def test_file_tail_ignores_partial_line_but_refuses_truncation_and_large_lines(self):
        path = Path(self.directory.name) / "sent"
        tail = COUNT["Tail"](path, 30)
        path.write_bytes(b'{"value":1}\n{"value":')
        self.assertEqual(list(tail.read()), [dict(value=1)])
        with path.open("ab") as output:
            output.write(b'2}\n')
        self.assertEqual(list(tail.read()), [dict(value=2)])
        path.write_bytes(b"\n")
        with self.assertRaisesRegex(RuntimeError, "truncated"):
            list(tail.read())
        tail = COUNT["Tail"](path, 3)
        path.write_bytes(b'{"x":123}\n')
        with self.assertRaisesRegex(RuntimeError, "line budget"):
            list(tail.read())

    def test_tail_pins_one_byte_head_and_bounds_each_poll(self):
        path = Path(self.directory.name) / "growing"
        path.write_text('{"value":1}\n', encoding="utf-8")
        tail = COUNT["Tail"](path, 100, 1)
        first = tail.read()
        self.assertEqual(next(first), dict(value=1))
        with path.open("a") as output:
            output.write('{"value":2}\n{"value":3}\n')
        self.assertEqual(list(first), [])
        self.assertEqual(list(tail.read()), [dict(value=2)])
        self.assertEqual(list(tail.read()), [dict(value=3)])


class Boundaries(unittest.TestCase):
    def test_readiness_kill_is_witnessed_owned_and_cannot_reuse_a_stale_marker(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            marker = root/"marker"
            exercise = RUN["Exercise"](dict(id="case", fixture="fixture", source="source",
                readiness_kill_marker=str(marker)), {}, RUN["POLICY"], "short", Mock(path=root), Mock())
            child = Mock()
            def witness(check, children):
                self.assertEqual(children, [child])
                marker.touch()
                self.assertTrue(check())
            variables = dict(binary="binary", config=root/"config", state=root/"state")
            with patch.dict(RUN["SMOKE"], Owned=Mock(return_value=child), wait=witness):
                exercise.qualify(dict(id="source"), {}, root/"candidate", variables)
                child.stop.assert_called_once()
                self.assertEqual(exercise.summary["readiness_kill"]["sealed_records"], 0)
                with self.assertRaisesRegex(RuntimeError, "already exists"):
                    exercise.qualify(dict(id="source"), {}, root/"candidate", variables)

    def test_host_size_budget_is_reviewed_through_the_existing_settings_cli(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            def invoke(*args):
                if args[:2] == ("settings", "export"):
                    Path(args[2]).write_text('version=7\nexpected_revision="base"\n[policy.admission]\nmax_capacity=1000000\n')
                if args[:2] == ("settings", "review"):
                    document = RUN["tomllib"].loads(Path(args[2]).read_text())
                    self.assertEqual(document["policy"]["admission"]["max_capacity"], 8388608)
                    return "Review digest: exact-candidate\n"
                return ""
            cli = Mock(side_effect=invoke)
            exercise = RUN["Exercise"](dict(id="fixture", fixture="fixture", host_policy={"admission.max_capacity":8388608}), {},
                                       RUN["POLICY"], "short", Mock(), Mock())
            exercise.configure(cli, dict(work=path))
            self.assertEqual(cli.call_args.args, ("settings", "import", path/"host-settings.toml", "--review", "exact-candidate"))

    def test_pressure_composes_existing_workers_once_and_does_not_recurse(self):
        capture = Mock(return_value=0)
        with patch.dict(RUN["main"].__globals__, cases=lambda: [dict(id="fixture")]), \
             patch.dict(RUN["REPEAT"], run=capture), \
             patch("sys.argv", ["run.py", "--case", "fixture", "--pressure", "--no-build"]):
            self.assertEqual(RUN["main"](), 0)
        policy, name, prepare = capture.call_args.args
        self.assertEqual(policy["runs"], 1)
        self.assertFalse(prepare)
        self.assertNotIn("--pressure", policy["case"][name]["command"])
        self.assertIn("--no-build", policy["case"][name]["command"])

    def test_documented_position_fault_fails_even_with_all_independent_receipts(self):
        observation = json.loads((HERE/"fixtures/lagging-position.json").read_text())
        self.assertTrue(RUN["position_failed"](observation))
        observation["acknowledged"] = observation["head"]
        self.assertFalse(RUN["position_failed"](observation))

    def test_normal_smoke_entry_includes_declared_short_stress_without_running_other_cases(self):
        smoke = RUN["SMOKE"]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root/"connectors/fixture"
            folder.mkdir(parents=True)
            (folder/"stress.toml").write_text('[[case]]\nid="stress-fixture"\nsource="in"\ndestination="out"\n')
            execute = Mock(return_value=0)
            with patch.dict(smoke["main"].__globals__, ROOT=root, run_stress=execute,
                            trim_build=Mock(), STORAGE=dict(expire=Mock())), \
                 patch("sys.argv", ["run.py", "--no-build"]), contextlib.redirect_stdout(__import__("io").StringIO()):
                self.assertEqual(smoke["main"](), 0)
            self.assertEqual(execute.call_count, 1)
            self.assertEqual(execute.call_args.args[0]["id"], "stress-fixture")
            self.assertTrue(execute.call_args.args[2])

    def test_cpu_budget_failure_preserves_measured_values(self):
        fake = Mock()
        fake.NoSuchProcess = ProcessLookupError
        fake.virtual_memory.return_value.available = 100
        root = fake.Process.return_value
        root.pid = 1
        root.children.return_value = []
        root.create_time.return_value = 0
        root.memory_info.return_value = Mock(rss=20, peak_wset=20)
        root.cpu_times.side_effect = [Mock(user=0, system=0), Mock(user=3, system=0)]
        child = Mock()
        child.process.pid = 1
        policy = copy.deepcopy(RUN["POLICY"])
        policy["minimum_free_bytes"] = 1
        with patch.object(RUN["MEASURE"]["time"], "monotonic", side_effect=[0, 1, 2]):
            meter = RUN["MEASURE"]["Meter"](fake, policy, None)
            meter.sample(child, {})
            with self.assertRaises(RUN["MEASURE"]["BudgetExceeded"]) as failure:
                meter.sample(child, {})
        self.assertEqual(failure.exception.totals["collector"]["cpu_percent"], 300)

    def test_one_clock_tick_over_a_millisecond_is_not_a_cpu_rate_and_is_not_dropped(self):
        # The run loop samples again right after a restart's start-up observation. One 10 ms
        # CPU tick over a 1 ms window used to read as 1,000 % and fail the budget.
        fake = Mock()
        fake.NoSuchProcess = ProcessLookupError
        fake.virtual_memory.return_value.available = 100
        root = fake.Process.return_value
        root.pid = 1
        root.children.return_value = []
        root.create_time.return_value = 0
        root.memory_info.return_value = Mock(rss=20, peak_wset=20)
        cpu = [0, 0.5, 0.51, 1.0, 4.0]
        root.cpu_times.side_effect = [Mock(user=value, system=0) for value in cpu]
        child = Mock()
        child.process.pid = 1
        policy = copy.deepcopy(RUN["POLICY"])
        policy["minimum_free_bytes"] = 1
        with patch.object(RUN["MEASURE"]["time"], "monotonic", side_effect=[0, 0, 1, 1.001, 2, 3]):
            meter = RUN["MEASURE"]["Meter"](fake, policy, None)
            meter.sample(child, {})
            self.assertEqual(meter.sample(child, {})["collector"]["cpu_percent"], 50)
            short = meter.sample(child, {})["collector"]
            self.assertEqual(short["cpu_percent"], 50)
            self.assertEqual(short["cpu_seconds"], 0)
            # The tick from the short window is in the next full one: 0.5 s over 1 s.
            full = meter.sample(child, {})["collector"]
            self.assertEqual(full["cpu_percent"], 50)
            self.assertAlmostEqual(full["cpu_seconds"], 0.5)
            # A real overload over a full window still fails the budget.
            with self.assertRaises(RUN["MEASURE"]["BudgetExceeded"]) as failure:
                meter.sample(child, {})
        self.assertEqual(failure.exception.totals["collector"]["cpu_percent"], 300)

    def test_seeded_kills_leave_a_restart_reserve_without_extending_phases(self):
        policy = RUN["POLICY"]
        for seed in range(100):
            rng = RUN["random"].Random(seed)
            for phase in policy["phase"]:
                duration = policy["length"]["short"]["seconds"] * phase["fraction"]
                reserve = policy["restart_reserve_seconds"]
                schedule = RUN["kill_schedule"](rng, duration, phase["kills"], reserve)
                self.assertEqual(len(schedule), phase["kills"])
                self.assertTrue(all(b - a >= reserve for a, b in zip(schedule, schedule[1:])))
                self.assertTrue(all(t <= duration - reserve for t in schedule))

    def test_low_memory_is_a_failure_not_an_automatic_restart(self):
        psutil = Mock()
        psutil.virtual_memory.return_value.available = 1
        with self.assertRaisesRegex(RuntimeError, "no automatic restart"):
            RUN["MEASURE"]["memory_guard"](psutil, 2)

    def test_tool_checks_pinned_checksum_before_execution(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "binary"
            path.write_bytes(b"not the approved executable")
            platform = "windows-amd64" if RUN["os"].name == "nt" else "linux-amd64"
            policy = {platform: dict(path="binary", sha256="00" * 32)}
            with patch.dict(RUN["FAULTS"]["binary"].__globals__, platform=Mock(system=lambda: "Linux", machine=lambda: "AMD64")):
                with self.assertRaisesRegex(RuntimeError, "checksum mismatch"):
                    RUN["FAULTS"]["binary"](Path(directory), policy)

    def test_ports_probe_the_declared_transport_and_use_os_allocation(self):
        smoke = RUN["SMOKE"]
        for name, expected in (("tcp", smoke["socket"].SOCK_STREAM), ("udp", smoke["socket"].SOCK_DGRAM)):
            listener = Mock()
            listener.__enter__ = Mock(return_value=listener)
            listener.__exit__ = Mock(return_value=None)
            listener.getsockname.return_value = ("127.0.0.1", 12345)
            with patch.object(smoke["socket"], "socket", return_value=listener) as create:
                self.assertEqual(smoke["available_port"](name), 12345)
            self.assertEqual(create.call_args.args, (smoke["socket"].AF_INET, expected))
            listener.bind.assert_called_once_with(("127.0.0.1", 0))

    def test_shared_harness_contains_no_protocol_or_vendor_name(self):
        for filename in ("run.py", "measurement.py", "counting.py"):
            text = (HERE / filename).read_text(encoding="utf-8").lower()
            for word in ("opcua", "kafka", "sparkplug", "modbus", "redpanda"):
                self.assertNotIn(word, text)

    def test_the_same_case_has_short_and_long_and_five_kills_per_main_phase(self):
        policy = RUN["POLICY"]
        self.assertGreater(policy["length"]["long"]["seconds"], policy["length"]["short"]["seconds"])
        self.assertEqual(sum(p["kills"] for p in policy["phase"] if p["name"].startswith("outage")), 5)
        self.assertEqual(sum(p["kills"] for p in policy["phase"]), 15)
        for case in RUN["cases"]():
            RUN["run_policy"](case, "short")
            RUN["run_policy"](case, "long")
            source, _ = RUN["smoke_case"](case["source"])
            destination, _ = RUN["smoke_case"](case["destination"])
            self.assertTrue(source["channels"])
            self.assertTrue(destination["consumed_kinds"])


if __name__ == "__main__":
    unittest.main()
