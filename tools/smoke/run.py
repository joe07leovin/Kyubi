"""Run installed package cases declared beside their packages. No production state."""
import argparse
from collections import Counter
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import signal
import socket
import subprocess
import sys
import time
runpy.run_path(str(Path(__file__).resolve().parents[1] / "python_runtime.py"))["ensure"]()
import tomllib

ROOT = Path(__file__).resolve().parents[2]
POLICY = tomllib.loads(Path(__file__).with_name("settings.toml").read_text())
HELPER = runpy.run_path(str(ROOT / "tools/configuration.py"))
CONFIG, VALUE = HELPER["document"], HELPER["value"]
BUILT = set()
CONTRACTS_BUILT = set()
CONTRACTS_RUN = set()
PREBUILT = False
BATCH = []
BATCH_COMMAND = None
STORAGE = runpy.run_path(str(Path(__file__).with_name("storage.py")))
CONTRACT = ROOT / "target/debug" / ("kyubi-source-contract.exe" if os.name == "nt" else "kyubi-source-contract")


class Skip(Exception):
    """A declared external prerequisite is unavailable."""


def expand(value, variables):
    if isinstance(value, str):
        # Replace only declared placeholders; JSON and TOML braces remain data.
        for name, replacement in variables.items():
            value = value.replace("{" + name + "}", str(replacement))
        return value
    if isinstance(value, list):
        return [expand(item, variables) for item in value]
    if isinstance(value, dict):
        return {key: expand(item, variables) for key, item in value.items()}
    return value


def failure_output(*parts):
    for part in parts:
        if part:
            print(part.decode("utf-8", "replace") if isinstance(part, bytes) else part,
                  end="", flush=True)


def command(argv, *, timeout=None, report_failure=True, **kwargs):
    try:
        result = subprocess.run(argv, cwd=ROOT, capture_output=True, text=True,
                                encoding="utf-8", errors="replace",
                                timeout=timeout or POLICY["command_seconds"], **kwargs)
    except subprocess.TimeoutExpired as error:
        if report_failure:
            failure_output(error.stdout, error.stderr)
        raise
    if result.returncode:
        if report_failure:
            failure_output(result.stdout, result.stderr)
        raise RuntimeError(f"{Path(argv[0]).name} exited {result.returncode}: {result.stderr.strip()}")
    return result.stdout


class Owned:
    def __init__(self, argv, path, *, env=None, same_group=False):
        self.path = path
        self.output = path.open("wb")
        self.tree = None
        self.same_group = same_group
        self.process = subprocess.Popen(argv, cwd=ROOT, stdin=subprocess.PIPE,
                                        stdout=self.output, stderr=subprocess.STDOUT, env=env,
                                        start_new_session=os.name != "nt" and not same_group,
                                        creationflags=(0x08000000 | 0x4) if os.name == "nt" else 0)  # CREATE_NO_WINDOW | CREATE_SUSPENDED.
        if os.name == "nt":
            try:
                tree = runpy.run_path(str(Path(__file__).with_name("owned.py")))["Tree"]
                self.tree = tree(self.process)
            except BaseException:
                self.process.kill()
                self.process.wait()
                self.output.close()
                raise

    def stop(self):
        if self.output.closed:
            return
        try:
            if self.tree:
                self.tree.close()
            elif self.process.poll() is None:
                if self.same_group:
                    self.process.kill()
                else:
                    os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait(timeout=POLICY["command_seconds"])
        finally:
            self.process.stdin.close()
            self.output.close()


def wait(check, children=(), observe=None):
    until = time.monotonic() + POLICY["deadline_seconds"]
    last = "deadline elapsed"
    while time.monotonic() < until:
        for child in children:
            if child.process.poll() is not None:
                raise RuntimeError(f"child exited; see {child.path}")
        # Resource/safety observations must escape immediately, not be retried
        # as transient readiness or atomic-cache replacement failures.
        if observe is not None:
            observe()
        try:
            result = check()
            if result:
                return result
            last = "deadline elapsed"
        except (RuntimeError, json.JSONDecodeError, OSError) as error:
            last = str(error)
        time.sleep(POLICY["poll_seconds"])
    raise RuntimeError(last)


def validate_images(case):
    """Cases declare their image data files; no hidden or floating broker dependency."""
    files = case.get("image_files", [])
    if "docker" in case.get("requires_commands", []) and not files:
        raise RuntimeError("Docker case must declare image_files: " + case["id"])
    for filename in files:
        image = tomllib.loads((ROOT / filename).read_text(encoding="utf-8")).get("image", "")
        if "@sha256:" in image:
            digest = image.rsplit("@sha256:", 1)[1]
            if re.fullmatch(r"[0-9a-f]{64}", digest):
                continue
            raise RuntimeError("Simulator/broker image needs an exact tag or valid SHA-256 digest: " + image)
        name = image.rsplit("/", 1)[-1]
        if ":" not in name or not name.rsplit(":", 1)[1] or name.rsplit(":", 1)[1].lower() == "latest":
            raise RuntimeError("Simulator/broker image needs an exact tag or digest: " + image)


def prerequisites(case, variables):
    validate_images(case)
    for name, value in case.get("skip_environment", {}).items():
        if os.environ.get(name) == value:
            raise Skip(f"{name}={value}")
    for executable in case.get("requires_commands", []):
        if not shutil.which(executable):
            raise Skip(f"missing command: {executable}")
    for filename in expand(case.get("requires_files", []), variables):
        if not Path(filename).is_file():
            raise Skip(f"missing file: {filename}")
    for module in case.get("requires_modules", []):
        if importlib.util.find_spec(module) is None:
            raise Skip(f"missing module: {module}; install tools/batch-demo/requirements.txt")
    for argv in expand(case.get("prerequisite_commands", []), variables):
        try:
            command(argv)
        except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
            raise Skip(str(error)) from error


def build(case, variables):
    if PREBUILT:
        return
    for argv in expand(case.get("build_commands", []), variables):
        key = tuple(argv)
        if key not in BUILT:
            if key in BATCH:
                command(BATCH_COMMAND, timeout=POLICY["build_seconds"])
                BUILT.update(BATCH)
            else:
                command(argv, timeout=POLICY["build_seconds"])
                BUILT.add(key)


def collect_builds(cases, variables, check_prerequisites=True):
    """One Cargo feature graph for all runnable packages, avoiding repeated relinks."""
    global BATCH_COMMAND
    packages = set()
    for case in cases:
        plan = tomllib.loads((ROOT / case["feed"]).read_text())["case"] + [case] if "feed" in case else [case]
        try:
            for item in plan:
                if check_prerequisites:
                    prerequisites(item, variables)
        except Skip:
            continue
        for item in plan:
            for argv in expand(item.get("build_commands", []), variables):
                if argv[:3] != ["cargo", "build", "--locked"]:
                    continue
                args = iter(argv[3:])
                selected = []
                supported = True
                for arg in args:
                    if arg in ("-p", "--package"):
                        selected.append(next(args))
                    elif arg == "--example":
                        next(args)  # The batch builds the selected packages' dev examples.
                    else:
                        supported = False
                        break
                if supported and selected:
                    packages.update(selected)
                    BATCH.append(tuple(argv))
    if packages:
        BATCH_COMMAND = ["cargo", "build", "--locked", "--bins", "--examples",
                         *[arg for package in sorted(packages) for arg in ("-p", package)]]


# Each smoke case's connector card (picture and tags), packed like the shipped packages.
CARDS = {}
sys.path.insert(0, str(ROOT / "tools"))
import package_card  # noqa: E402


def install(case, variables, cli, exercise=None):
    caller_variables = variables
    artifact = Path(expand(case["artifact"], variables))
    package = Path(variables["work"]) / (case["id"] + "-package")
    with artifact.open("rb") as contents:
        digest = hashlib.file_digest(contents, "sha256").hexdigest()
    variables = dict(variables, package=package, artifact_name=artifact.name,
                     artifact_hash=digest,
                     artifact_bytes=artifact.stat().st_size)
    if "package_command" in case:
        command(expand(case["package_command"], variables))
    else:
        package.mkdir()
        shutil.copy2(artifact, package / artifact.name)
        manifest = command(expand(case["manifest_command"], variables))
        (package / "adapter.toml").write_text(manifest, encoding="utf-8")
    documents=case.get("runtime_documents", {})
    if documents:
        manifest_path=package / "adapter.toml"
        additions=[]
        bindings=[]
        for key, document in documents.items():
            if Path(key).name!=key:
                raise RuntimeError("Smoke document key must be one filename")
            text=(ROOT / document["source"]).read_text(encoding="utf-8")
            for before,after in expand(document.get("replacements", {}), variables).items():
                if before not in text: raise RuntimeError("Smoke replacement did not match its default")
                text=text.replace(before,after)
            raw=text.encode("utf-8")
            (package/key).write_bytes(raw)
            additions.append("\n[[files]]\npath = " + VALUE(key) + "\nsha256 = " + VALUE(hashlib.sha256(raw).hexdigest()) + "\nbytes = " + str(len(raw)) + "\n")
            bindings.append(VALUE(key)+" = "+VALUE(key))
        with manifest_path.open("a",encoding="utf-8") as out:
            out.write("".join(additions)+"\n[data]\n"+"\n".join(bindings)+"\n")
    card = CARDS.get(case["id"])
    if card is not None and card.is_file():
        package_card.add(package, card)
    manifest = tomllib.loads((package / "adapter.toml").read_text(encoding="utf-8"))
    review = json.loads(cli("adapters", "review", package, "--json"))
    cli("adapters", "install", package, "--confirm", review["review"], "--trust-code")
    settings = {field["id"]: field.get("default", "") for field in manifest["setup"]["fields"]}
    settings.update(expand(case.get("settings", {}), variables))
    channel_defaults = {field["id"]: field.get("default", "")
                        for field in (manifest.get("channel_setup") or {}).get("fields", [])}
    channels = expand(case.get("channels", []), variables)
    for channel in channels:
        channel["settings"] = dict(channel_defaults, **channel.get("settings", {}))
    definition = dict(id=case["id"], resource=manifest["resources"], adapter=manifest["id"],
                      version=manifest["version"], digest=review["package"]["digest"], enabled=True,
                      settings=dict(adapter=manifest["id"], values=settings), channels=channels,
                      policy=tomllib.loads((ROOT / "config/source-process-defaults.toml").read_text()))
    definition["policy"].update(expand(case.get("policy", {}), variables))
    definition["policy"]["outage_heartbeat_ms"] = POLICY["outage_heartbeat_ms"]
    candidate = Path(variables["work"]) / (case["id"] + "-candidate.toml")
    template = ["connections", "template", candidate, "--adapter", manifest["id"],
                "--version", manifest["version"], "--id", case["id"]]
    if "runtime" in case:
        executable = Path(shutil.which(case["runtime"]["executable"])).resolve()
        template.extend(["--program", executable])
    cli(*template)
    document = tomllib.loads(candidate.read_text(encoding="utf-8"))
    selected = next(item for item in document["source"] if item["id"] == case["id"])
    selected.update(definition)
    if "runtime" in case:
        runtime_id = manifest["entry"]["runtime"]
        selected["runtime"] = runtime_id
        profile = next(item for item in document["runtime"] if item["id"] == runtime_id)
        profile["arguments"] = case["runtime"]["arguments"]
    if exercise:
        exercise.qualify(item=case, document=document, candidate=candidate, variables=variables)
    apply_candidate(document, candidate, cli)
    caller_variables["installed_artifact"] = str(Path(variables["state"]) / "adapter-packages" / "objects" / review["package"]["digest"] / manifest["entry"]["artifact"])
    return [rule["label"] for rule in manifest.get("compatibility", {}).get("speaks", [])]


def contract_selection(case):
    """The package, test target and module filter that hold a case's shared contract.

    A case that names no package uses the source suite, which is the `conformance` module of
    the package's one integration-test executable, `main`. A case that names its package names
    its target (`contract_test`) and, when the target holds several test files as modules, the
    module (`contract_module`).
    """
    if "contract_package" not in case:
        return "kyubi-source-process", case.get("contract_test", "main"), case.get("contract_module", "conformance")
    return case["contract_package"], case.get("contract_test", "conformance"), case.get("contract_module")


def contract_filter(case):
    module = contract_selection(case)[2]
    return [module + "::"] if module else []


def build_contract(case=None):
    case = case or {}
    artifact = Path(expand(case.get("contract_artifact", str(CONTRACT)), dict(root=ROOT, suffix=".exe" if os.name == "nt" else "")))
    package, target, _ = contract_selection(case)
    key = (package, target, str(artifact))
    if key in CONTRACTS_BUILT:
        return
    if PREBUILT:
        if not artifact.is_file():
            raise RuntimeError("Build the declared shared contract with --build-only before --no-build")
        return
    output = command(["cargo", "test", "--locked", "--no-run", "-p", package,
                      "--test", target, "--message-format=json"], timeout=POLICY["build_seconds"])
    executables = [row["executable"] for line in output.splitlines() if line.startswith("{")
                   for row in [json.loads(line)] if row.get("reason") == "compiler-artifact"
                   and row.get("executable") and row.get("target", {}).get("name") == target]
    if len(executables) != 1:
        raise RuntimeError("Shared contract build did not produce exactly one test executable")
    shutil.copy2(executables[0], artifact)
    CONTRACTS_BUILT.add(key)


def qualify_sources(plan, variables, cli, fixture_environment):
    candidate = Path(variables["work"]) / "qualification-sources.toml"
    cli("connections", "export", candidate)
    document = tomllib.loads(candidate.read_text(encoding="utf-8"))
    cases = tomllib.loads((ROOT / "config/runtime-defaults.toml").read_text())
    security = cases["security"]
    cases = json.loads((ROOT / "testdata/source-conformance.json").read_text())
    cases.pop("request_timeout_ms")
    cases.pop("mixed")
    cases["outage_ms"] = round(POLICY["outage_seconds"] * 1000)
    cases["outage_heartbeat_ms"] = POLICY["outage_heartbeat_ms"]
    selected = {item["id"] for item in plan if item.get("channels")}
    profiles = {profile["id"]: profile for profile in document.get("runtime", [])}
    config = tomllib.loads(Path(variables["config"]).read_text(encoding="utf-8"))
    cases["cases"] = [{"state": str(variables["state"]), "edge": config["edge"]["id"],
        "definition": {"connection": source, "runtime_profile": profiles.get(source.get("runtime")), "security": security},
        "history": None, "candidate": str(Path(variables["work"]) / (source["id"] + "-package"))} for source in document["source"] if source["id"] in selected]
    for entry in cases["cases"]:
        fixture = next(item for item in plan if item["id"] == entry["definition"]["connection"]["id"])
        if "replay_settings" in fixture:
            replay = json.loads(json.dumps(entry["definition"]))
            replay["connection"]["settings"]["values"].update(expand(fixture["replay_settings"], variables))
            entry["replay"] = replay
    if not cases["cases"]:
        raise RuntimeError("No source was selected for the shared outage contract")
    path = Path(variables["work"]) / "qualification.json"
    path.write_text(json.dumps(cases), encoding="utf-8")
    environment = dict(fixture_environment, KYUBI_SOURCE_CONFORMANCE_CASES=str(path), KYUBI_TEST_PLUGIN_PYTHON=sys.executable)
    # The shared qualification requires disposable state beneath its temporary root.
    # Keep that guard while allowing the parent evidence directory to be configured.
    environment.update({key: str(variables["work"]) for key in ("TEMP", "TMP", "TMPDIR")})
    result = subprocess.run([str(CONTRACT), *contract_filter({}), "--include-ignored", "--nocapture"], cwd=ROOT, env=environment,
                            capture_output=True, timeout=POLICY["command_seconds"])
    log = Path(variables["work"]) / "qualification.log"
    log.write_bytes(result.stdout + result.stderr)
    if result.returncode:
        raise RuntimeError("Shared source capability/WAL/outage contract failed; see " + str(log))


def review_digest(reviewed):
    return next(line.removeprefix("Review digest: ") for line in reviewed.splitlines()
                if line.startswith("Review digest: "))


def apply_candidate(document, path, cli):
    write_candidate(document, path)
    reviewed = cli("connections", "review", path)
    digest = review_digest(reviewed)
    cli("connections", "apply", path, "--confirm", digest, "--trust-runtime")


def write_candidate(document, path):
    path.write_text("\n".join(key + " = " + VALUE(value) for key, value in document.items()) + "\n", encoding="utf-8")


def start_simulator(case, variables, owned, suffix="simulator"):
    if "simulator_command" not in case:
        return
    child = Owned(expand(case["simulator_command"], variables),
                  Path(variables["work"]) / (case["id"] + "-" + suffix + ".log"),
                  env=dict(os.environ, **expand(case.get("environment", {}), variables)))
    owned.append(child)
    pattern = re.compile(case["ready_line"])
    match = wait(lambda: pattern.search(child.path.read_text(encoding="utf-8", errors="replace")), [child])
    variables.update(match.groupdict())
    return child


def rows(cli, since=1):
    """Observation checks use a fold's exact latest value, never expand missing samples."""
    records = [json.loads(line) for line in cli("read", "--since", str(since), "--json").splitlines() if line.strip()]
    for row in records:
        if row.get("kind") == "folded":
            row["sealed_kind"] = row["kind"]
            row["kind"] = "reading"
    return records


def receipt_events(variables):
    path = Path(variables["receipts"])
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.endswith("}")]


def receipts(variables):
    return [event["sequence"] for event in receipt_events(variables)]


def fresh_counts(current, checkpoint):
    result = Counter()
    for row in current:
        if row["kind"] == "reading" and row["record"] > checkpoint:
            result[row["name"]] += row.get("received", 1)
    return result


def snapshot_target(previous, current, worker_floor):
    """Wait for one immutable observation, not a live head ahead of the receipt poller."""
    if previous is None or previous[0] != worker_floor:
        return worker_floor, current
    return previous


def reading_floor(snapshot, checkpoint, selected):
    epochs = {source["device"]: source.get("epoch") for source in snapshot.get("sources", [])}
    if any(epochs.get(device) is None or epochs[device] <= checkpoint for device in selected):
        return None
    return max((epochs[device] for device in selected), default=checkpoint)


def acknowledged_by(snapshot, destination):
    """The destination's acknowledged log position in a status snapshot, or None."""
    return next((face.get("acknowledged") for face in snapshot.get("faces", [])
                 if face.get("name") == destination), None)


def covers(acknowledged, current):
    """Whether an acknowledged position reaches every record of a fixed snapshot."""
    return acknowledged is not None and acknowledged >= max((row["record"] for row in current), default=0)


def duplicate_field(policy):
    if policy not in ("reject", "identical-state", "identical-evidence"):
        raise RuntimeError("unknown declared duplicate policy")
    return {"reject": None, "identical-state": "payload", "identical-evidence": "evidence"}[policy]


def check_delivery(case, current, events):
    policy = case.get("duplicates", "reject")
    field = duplicate_field(policy)
    seen = {}
    for event in events:
        sequence = event["sequence"]
        if sequence in seen:
            if policy == "reject":
                raise RuntimeError("duplicate consumed sequence across restart")
            if event.get(field) is None or event[field] != seen[sequence].get(field):
                raise RuntimeError("repeated state changed the sealed payload")
        else:
            seen[sequence] = event
    if case.get("expected_topic_prefix"):
        data=[event for event in events if event["sequence"] in {row["record"] for row in current}]
        if not data or any(not e.get("topic", "").startswith(case["expected_topic_prefix"]) for e in data):
            raise RuntimeError("Broker did not receive the selected topic root")
        for event in data:
            payload=json.loads(bytes(event["payload"]))
            if not all(key in payload for key in case.get("expected_payload_keys", [])):
                raise RuntimeError("Broker did not receive the selected payload keys")
        print("Observed broker root " + case["expected_topic_prefix"] + " and payload keys " + ", ".join(case.get("expected_payload_keys", [])),flush=True)
    expected = [row["record"] for row in current if row["kind"] in case["consumed_kinds"]]
    if [seq for seq in seen if seq in expected] != expected:
        raise RuntimeError("consumed sequence is missing or reordered")
    return dict(unique=len(seen),replayed=len(events)-len(seen),policy=policy)


def available_port(transport="tcp"):
    """Ask the OS for a bindable port in the simulator's actual transport.

    On Windows exclusive bind also rejects reserved/in-use addresses. A TCP probe
    says nothing about a UDP reservation. The fixture must still bind before use.
    """
    kind = {"tcp": socket.SOCK_STREAM, "udp": socket.SOCK_DGRAM}[transport]
    with socket.socket(socket.AF_INET, kind) as listener:
        if os.name == "nt":
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def execute(case, shape, variables, exercise=None):
    owned = []
    cleanup = []
    try:
        plan = []
        if "feed" in case:
            document = tomllib.loads((ROOT / case["feed"]).read_text())
            plan.extend(item for item in document["case"]
                        if "source_case" not in case or item["id"] == case["source_case"])
            if not plan:
                raise ValueError("Declared source case not found")
        if exercise:
            plan = exercise.plan(plan)
        plan.append(case)
        for item in plan:
            prerequisites(item, variables)
        for item in plan:
            build(item, variables)
        state = Path(variables["work"]) / "state"
        if shape == "deep":
            while len(str(state)) <= POLICY["deep_path_chars"]:
                state /= POLICY["deep_component"]
        config = Path(variables["work"]) / "channels.toml"
        variables.update(state=state, config=config, receipts=Path(variables["work"]) / "receipts.jsonl")
        config.write_text(CONFIG("smoke", state), encoding="utf-8")
        environment = os.environ.copy()
        for item in plan:
            environment.update(expand(item.get("environment", {}), variables))
        def cli(*args):
            started = time.monotonic()
            try:
                result = command([variables["binary"], "--config", str(config), *map(str, args)], env=environment,
                                 timeout=variables.get("command_seconds"))
                if args[:2] in (("connections", "apply"), ("connections", "test")):
                    with (Path(variables["work"]) / "readiness.log").open("a", encoding="utf-8") as output:
                        output.write(result)
                return result
            finally:
                with (Path(variables["work"]) / "commands.jsonl").open("a", encoding="utf-8") as output:
                    output.write(json.dumps(dict(operation=list(map(str, args[:2])), seconds=time.monotonic()-started)) + "\n")
        if exercise:
            exercise.configure(cli, variables)
        simulations=[]
        version_labels={}
        for item in plan:
            variables["port"] = available_port(item.get("transport", "tcp"))
            # Cleanup declarations refer only to this case's random ownership id.
            cleanup.extend(expand(item.get("cleanup_commands", []), variables))
            for argv in expand(item.get("prepare_commands", []), variables):
                command(argv, timeout=POLICY["prepare_seconds"])
            simulator=start_simulator(item, variables, owned)
            for name, material in expand(item.get("environment_files", {}), variables).items():
                # Disposable fixture credentials are generated locally, never committed or printed.
                with Path(material["path"]).open("rb") as source:
                    value = source.read(material["max_bytes"] + 1)
                if len(value) > material["max_bytes"]:
                    raise ValueError("Fixture credential exceeds its declared byte budget")
                environment[name] = value.decode("utf-8")
            if item.get("channels_file"):
                item["channels"] = json.loads(Path(expand(item["channels_file"], variables)).read_text(encoding="utf-8"))
            if exercise:
                exercise.prepare(item, variables)
            version_labels[item["id"]] = install(item, variables, cli, exercise)
            simulations.append((item, dict(variables), simulator))
        if exercise:
            return exercise.run(case, variables, cli, environment, simulations, owned)
        if "names" in case:
            exercise_names(case, variables, cli, owned, environment)
            return
        if "business" in case:
            exercise_business(case, variables, cli, owned, environment)
            return
        qualify_sources(plan, variables, cli, environment)
        for index, (item, scope, simulator) in enumerate(simulations):
            if item.get("reset_after_qualification"):
                simulator.stop()
                simulations[index] = (item, scope, start_simulator(item, scope, owned, suffix="fresh-after-qualification"))
        minimum = case.get("minimum_values", POLICY["minimum_values"])
        first = None
        for turn in range(2):
            collector = Owned([variables["binary"], "--config", str(config), "run"],
                              Path(variables["work"]) / f"run-{turn}.log", env=environment)
            owned.append(collector)
            # Do not open the configuration DB while the collector is bootstrapping it.
            wait(lambda: POLICY["collector_ready_line"] in collector.path.read_text(encoding="utf-8", errors="replace"), [collector])
            checkpoint = max((row["record"] for row in (first or [])), default=0)
            fence = None
            incremental = []
            next_record = checkpoint + 1
            def observed():
                nonlocal fence, next_record
                snapshot = json.loads(cli("status", "--json"))
                if any((source.get("link") or {}).get("state") == "failed" for source in snapshot.get("sources", [])):
                    raise AssertionError(f"source failed; see {collector.path}")
                incremental.extend(rows(cli, next_record))
                if incremental:
                    next_record = incremental[-1]["record"] + 1
                current = list(incremental)  # A fence owns an immutable observation.
                selected = [item["id"] for item in plan if item.get("channels")]
                floor = reading_floor(snapshot, checkpoint, selected)
                if floor is None:
                    return False
                counts = fresh_counts(current, floor)
                expected = sum(len(item.get("channels", [])) for item in plan)
                acknowledged = acknowledged_by(snapshot, case["id"])
                (Path(variables["work"]) / f"observe-{turn}.json").write_text(json.dumps(dict(
                    checkpoint=checkpoint, worker_floor=floor, head=max((row["record"] for row in current), default=0),
                    counts=counts, minimum=minimum, expected=expected,
                    # The fixed snapshot the receipts must cover; not the destination's position.
                    target_head=max((r["record"] for r in fence[1]), default=0) if fence else None,
                    acknowledged=acknowledged)), encoding="utf-8")
                if len(counts) != expected or any(counts[key] < minimum for key in counts):
                    return False
                fence = snapshot_target(fence, current, floor)
                current = fence[1]
                if "feed" in case:
                    relevant = {row["record"] for row in current
                                if row["kind"] in case["consumed_kinds"]}
                    if not relevant.issubset(receipts(variables)):
                        return False
                    # The acknowledged position follows what the far side confirmed.
                    if not covers(acknowledged, current):
                        return False
                for item in snapshot.get("sources", []) + snapshot.get("faces", []):
                    owner = item.get("device", item.get("name"))
                    expected_labels = version_labels.get(owner, [])
                    if expected_labels and {peer["label"] for peer in item.get("peer_versions", [])} != set(expected_labels):
                        return False
                return current
            current = wait(observed, [collector])
            for output in (cli("status"), cli("read", "--last", "1")):
                for labels in version_labels.values():
                    for label in labels:
                        if label not in output:
                            raise AssertionError(f"peer version label missing from operator output: {label}")
            if turn == 0:
                exercise_outages(simulations, cli, owned, collector)
                fence = None
                current = wait(observed, [collector])
            collector.stop()
            cli("verify")
            if turn == 0:
                first = rows(cli)
                (Path(variables["work"]) / "checkpoint.json").write_text(json.dumps(first), encoding="utf-8")
            else:
                final = rows(cli)
                new = [row for row in final if row["record"] > checkpoint]
                downtime = Counter(row["name"] for row in new
                                   if row["kind"] == "gap" and row["cause"] == "downtime")
                names = {row["name"] for row in first if row["kind"] == "reading"}
                if downtime != Counter({name: 1 for name in names}):
                    raise RuntimeError(f"expected one downtime gap per channel, got {dict(downtime)}")
                if "feed" in case:
                    evidence=check_delivery(case, current, receipt_events(variables))
                    (Path(variables["work"])/"delivery-evidence.json").write_text(json.dumps(evidence),encoding="utf-8")
        if sequence := case.get("expect_sequence"):
            values = [row["value"] for row in rows(cli) if row["kind"] == "reading" and row["name"].startswith(case["id"] + "/")]
            expected = [sequence["first"] + index * sequence["step"] for index in range(len(values))]
            if not values or values != expected:
                raise RuntimeError("Replay sequence has missing or repeated readings")
            evidence = dict(count=len(values), first=values[0], last=values[-1], missing=0, repeated=0)
            (Path(variables["work"])/"replay-evidence.json").write_text(json.dumps(evidence), encoding="utf-8")
            print(f"Replay proof: {len(values)} readings, none missing, none twice", flush=True)
        check_failures(case, variables, cli, owned, environment)
    finally:
        errors = []
        for child in reversed(owned):
            try:
                child.stop()
            except Exception as error:
                errors.append(str(error))
        for argv in reversed(cleanup):
            try:
                command(argv)
            except Exception as error:
                errors.append(str(error))
        if errors:
            raise RuntimeError("Fixture cleanup failed: " + "; ".join(errors))


def exercise_names(case, variables, cli, owned, environment):
    """File evidence uses the normal install, config and review command paths."""
    contract = expand(case["contract_artifact"], variables)
    if contract not in CONTRACTS_RUN:
        print(command([contract, *contract_filter(case), "--nocapture"]), end="", flush=True)
        CONTRACTS_RUN.add(contract)
    sample = ROOT / case["names"]["sample"]
    original = sample.read_bytes()
    file = Path(variables["work"]) / sample.name
    file.write_bytes(original)
    def intake(path=file, source="manual"):
        return cli("names", "import", "--reader", case["id"], "--device", "plc", "--source", source, path)
    def state():
        return STORAGE["native_path"](Path(variables["state"]) / "source-names" / "source-names.json").read_bytes()
    intake()
    first = state()
    intake()
    if state() != first or file.read_bytes() != original or sample.read_bytes() != original:
        raise RuntimeError("Repeated file changed state or source bytes")
    show = cli("names", "show")
    if case["names"]["name"] not in show or "manual" not in show or "Feed flow" not in show:
        raise RuntimeError("Missing literal name/comment/source")
    conflict = Path(variables["work"]) / ("conflict" + sample.suffix)
    conflict.write_bytes(original.replace(b"Feed flow", b"Other source comment"))
    intake(conflict, "second")
    show = cli("names", "show")
    if not all(value in show for value in ("manual", "second", "Feed flow", "Other source comment")):
        raise RuntimeError("Conflicting sources not both visible")
    file.write_bytes(original.replace(b"Feed flow", b"Changed comment"))
    intake()
    if "Changed; proposal" not in cli("names", "show"):
        raise RuntimeError("Changed metadata was not a new proposal")
    file.write_bytes((ROOT / case["names"]["vanished"]).read_bytes())
    intake()
    if "Vanished; kept" not in cli("names", "show"):
        raise RuntimeError("Vanished name was removed")
    previous = state()
    limit = tomllib.loads((ROOT / case["names"]["policy"]).read_text())["document_bytes"]
    for label, content in [("encoding", b"\xff\xfe"), ("malformed", b"<broken"), ("oversized", b"x" * (limit + 1))]:
        bad = Path(variables["work"]) / (label + sample.suffix)
        bad.write_bytes(content)
        try:
            intake(bad, label)
        except RuntimeError as error:
            expected = "UTF-8" if label == "encoding" else "refused"
            if expected not in str(error):
                raise
        else:
            raise RuntimeError("Invalid source accepted: " + label)
        evidence = Path(variables["state"]) / "source-names" / "evidence" / hashlib.sha256(content).hexdigest()
        if state() != previous or STORAGE["native_path"](evidence).read_bytes() != content or bad.read_bytes() != content:
            raise RuntimeError("Failed input changed proposals or lost original evidence")
    # A local mounted folder has no login. The existing runtime tick owns polling.
    watched = Path(variables["work"]) / "watched"
    watched.mkdir()
    watched_file = watched / sample.name
    watched_file.write_bytes(original)
    candidate = Path(variables["work"]) / "watched.toml"
    cli("connections", "export", candidate)
    document = tomllib.loads(candidate.read_text(encoding="utf-8"))
    definition = next(item for item in document["source"] if item["id"] == case["id"])
    definition["settings"]["values"].update(directory=str(watched), device="plc", extension=sample.suffix.lstrip("."))
    apply_candidate(document, candidate, cli)
    collector = Owned([variables["binary"], "--config", str(variables["config"]), "run"],
                      Path(variables["work"]) / "names-watch.log", env=environment)
    owned.append(collector)
    wait(lambda: case["id"] + ":" in cli("names", "show"), [collector])
    watched_file.write_bytes(original.replace(b"Feed flow", b"Watched revision"))
    wait(lambda: "Watched revision" in cli("names", "show"), [collector])
    collector.stop()
    if watched_file.read_bytes() != original.replace(b"Feed flow", b"Watched revision"):
        raise RuntimeError("Watcher wrote to its source")
    (Path(variables["work"]) / "names-proof.txt").write_text(cli("names", "show"), encoding="utf-8")


def exercise_business(case, variables, cli, owned, environment):
    """Same installed-package/WAL smoke, with business delivery instead of signals."""
    contract = expand(case["contract_artifact"], variables)
    if contract not in CONTRACTS_RUN:
        print(command([contract, *contract_filter(case), "--nocapture"]), end="", flush=True)
        CONTRACTS_RUN.add(contract)
    settings = json.loads((ROOT / case["business"]["settings"]).read_text(encoding="utf-8"))
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        address = "127.0.0.1:" + str(listener.getsockname()[1])
    profile = Path(variables["work"]) / "business-ingress.json"
    profile.write_text(json.dumps(dict(bind=address, token="env:KYUBI_SMOKE_BUSINESS_TOKEN",
        sources=[dict(scope=settings["scope"], instance=settings["instance"])],
        capacity=POLICY["business_capacity"])), encoding="utf-8")
    settings["ingress"] = address
    variables["business_settings"] = str(Path(variables["work"]) / "business-settings.json")
    Path(variables["business_settings"]).write_text(json.dumps(settings), encoding="utf-8")
    environment["KYUBI_SMOKE_BUSINESS_TOKEN"] = hashlib.sha256(str(variables["owner"]).encode()).hexdigest()
    def published_records():
        # A detached reader serves the acknowledged head, which the writer
        # publishes on its configured tick after the append has been synced.
        # Do not mistake that visibility delay for missing durable delivery.
        proof = cli("verify")
        head = re.search(r"^Head: record (\d+) ", proof, re.MULTILINE)
        acknowledged = re.search(r"^Acknowledged head: record (\d+) ", proof, re.MULTILINE)
        if not head or not acknowledged or head.group(1) != acknowledged.group(1):
            return False
        return [row for row in rows(cli) if row["kind"] == "other" and row.get("text", "").startswith("business ")] or False
    first = None
    for turn in range(2):
        collector = Owned([variables["binary"], "--config", str(variables["config"]), "run", "--business-ingress", str(profile)],
                          Path(variables["work"]) / f"business-run-{turn}.log", env=environment)
        owned.append(collector)
        wait(lambda: POLICY["collector_ready_line"] in collector.path.read_text(encoding="utf-8", errors="replace"), [collector])
        output = command(expand(case["business"]["collect_command"], variables), env=environment)
        (Path(variables["work"]) / f"business-delivery-{turn}.txt").write_text(output, encoding="utf-8")
        if "Durably acknowledged:" not in output:
            raise RuntimeError("Business traversal did not receive durable acknowledgement")
        current = wait(published_records, [collector])
        if not current or (first is not None and current != first):
            raise RuntimeError("Business restart lost, changed or duplicated sealed observations")
        first = current
        collector.stop()
        cli("verify")
    collector = Owned([variables["binary"], "--config", str(variables["config"]), "run", "--business-ingress", str(profile)],
                      Path(variables["work"]) / "business-mutations.log", env=environment)
    owned.append(collector)
    wait(lambda: POLICY["collector_ready_line"] in collector.path.read_text(encoding="utf-8", errors="replace"), [collector])
    record_file = Path(expand(case["business"]["record_file"], variables))
    expected_count = len(first)
    for mutation in case["business"].get("mutations", []):
        record = json.loads(record_file.read_text(encoding="utf-8"))
        for old, new in mutation.get("rename", {}).items():
            record[new] = record.pop(old)
        record.update(mutation.get("set", {}))
        record_file.write_text(json.dumps(record), encoding="utf-8")
        output = command(expand(case["business"]["collect_command"], variables), env=environment)
        if not all(text in output for text in mutation["expect"]):
            raise RuntimeError("Missing business field proposal: " + mutation["label"])
        print(mutation["label"] + ": " + output.strip(), flush=True)
        expected_count += 1
        current = wait(published_records, [collector])
        if len(current) != expected_count or current[:len(first)] != first:
            raise RuntimeError("Layout change lost old or new records")
    collector.stop()
    cli("verify")


def exercise_outages(simulations, cli, owned, collector):
    evidence=[]
    for case, variables, simulator in simulations:
        if not case.get("channels"):
            continue
        before=rows(cli)
        baseline=max(row["record"] for row in before)
        names={row["name"] for row in before if row["kind"]=="reading" and row["name"].startswith(case["id"]+"/")}
        if len(names)!=len(case["channels"]):
            raise RuntimeError("outage fixture could not identify its source channels")
        simulator.stop()
        def losses():
            current=rows(cli)
            return [row for row in current if row["record"]>baseline and row["kind"]=="gap" and row["name"] in names and row["cause"] in ("disconnected","silence")]
        opened=wait(lambda: losses() or False,[collector])
        since=min(row["time_ms"] for row in opened)
        until=time.monotonic()+POLICY["outage_seconds"]
        wait(lambda: time.monotonic()>=until,[collector])
        snapshot=json.loads(cli("status","--json"))
        source=next(item for item in snapshot["sources"] if item["device"]==case["id"])
        if source.get("down_since_ms") is None:
            raise RuntimeError("status lost the original outage time")
        floor=max(row["record"] for row in rows(cli))
        start_simulator(case, variables, owned, suffix="resumed-simulator")
        def recovered():
            current=rows(cli)
            counts=fresh_counts(current,floor)
            return current if all(counts[name]>=POLICY["minimum_values"] for name in names) else False
        current=wait(recovered,[collector])
        gaps=[row for row in current if row["record"]>baseline and row["kind"]=="gap" and row["name"] in names and row["cause"] in ("disconnected","silence")]
        if Counter(row["name"] for row in gaps)!=Counter({name:1 for name in names}):
            raise RuntimeError("one outage produced repeated or missing channel gaps")
        reports=[row for row in current if row["record"]>baseline and row["kind"]=="other"]
        beats=[row for row in reports if row["text"].startswith("source "+case["id"]+" still down since ")]
        recoveries=[row for row in reports if row["text"].startswith("source "+case["id"]+" recovered ")]
        if len(recoveries)!=1:
            raise RuntimeError("outage did not produce exactly one recovered lifecycle record")
        duration=recoveries[0]["time_ms"]-since
        limit=duration//POLICY["outage_heartbeat_ms"]+1
        if not beats or len(beats)>limit:
            raise RuntimeError("source-wide outage heartbeats are missing or unbounded")
        evidence.append(dict(source=case["id"],gaps=len(gaps),heartbeats=len(beats),limit=limit,recovered=1))
    if evidence:
        (Path(simulations[0][1]["work"])/"outage-evidence.json").write_text(json.dumps(evidence),encoding="utf-8")


def check_failures(case, variables, cli, owned, environment):
    evidence = []
    for check in case.get("failure_checks", []):
        path = Path(variables["work"]) / (check["id"] + "-candidate.toml")
        cli("connections", "export", path)
        document = tomllib.loads(path.read_text(encoding="utf-8"))
        selected = next(item for item in document["source"] if item["id"] == case["id"])
        selected["settings"]["values"].update(expand(check["settings"], variables))
        private = expand(check.get("environment", {}), variables)
        environment.update(private)
        apply_candidate(document, path, cli)
        collector = Owned([variables["binary"], "--config", str(variables["config"]), "run"],
                          Path(variables["work"]) / (check["id"] + "-run.log"), env=environment)
        owned.append(collector)
        wait(lambda: POLICY["collector_ready_line"] in collector.path.read_text(encoding="utf-8", errors="replace"), [collector])
        def failed():
            snapshot = json.loads(cli("status", "--json"))
            for face in snapshot.get("faces", []):
                reason = face.get("diagnostic") or ""
                if face["name"] == case["id"] and (face.get("link") or {}).get("state") == "down":
                    if not re.search(check["expect"], reason):
                        raise AssertionError("destination failure has the wrong cause: " + reason)
                    return reason
            return False
        reason = wait(failed, [collector])
        text = cli("status")
        if any(value and value in text for value in private.values()):
            raise AssertionError("private fixture credential appeared in status")
        (Path(variables["work"]) / (check["id"] + "-status.txt")).write_text(text, encoding="utf-8")
        evidence.append(dict(id=check["id"], diagnostic=reason))
        collector.stop()
        cli("verify")
    if evidence:
        (Path(variables["work"]) / "failure-status.json").write_text(json.dumps(evidence), encoding="utf-8")


def trim_build():
    try:
        command([sys.executable, str(ROOT / "tools/trim_build.py")], timeout=POLICY["build_seconds"], report_failure=False)
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
        lines = str(error).splitlines()
        print("WARNING: build cleanup deferred: " + (lines[-1] if lines else type(error).__name__), flush=True)


def stress_cases():
    return [dict(case, manifest=str(manifest.relative_to(ROOT)))
            for manifest in sorted((ROOT / "connectors").glob("*/stress.toml"))
            for case in tomllib.loads(manifest.read_text(encoding="utf-8"))["case"]]


def run_stress(case, binary, no_build):
    stress = runpy.run_path(str(ROOT / "tools/stress/run.py"))
    try:
        return stress["run"](case, "short", binary, no_build)
    except stress["SMOKE"]["Skip"] as error:
        raise Skip(str(error)) from error


def main():
    global PREBUILT
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", help="Run one declared case id")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug" / ("kyubi.exe" if os.name == "nt" else "kyubi"))
    parser.add_argument("--no-build", action="store_true", help="Use artifacts already built by the scoped gate")
    parser.add_argument("--build-only", action="store_true", help="Build declared artifacts before starting external services")
    args = parser.parse_args()
    STORAGE["expire"](POLICY["evidence_retention_seconds"])
    trim_build()
    PREBUILT = args.no_build
    variables = dict(root=ROOT, python=sys.executable, suffix=".exe" if os.name == "nt" else "",
                     binary=str(args.binary.resolve()))
    cases = []
    for manifest in sorted((ROOT / "connectors").glob("*/smoke.toml")):
        for case in tomllib.loads(manifest.read_text(encoding="utf-8"))["case"]:
            if not args.case or case["id"] == args.case:
                cases.append(case)
                CARDS[case["id"]] = manifest.parent / "card.toml"

    stresses = [case for case in stress_cases() if not args.case or case["id"] == args.case]
    for case in cases:
        validate_images(case)
    stress_builds = []
    for item in stresses:
        for name in (item["source"], item["destination"]):
            stress_builds.extend(case for manifest in sorted((ROOT / "connectors").glob("*/smoke.toml"))
                                 for case in tomllib.loads(manifest.read_text(encoding="utf-8"))["case"] if case["id"] == name)
    if not PREBUILT:
        collect_builds(cases + stress_builds, variables, check_prerequisites=not args.build_only)
    if args.build_only:
        if BATCH_COMMAND:
            command(BATCH_COMMAND, timeout=POLICY["build_seconds"])
        for case in cases + stress_builds:
            build(case, variables)
            build_contract(case)
        print("Built declared smoke artifacts", flush=True)
        return 0
    failures = 0
    skips = 0
    for case in cases:
        build_contract(case)
    found = False
    for case in cases:
        found = True
        for shape in ("short", "deep"):
            # Keep failed disposable evidence for diagnosis. Only owned processes stop.
            evidence = STORAGE["Evidence"]()
            work = evidence.path
            current = dict(variables, work=work, owner=evidence.owner)
            try:
                current["port"] = available_port(case.get("transport", "tcp"))
                execute(case, shape, current)
                evidence.enforce()
                evidence.finish(True)
                print(f"PASS {case['id']}/{shape}", flush=True)
            except Skip as error:
                skips += 1
                reason = " ".join(str(error).splitlines())
                evidence.finish(True)
                print(f"SKIP {case['id']}/{shape}: {reason}", flush=True)
            except Exception as error:
                failures += 1
                reason = str(error).replace("\n", " ").replace("\r", " ")
                print(f"FAIL {case['id']}/{shape}: {reason}; evidence {work}", flush=True)
            finally:
                evidence.finish(False)
    for case in stresses:
        found = True
        try:
            failures += run_stress(case, args.binary, args.no_build)
        except Skip as error:
            skips += 1
            print(f"SKIP stress {case['id']}/short: {error}", flush=True)
    if not found:
        parser.error("no matching declared cases")
    return 1 if failures else (2 if skips else 0)


if __name__ == "__main__":
    raise SystemExit(main())
