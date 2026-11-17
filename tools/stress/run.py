"""Store-and-forward rehearsal, using the existing package smoke and process tools."""
import argparse
import copy
import json
import math
import os
from pathlib import Path
import random
import re
import runpy
import shutil
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
runpy.run_path(str(ROOT / "tools/python_runtime.py"))["ensure"]()
import tomllib

HERE = Path(__file__).resolve().parent
SMOKE = runpy.run_path(str(ROOT / "tools/smoke/run.py"))
REPEAT = runpy.run_path(str(ROOT / "tools/repeat-load.py"))
COUNT = runpy.run_path(str(HERE / "counting.py"))
MEASURE = runpy.run_path(str(HERE / "measurement.py"))
FAULTS = runpy.run_path(str(HERE / "toxiproxy.py"))
POLICY = tomllib.loads((HERE / "settings.toml").read_text(encoding="utf-8"))


def cases():
    return SMOKE["stress_cases"]()


def smoke_case(name):
    matches = [(case, str(path.relative_to(ROOT)))
               for path in sorted((ROOT / "connectors").glob("*/smoke.toml"))
               for case in tomllib.loads(path.read_text(encoding="utf-8"))["case"] if case["id"] == name]
    if len(matches) != 1:
        raise ValueError("Stress case must select one existing smoke case: " + name)
    return copy.deepcopy(matches[0])


def validate(policy, case, length):
    if type(policy["snapshot_read_attempts"]) is not int:
        raise ValueError("Snapshot read attempts must be an integer")
    for key in ("poll_seconds", "catchup_seconds", "counting_seconds", "warmup_seconds", "minimum_free_bytes", "minimum_free_disk_bytes",
                "maximum_processes", "maximum_records", "maximum_line_bytes", "tail_lines_per_poll", "restart_reserve_seconds", "cleanup_seconds",
                "snapshot_read_attempts", "snapshot_read_retry_seconds"):
        if type(policy[key]) not in (int, float) or not math.isfinite(policy[key]) or policy[key] <= 0:
            raise ValueError("Invalid stress budget: " + key)
    if policy["length"][length]["seconds"] <= 0:
        raise ValueError("Stress duration must be positive")
    if case["offered_values_per_second"] > policy["budget"]["offered_values_per_second"]:
        raise ValueError("No collector resource budget declared for the offered rate")
    if not math.isclose(sum(p["fraction"] for p in policy["phase"]), 1):
        raise ValueError("Phase fractions must cover the run exactly")
    if any(p["fraction"] <= 0 or type(p["kills"]) is not int or p["kills"] < 0 for p in policy["phase"]):
        raise ValueError("Invalid phase duration or kill count")
    for phase in policy["phase"]:
        if phase["kills"] and policy["length"][length]["seconds"] * phase["fraction"] / phase["kills"] <= policy["restart_reserve_seconds"]:
            raise ValueError("Phase has no random kill window after the declared restart reserve")


def kill_schedule(rng, duration, count, reserve):
    if not count:
        return []
    slot = duration / count
    # Disjoint random slots leave restart space without extending phase deadlines.
    return [rng.uniform(i * slot, (i + 1) * slot - reserve) for i in range(count)]


def position_failed(observation):
    return observation["independent_receipts_cover"] and not SMOKE["covers"](
        observation["acknowledged"], [{"record": observation["head"]}])


def failure_cause(result):
    details = [str(result[key]) for key in ("error", "counting_error", "position_fault", "budget_error")
               if result.get(key)]
    if result.get("counting_complete") and result.get("silently_lost"):
        details.insert(0, f"{result['silently_lost']} readings are not explained by sealed gaps")
    if result.get("restart_readiness_complete") is False:
        details.append("Fresh channels were not observed within the restart readiness budget")
    return "; ".join(details) or "Counting or catch-up invariants failed; see result.json"


class Exercise:
    def __init__(self, case, source, policy, length, evidence, psutil):
        self.case, self.source, self.policy = case, source, policy
        self.length, self.evidence, self.psutil = length, evidence, psutil
        self.seconds = policy["length"][length]["seconds"]
        self.summary = dict(case=case["id"], length=length, passed=False, counting_complete=False, kills=[], phases=[],
                            fixture=case["fixture"], budget=policy["budget"],
                            collector_environment=policy["collector_environment"],
                            sampling_seconds=policy["poll_seconds"])
        self.proxy = None
        self.collector = None
        self.paused = []
        self.initial_position = None

    def plan(self, plan):
        if len(plan) != 1:
            raise ValueError("Stage one requires exactly one source")
        return [self.source]

    def configure(self, cli, variables):
        changes = self.case.get("host_policy", {})
        if not changes:
            return
        candidate = Path(variables["work"]) / "host-settings.toml"
        cli("settings", "export", candidate)
        document = tomllib.loads(candidate.read_text(encoding="utf-8"))
        for path, value in changes.items():
            group, field = path.split(".")
            if field not in document["policy"][group]:
                raise ValueError("Unknown declared stress host setting: " + path)
            document["policy"][group][field] = value
        candidate.write_text("\n".join(key + " = " + SMOKE["VALUE"](value)
                                        for key, value in document.items()), encoding="utf-8")
        reviewed = cli("settings", "review", candidate)
        cli("settings", "import", candidate, "--review", SMOKE["review_digest"](reviewed))

    def prepare(self, item, variables):
        if item["id"] != self.case["destination"]:
            return
        route = self.case.get("route")
        if route:
            upstream = SMOKE["expand"](route["upstream"], variables)
            variables["proxy_endpoint"] = self.proxy.create(upstream)
            item["settings"][route["setting"]] = route["replacement"]
            for toxic in self.case.get("toxics", []):
                self.proxy.toxic(toxic)

    def qualify(self, item, document, candidate, variables):
        marker = self.case.get("readiness_kill_marker")
        if item["id"] != self.case["source"] or not marker:
            return
        marker = Path(SMOKE["expand"](marker, variables))
        if marker.exists():
            raise RuntimeError("Readiness witness already exists before the owned probe")
        SMOKE["write_candidate"](document, candidate)
        # The marker is a passive fixture observation of readiness work, before
        # measurement starts. Use the existing process-tree owner for the kill.
        probe = SMOKE["Owned"]([variables["binary"], "--config", str(variables["config"]),
                                "connections", "test", str(candidate), "--trust-runtime"],
                               self.evidence.path / "readiness-killed.log")
        try:
            SMOKE["wait"](marker.exists, [probe])
        finally:
            probe.stop()
        if any((Path(variables["state"]) / "raw").glob("*.seg")):
            raise RuntimeError("Read-only readiness probe unexpectedly sealed records")
        self.summary["readiness_kill"] = dict(witness=str(marker), sealed_records=0,
                                              next_start="normal reviewed apply")

    def start(self, variables, environment, owned, observe=lambda: None):
        child = SMOKE["Owned"]([variables["binary"], "--config", str(variables["config"]), "run"],
                                self.evidence.path / f"collector-{len(self.summary['kills'])}.log",
                                env=dict(environment, **self.policy["collector_environment"]))
        owned.append(child)
        self.collector = child
        def ready():
            return SMOKE["POLICY"]["collector_ready_line"] in child.path.read_text(encoding="utf-8", errors="replace")
        SMOKE["wait"](ready, [child], observe=observe)

    def run(self, destination, variables, cli, environment, simulations, owned):
        last_cleanup = time.monotonic()
        def evidence_guard():
            nonlocal last_cleanup
            if time.monotonic() - last_cleanup >= self.policy["cleanup_seconds"]:
                if shutil.disk_usage(self.evidence.path).free < self.policy["minimum_free_disk_bytes"]:
                    raise RuntimeError("Low disk space; stopped without deleting active evidence or restarting")
                self.evidence.enforce()
                last_cleanup = time.monotonic()
        ledger = COUNT["Ledger"](self.evidence.path / "counts.sqlite", self.policy["maximum_records"],
                                  SMOKE["duplicate_field"](destination.get("duplicates", "reject")),
                                  len(self.source["channels"]), evidence_guard)
        meter = MEASURE["Meter"](self.psutil, self.policy, None)
        sent = COUNT["Tail"](self.evidence.path / "sent.jsonl", self.policy["maximum_line_bytes"], self.policy["tail_lines_per_poll"])
        receipts = COUNT["Tail"](Path(variables["receipts"]), self.policy["maximum_line_bytes"], self.policy["tail_lines_per_poll"])
        observed = COUNT["Tail"](self.evidence.path / "read.jsonl", self.policy["maximum_line_bytes"], self.policy["tail_lines_per_poll"])
        source, _, source_child = simulations[0]
        _, _, destination_child = simulations[1]
        artifacts = {MEASURE["normalized"](str(Path(scope["installed_artifact"]).resolve())): "package:" + item["id"] for item, scope, _ in simulations}
        operations = Path(variables["state"]) / "operations.json"
        backlog = 0
        snapshot = {}
        started = time.monotonic()
        catchups = self.summary.setdefault("catchup_windows", [])
        def reconnect_window(name):
            catchups.append(dict(phase=name, head=max(ledger.head(), snapshot.get("raw_head") or 0),
                                 start_seconds=time.monotonic() - started, seconds=None, receipts_cover=False))
        source_paused = []
        target = 0
        auditor = None
        starts = self.summary.setdefault("starts", [])
        def capture_snapshot():
            nonlocal snapshot
            snapshot = MEASURE["snapshot"](operations, self.policy)
        def resources():
            try:
                return meter.sample(self.collector, artifacts)
            except MEASURE["BudgetExceeded"] as error:
                # Keep counting after a resource failure, including during boot.
                # Memory/disk safety floors still abort rather than restart.
                self.summary["budget_error"] = str(error)
                return error.totals
        def start():
            at = time.monotonic()
            previous = max((s.get("epoch") or 0 for s in snapshot.get("sources", [])
                            if s["device"] == source["id"]), default=0)
            row = dict(at_seconds=at-started, previous_epoch=previous,
                       running_line_seconds=None, all_channels_ready_seconds=None)
            starts.append(row)
            last = None
            def observe():
                nonlocal last
                if last is None or time.monotonic()-last >= self.policy["poll_seconds"]:
                    measured = resources()
                    last = time.monotonic()
                    with (self.evidence.path/"startup-measurements.jsonl").open("a", encoding="utf-8") as output:
                        output.write(json.dumps(dict(start=len(starts), at_seconds=last-started,
                                                     resources=measured)) + "\n")
                    evidence_guard()
            self.start(variables, environment, owned, observe)
            row["running_line_seconds"] = time.monotonic()-at
        try:
            # Connection review/tests are outside the measurement window. The
            # simulator keeps its original update loop throughout setup.
            (self.evidence.path / "start").touch()
            start()
            auditor = SMOKE["Owned"]([variables["binary"], "--config", str(variables["config"]), "read", "--since", "1", "--follow", "--json"],
                                      observed.path, env=environment)
            owned.append(auditor)
            def ingest():
                for row in sent.read():
                    ledger.sent(row)
                for row in receipts.read():
                    ledger.delivered(row)
                for row in observed.read():
                    if row["record"] != ledger.head() + 1:
                        raise RuntimeError("Read witness skipped, repeated or reordered a sealed record")
                    ledger.sealed(row)
                ledger.db.commit()
            def sample(output):
                nonlocal backlog, snapshot
                if self.collector.process.poll() is not None:
                    raise RuntimeError("Collector exited unexpectedly; not restarted")
                if source_child.process.poll() is not None or destination_child.process.poll() is not None:
                    raise RuntimeError("A simulator exited; not restarted")
                if auditor.process.poll() is not None:
                    raise RuntimeError("Read-only WAL witness exited; see read.jsonl")
                measured = resources()
                if operations.exists():
                    capture_snapshot()
                    face = next((f for f in snapshot.get("faces", []) if f["name"] == destination["id"]), {})
                    amount = face.get("backlog_records")
                    if amount is None and snapshot.get("raw_head") is not None:
                        amount = snapshot["raw_head"]  # Unknown ack is not zero backlog.
                    backlog = max(backlog, amount or 0)
                ingest()
                row = starts[-1]
                if row["all_channels_ready_seconds"] is None:
                    epoch = max((s.get("epoch") or 0 for s in snapshot.get("sources", [])
                                 if s["device"] == source["id"]), default=0)
                    if epoch > row["previous_epoch"] and ledger.initial_ready(
                            self.case["minimum_initial_readings"],
                            self.case.get("minimum_initial_channels", self.case["minimum_initial_readings"]), since=epoch):
                        row["source_epoch"] = epoch
                        row["all_channels_ready_seconds"] = time.monotonic()-started-row["at_seconds"]
                for window in catchups:
                    if window["seconds"] is None:
                        window["receipts_cover"] = window["receipts_cover"] or ledger.prefix_delivered(window["head"], destination["consumed_kinds"])
                        if (window["receipts_cover"] and ledger.head() >= window["head"] and
                                SMOKE["covers"](SMOKE["acknowledged_by"](snapshot, destination["id"]), [{"record": window["head"]}])):
                            window["seconds"] = time.monotonic() - started - window["start_seconds"]
                output.write(json.dumps(dict(at_seconds=time.monotonic() - started,
                                            resources=measured, budget_failed="budget_error" in self.summary, head=snapshot.get("raw_head"),
                                            instance=snapshot.get("instance"), sealed_values=snapshot.get("sealed_values"),
                                            sealed_gaps=snapshot.get("sealed_gaps"),
                                            phase=self.summary["phases"][-1]["name"] if self.summary["phases"] else None,
                                            acknowledged=SMOKE["acknowledged_by"](snapshot, destination["id"]))) + "\n")
                output.flush()
                evidence_guard()

            with (self.evidence.path / "measurements.jsonl").open("w", encoding="utf-8") as output:
                # Check a fixed real WAL prefix against independent receipts AND position.
                # A broker containing the bytes does not prove that restart is safe.
                def source_ready(through=None):
                    epoch = starts[-1].get("source_epoch")
                    if not operations.exists() or epoch is None:
                        return False
                    return ledger.initial_ready(self.case["minimum_initial_readings"],
                        self.case.get("minimum_initial_channels", self.case["minimum_initial_readings"]), through, since=epoch)
                initial_deadline = time.monotonic() + self.policy["warmup_seconds"]
                while not source_ready():
                    sample(output)
                    if any((s.get("link") or {}).get("state") == "failed" for s in snapshot.get("sources", [])):
                        raise RuntimeError("Source failed before the declared initial readings; see collector log")
                    if time.monotonic() >= initial_deadline:
                        # Freeze the already-sealed prefix at the readiness deadline.
                        # Readback may lag, but data arriving after this fence cannot
                        # turn a late source into a successful readiness result.
                        fence = snapshot.get("raw_head") or 0
                        confirming = time.monotonic()
                        while ledger.head() < fence and time.monotonic() - confirming < self.policy["counting_seconds"]:
                            sample(output)
                            time.sleep(self.policy["poll_seconds"])
                        self.summary["warmup_witness"] = dict(head=fence,
                            confirmation_seconds=time.monotonic() - confirming)
                        if ledger.head() < fence:
                            raise RuntimeError("Warm-up witness did not reach the sealed deadline prefix")
                        if not source_ready(fence):
                            raise RuntimeError("Source did not produce the declared initial readings within warm-up")
                        break
                    time.sleep(self.policy["poll_seconds"])
                target = ledger.head()
                until = time.monotonic() + self.policy["warmup_seconds"]
                covered = False
                while time.monotonic() < until:
                    sample(output)
                    covered = covered or ledger.prefix_delivered(target, destination["consumed_kinds"])
                    if covered and SMOKE["covers"](SMOKE["acknowledged_by"](snapshot, destination["id"]), [{"record": target}]):
                        break
                    time.sleep(self.policy["poll_seconds"])
                self.initial_position = dict(head=target,
                                             independent_receipts_cover=covered,
                                             acknowledged=SMOKE["acknowledged_by"](snapshot, destination["id"]))
                self.summary["initial_position"] = self.initial_position
                rng = random.Random(self.policy["random_seed"])
                for phase in self.policy["phase"]:
                    duration = self.seconds * phase["fraction"]
                    schedule = kill_schedule(rng, duration, phase["kills"], self.policy["restart_reserve_seconds"])
                    phase_started = time.monotonic()
                    if not phase["available"]:
                        if self.case.get("route"):
                            self.proxy.available(False)
                        if self.case.get("down_commands"):
                            for argv in SMOKE["expand"](self.case["down_commands"], variables):
                                SMOKE["command"](argv)
                        else:
                            self.paused = MEASURE["suspend_tree"](self.psutil, destination_child)
                    else:
                        if self.summary.get("destination_down"):
                            reconnect_window(phase["name"])
                        if self.paused or self.summary.get("destination_down"):
                            for argv in SMOKE["expand"](self.case.get("up_commands", []), variables):
                                SMOKE["command"](argv)
                        MEASURE["resume"](self.paused, self.psutil)
                        self.paused = []
                        if self.case.get("route"):
                            self.proxy.available(True)
                    self.summary["destination_down"] = not phase["available"]
                    self.summary["phases"].append(dict(name=phase["name"], kill_seconds=schedule.copy(), seconds=duration))
                    print(f"stress {self.case['id']}: {phase['name']}, {duration:g}s, {phase['kills']} owned kills", flush=True)
                    (self.evidence.path / "result.json").write_text(json.dumps(self.summary, indent=2), encoding="utf-8")
                    killed = 0
                    while time.monotonic() - phase_started < duration:
                        elapsed = time.monotonic() - phase_started
                        if schedule and elapsed >= schedule[0]:
                            schedule.pop(0)
                            self.collector.stop()  # Existing owned-tree hard kill, never a name-based kill.
                            self.summary["kills"].append(dict(phase=phase["name"], seconds=elapsed))
                            killed += 1
                            start()
                        sample(output)
                        time.sleep(self.policy["poll_seconds"])
                    if killed != phase["kills"]:
                        raise RuntimeError("Phase ended before all declared random kills; run is not qualified")
                # End the offered load through the fixture's existing stop port.
                # Keep its transport alive while already-offered data drains; a
                # configuration handover must not compete with an endless producer.
                if self.summary.get("destination_down"):
                    reconnect_window("after-run")
                    for argv in SMOKE["expand"](self.case.get("up_commands", []), variables):
                        SMOKE["command"](argv)
                    MEASURE["resume"](self.paused, self.psutil)
                    self.paused = []
                    if self.case.get("route"):
                        self.proxy.available(True)
                    self.summary["destination_down"] = False
                (self.evidence.path / "stop").touch()
                if self.case.get("source_finished"):
                    SMOKE["wait"](lambda: (self.evidence.path / "finished").exists(), [source_child])
                candidate = self.evidence.path / "stop-intake.toml"
                cli("connections", "export", candidate)
                document = tomllib.loads(candidate.read_text(encoding="utf-8"))
                for connection in document["source"]:
                    if connection["id"] == source["id"]:
                        connection["enabled"] = False
                SMOKE["apply_candidate"](document, candidate, cli)
                SMOKE["wait"](lambda: source["id"] not in {
                    s["device"] for s in snapshot.get("sources", [])}, [self.collector], observe=capture_snapshot)
                source_paused = MEASURE["suspend_tree"](self.psutil, source_child)
                target = max(ledger.head(), snapshot.get("raw_head") or 0)
                catchup = time.monotonic()
                until = catchup + self.policy["catchup_seconds"]
                while time.monotonic() < until:
                    sample(output)
                    complete = all(t.path.exists() and t.offset == t.path.stat().st_size for t in (sent, receipts, observed))
                    if (complete and ledger.head() >= target and ledger.prefix_delivered(target, destination["consumed_kinds"])
                            and SMOKE["covers"](SMOKE["acknowledged_by"](snapshot, destination["id"]), [{"record": target}])):
                        break
                    time.sleep(self.policy["poll_seconds"])
                else:
                    self.summary["catchup_timed_out"] = True
                self.summary["final_drain_seconds"] = time.monotonic() - catchup
                self.summary["final_position"] = dict(head=target,
                    independent_receipts_cover=ledger.prefix_delivered(target, destination["consumed_kinds"]),
                    acknowledged=SMOKE["acknowledged_by"](snapshot, destination["id"]))
                if position_failed(self.summary["final_position"]):
                    self.summary["position_fault"] = "Destination held the final evidence but acknowledged position did not cover it"
                self.summary["catchup_seconds"] = max((w["seconds"] for w in catchups if w["seconds"] is not None), default=0)
                if any(w["seconds"] is None for w in catchups):
                    self.summary["catchup_timed_out"] = True
                self.collector.stop()
                counting_started = time.monotonic()
                until = counting_started + self.policy["counting_seconds"]
                while time.monotonic() < until:
                    ingest()
                    if all(t.path.exists() and t.offset == t.path.stat().st_size for t in (sent, receipts, observed)):
                        break
                    time.sleep(self.policy["poll_seconds"])
                else:
                    raise RuntimeError("Counting witnesses did not finish; evidence is incomplete")
                self.summary["counting_drain_seconds"] = time.monotonic() - counting_started
                verified = cli("verify")
                (self.evidence.path / "verify.log").write_text(verified, encoding="utf-8")
                record_count = re.search(self.policy["verify_records_pattern"], verified)
                if record_count is None or int(record_count[1]) != ledger.head():
                    raise RuntimeError("Read witness does not cover the entire independently verified WAL")
                self.summary["verified_records"] = int(record_count[1])
                result = ledger.compare(self.case.get("source_duplicates") == "identical-state",
                                        destination.get("duplicates") in ("identical-state", "identical-evidence"),
                                        self.case.get("producer_replays", False),
                                        json.loads((self.evidence.path / "claims.json").read_text())["sent"] if self.case.get("source_claims") else None)
                if not result["sent"] or not result["in_log"]:
                    result["passed"] = False
                    result["cause"] = "No independent sent/sealed evidence; cannot qualify an idle run"
                self.summary.update(result)
                self.summary["counting_complete"] = True
                with (self.evidence.path / "missing.jsonl").open("w", encoding="utf-8") as missing:
                    for explanation in ledger.missing():
                        missing.write(json.dumps(explanation) + "\n")
                if position_failed(self.initial_position):
                    self.summary["position_fault"] = "Destination held the warm-up evidence but acknowledged position did not cover it"
                    self.summary["passed"] = False
                self.summary["passed"] &= not self.summary.get("catchup_timed_out", False)
                self.summary["restart_readiness_complete"] = all(
                    row["all_channels_ready_seconds"] is not None and
                    row["all_channels_ready_seconds"]-row["running_line_seconds"] <= self.policy["warmup_seconds"]
                    for row in starts)
                self.summary["passed"] &= self.summary["restart_readiness_complete"]
                self.summary["passed"] &= "budget_error" not in self.summary and "position_fault" not in self.summary
        finally:
            if self.summary.get("destination_down"):
                for argv in SMOKE["expand"](self.case.get("up_commands", []), variables):
                    SMOKE["command"](argv)
            MEASURE["resume"](self.paused, self.psutil)
            MEASURE["resume"](source_paused, self.psutil)
            if "sent" not in self.summary:
                # A failing pair still gets counts and verified evidence, never just
                # an exception masquerading as a successful empty measurement.
                try:
                    if self.collector:
                        self.collector.stop()
                    if self.psutil.virtual_memory().available >= self.policy["minimum_free_bytes"]:
                        if auditor:
                            ingest()
                        (self.evidence.path / "verify.log").write_text(cli("verify"), encoding="utf-8")
                    for row in sent.read():
                        ledger.sent(row)
                    for row in receipts.read():
                        ledger.delivered(row)
                    partial = ledger.compare(self.case.get("source_duplicates") == "identical-state",
                                             destination.get("duplicates") in ("identical-state", "identical-evidence"),
                                             self.case.get("producer_replays", False))
                    partial.pop("passed")
                    self.summary.update(partial)
                except Exception as error:
                    self.summary["counting_error"] = str(error)
            self.summary.update(peak_resources=meter.peaks, worst_backlog_records=backlog,
                                elapsed_seconds=time.monotonic() - started)
            if self.summary.get("in_log"):
                size = sum(p.stat().st_size for p in (Path(variables["state"]) / "raw").glob("*.seg"))
                self.summary["bytes_per_reading"] = size / self.summary["in_log"]
                self.summary["sustained_values_per_second"] = self.summary["in_log"] / self.summary["elapsed_seconds"]
                self.summary["bytes_per_day"] = size / self.summary["elapsed_seconds"] * self.policy["seconds_per_day"]
            ledger.close()


def run_policy(case, length, policy=None, scenario=None):
    policy = copy.deepcopy(policy or POLICY)
    policy["warmup_seconds"] = case.get("warmup_seconds", policy["warmup_seconds"])
    policy["length"][length]["seconds"] = case.get("length_seconds", {}).get(length, policy["length"][length]["seconds"])
    policy["restart_reserve_seconds"] = case.get("restart_reserve_seconds", policy["restart_reserve_seconds"])
    scenario = scenario or case.get("scenario", policy["default_scenario"])
    policy["phase"] = policy["scenario"][scenario].get("phase", policy["phase"])
    validate(policy, case, length)
    return policy, scenario


def run(case, length="short", binary=None, no_build=False, policy=None, scenario=None):
    policy, scenario = run_policy(case, length, policy, scenario)
    try:
        import psutil
    except ImportError as error:
        raise RuntimeError("Install the pinned development measurements: tools/stress/requirements.txt") from error
    MEASURE["memory_guard"](psutil, policy["minimum_free_bytes"])
    source, source_manifest = smoke_case(case["source"])
    destination, _ = smoke_case(case["destination"])
    destination.update(copy.deepcopy(case.get("destination_override", {})))
    variables = dict(root=ROOT, python=sys.executable, suffix=".exe" if os.name == "nt" else "",
                     binary=str(Path(binary or ROOT / "target/debug" / ("kyubi.exe" if os.name == "nt" else "kyubi")).resolve()))
    for item in (source, destination):
        SMOKE["prerequisites"](item, variables)
    evidence = SMOKE["STORAGE"]["Evidence"]()
    owned = []
    exercise = None
    with REPEAT["awake"](length == "long" and policy["prevent_sleep"]):
        try:
            variables.update(work=evidence.path, owner=evidence.owner, seconds=policy["length"][length]["seconds"])
            variables["command_seconds"] = case.get("command_seconds")
            source.update(copy.deepcopy(case.get("source_override", {})))
            destination.update(feed=source_manifest, source_case=case["source"])
            for key, value in case.get("variables", {}).items():
                variables[key] = SMOKE["expand"](value, variables)
            profile = SMOKE["expand"](case.get("source_profile", {}), variables)
            (evidence.path / "source-profile.json").write_text(json.dumps(profile), encoding="utf-8")
            for item in case.get("prepare_documents", []):
                directory = Path(SMOKE["expand"](item["directory"], variables))
                directory.mkdir()
                for filename in (ROOT / item["source"]).glob("*.toml"):
                    text = filename.read_text(encoding="utf-8")
                    for before, after in SMOKE["expand"](item.get("replacements", {}), variables).items():
                        text = text.replace(before, after)
                    (directory / filename.name).write_text(text, encoding="utf-8")
            if length == "long":
                source.setdefault("environment", {})["RUST_TEST_THREADS"] = policy["long_test_threads"]
                destination.setdefault("environment", {})["RUST_TEST_THREADS"] = policy["long_test_threads"]
            SMOKE["execute"].__globals__["PREBUILT"] = no_build
            if not no_build:
                SMOKE["collect_builds"]([destination], variables)
            exercise = Exercise(case, source, policy, length, evidence, psutil)
            exercise.summary["scenario"] = scenario
            if case.get("route"):
                exercise.proxy = FAULTS["Proxy"](SMOKE, ROOT, policy["toxiproxy"], evidence.path, owned)
            (evidence.path / "policy.json").write_text(json.dumps(dict(policy=policy, case=case), indent=2), encoding="utf-8")
            print(f"START stress {case['id']}/{length}; evidence {evidence.path}", flush=True)
            SMOKE["execute"](destination, "short", variables, exercise)
        except (Exception, KeyboardInterrupt) as error:
            if exercise is None:
                exercise = Exercise(case, source, policy, length, evidence, psutil)
            exercise.summary.update(passed=False, error=str(error) or type(error).__name__)
        finally:
            for child in reversed(owned):
                child.stop()
            result = exercise.summary
            try:
                evidence.enforce()
            except Exception as error:
                result.update(passed=False, error="Evidence budget: " + str(error))
            finally:
                (evidence.path / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
                evidence.finish(False)
    if "sent" in result:
        label = "Counts" if result["counting_complete"] else "Partial counts (unqualified)"
        print(f"{label}: sent={result['sent']} sealed={result['in_log']} unique-delivered={result['unique_at_destination']} declared-lost={result['declared_lost']} silently-lost={result['silently_lost']} repeats={result['doubled']} out-of-order={result['out_of_order']}", flush=True)
    if not result["passed"]:
        print("Cause: " + failure_cause(result), flush=True)
    print(f"{'PASS' if result['passed'] else 'FAIL'} stress {case['id']}/{length}; evidence {evidence.path}", flush=True)
    return 0 if result["passed"] else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case")
    parser.add_argument("--length", choices=POLICY["length"], default="short")
    parser.add_argument("--scenario", choices=POLICY["scenario"])
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--pressure", action="store_true", help="Use the existing repeat runner's owned CPU/disk workers")
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    selected = [c for c in cases() if not args.case or c["id"] == args.case]
    if not selected:
        parser.error("Choose a case declared in connectors/*/stress.toml")
    failed = skipped = 0
    for case in selected:
        try:
            if args.pressure:
                pressure = tomllib.loads((ROOT / "tools/repeat-load.toml").read_text(encoding="utf-8"))
                pressure["runs"] = POLICY["pressure"]["runs"]
                pressure["run_timeout_seconds"] = POLICY["pressure"][args.length + "_timeout_seconds"]
                child = ["python", str(HERE/"run.py"), "--case", case["id"], "--length", args.length,
                         "--scenario", args.scenario or case.get("scenario", POLICY["default_scenario"]), "--no-build"]
                if args.binary:
                    child.extend(["--binary", str(args.binary)])
                pressure["case"] = {"stress": dict(prepare=["python", "tools/smoke/run.py", "--build-only", "--case", case["id"]], command=child)}
                failed += REPEAT["run"](pressure, "stress", not args.no_build)
            else:
                failed += run(case, args.length, args.binary, args.no_build, scenario=args.scenario)
        except SMOKE["Skip"] as error:
            skipped += 1
            print(f"SKIP stress {case['id']}: {error}", flush=True)
    return 1 if failed else (2 if skipped else 0)


if __name__ == "__main__":
    raise SystemExit(main())
