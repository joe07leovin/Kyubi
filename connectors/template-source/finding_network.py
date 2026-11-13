"""Simulated plant network for finding devices, run by the smoke case beside this file.

Loopback devices from this package's own simulator: one answers, one answers slowly,
one is on the never-ask list, one only announces itself, one exists only in an asset
list. Uses the normal install, connections, names and finding commands. Keep it when
copying the package; it reads its package name from its folder.
"""
import argparse
import json
import os
from pathlib import Path
import runpy
import signal
import socket
import sys
import time
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PACKAGE = HERE.name
NAMESPACE = tomllib.loads((HERE / "policy.toml").read_text(encoding="utf-8"))["namespace"]
SMOKE = runpy.run_path(str(ROOT / "tools/smoke/run.py"), run_name="finding_fixture")
SUFFIX = ".exe" if os.name == "nt" else ""
EVERY, WAIT, SLOW = 2000, 1800, 1200


def free_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug" / ("kyubi" + SUFFIX))
    parser.add_argument("--network-only", action="store_true",
                        help="Set up and keep the simulated network running for the tutorial")
    args = parser.parse_args()
    work = args.work / "finding-network"
    work.mkdir(parents=True)
    state = work / "state"
    config = work / "channels.toml"
    config.write_text(SMOKE["CONFIG"]("finding", state), encoding="utf-8")
    ask_port, listen_port = free_port(), free_port()
    artifact = ROOT / "target/debug" / (PACKAGE + SUFFIX)
    variables = dict(root=ROOT, python=sys.executable, suffix=SUFFIX, binary=str(args.binary),
                     work=work, state=state, config=config)

    def cli(*arguments):
        return SMOKE["command"]([str(args.binary), "--config", str(config), *map(str, arguments)])

    def refused(*arguments):
        try:
            cli(*arguments)
        except RuntimeError as error:
            return str(error)
        raise RuntimeError("expected a refusal: " + " ".join(map(str, arguments)))

    def interrupted(*_):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, interrupted)
    owned = []
    evidence = {}
    try:
        def device(name, address, *options):
            case = dict(id=name, ready_line="READY (?P<endpoint>[^\\r\\n]+)",
                        simulator_command=[str(artifact), "--simulate", f"{address}:{ask_port}", *options])
            return SMOKE["start_simulator"](case, dict(variables), owned)
        confirmed = device("confirmed", "127.0.0.7")
        answers = device("answers", "127.0.0.2")
        slow = device("slow", "127.0.0.3", "--slow-ms", str(SLOW))
        fragile = device("fragile", "127.0.0.4")
        device("announces", "127.0.0.5", "--announce", f"127.0.0.1:{listen_port}")

        # The reader connection a person already confirmed: the normal install path,
        # with this run's ports in the reviewed finding data.
        SMOKE["install"](dict(
            id="line2", artifact=str(artifact),
            manifest_command=[str(artifact), "--package-manifest", "{artifact_name}", "{artifact_hash}", "{artifact_bytes}"],
            runtime_documents={"finding.toml": dict(
                source=f"connectors/{PACKAGE}/finding.toml",
                replacements={"ask_port = 47901": f"ask_port = {ask_port}",
                              "127.0.0.1:47902": f"127.0.0.1:{listen_port}"})},
            settings=dict(endpoint=f"127.0.0.7:{ask_port}"),
            channels=[dict(protocol=dict(namespace=NAMESPACE), address="counter", encoding="u64be")],
            policy=dict(interval_ms=100)), variables, cli)
        names = ROOT / "target/debug" / ("template-names" + SUFFIX)
        SMOKE["install"](dict(
            id="assets", artifact=str(names),
            manifest_command=[str(names), "--package-manifest", "{artifact_name}", "{artifact_hash}", "{artifact_bytes}"],
            settings={}), variables, cli)
        sources_before = sorted(s["id"] for s in connections(cli, work))
        assets = work / "assets.tsv"
        assets.write_text("\n".join("\t".join(row) for row in [
            ["127.0.0.6", "Line_3_controller", "Packing line, only in this list", "", "", "", "", ""],
            ["127.0.0.2", "Line_1_controller", "Filling line", "", "", "", "", ""],
            ["%MW0", "Pump_Flow_PV", "Not a network address", "", "", "", "", ""],
        ]) + "\n", encoding="utf-8")
        if args.network_only:
            print(f"Simulated network ready; configuration {config}", flush=True)
            print("127.0.0.2 answers, 127.0.0.3 answers slowly, 127.0.0.4 is fragile,"
                  " 127.0.0.5 announces itself, 127.0.0.6 is only in assets.tsv,"
                  " 127.0.0.7 is the connected line2. Stop with Ctrl+C.", flush=True)
            try:
                while all(child.process.poll() is None for child in owned):
                    time.sleep(1)
            except KeyboardInterrupt:
                pass
            return

        # 1. No traffic: an asset list already read as names.
        cli("names", "import", "--reader", "assets", "--device", "site", "--source", "asset-list", assets)
        check("off" in refused("finding", "from-names"), "files way was not off by default")
        cli("finding", "on", "files", "--by", "Ann")
        out = cli("finding", "from-names")
        check("127.0.0.6: new proposal (file)" in out and "1 row(s) were not network addresses" in out, out)

        # 2. Listening only.
        check("off" in refused("finding", "listen", "--reader", "line2", "--seconds", "2"), "listen was not off")
        cli("finding", "on", "listen", "--by", "Ann")
        out = cli("finding", "listen", "--reader", "line2", "--seconds", "2")
        check("127.0.0.5: new proposal (heard)" in out, out)

        # 3. Asking: nothing leaves before a signed approval.
        check("No signed approval" in refused("finding", "ask", "--reader", "line2"), "asked without approval")
        check(not (work / "state/finding/questions.jsonl").exists(), "question record before approval")
        approve(cli, "127.0.0.2-127.0.0.4", EVERY, WAIT, "Ann")
        cli("finding", "never-ask", "add", "127.0.0.4", "--note", "old controller, do not touch", "--by", "Bo")
        confirmed_before = confirmed.path.read_text().count("QUESTION")
        started = time.monotonic()
        out = cli("finding", "ask", "--reader", "line2")
        evidence["ask_seconds"] = round(time.monotonic() - started, 3)
        check("127.0.0.2: answered" in out and "127.0.0.3: answered" in out, out)
        check("127.0.0.4: skipped, on the never-ask list" in out and "2 question(s) sent" in out, out)
        check("QUESTION" not in fragile.path.read_text(), "the never-ask device was asked")
        for sim in (answers, slow):
            check(sim.path.read_text().count("QUESTION") == 1, "not exactly one question: " + sim.path.name)
        check(confirmed.path.read_text().count("QUESTION") == confirmed_before, "a device outside the range was asked")
        records = read_records(work)
        questions = [r for r in records if r["kind"] == "question"]
        check(len(questions) == 2 and all(r["kind"] == "outcome" for r in records[1::2]), "record mismatch")
        gaps = [b["at_ms"] - a["at_ms"] for a, b in zip(questions, questions[1:])]
        check(all(gap >= EVERY - 20 for gap in gaps), f"questions faster than the pace: {gaps}")
        evidence["question_gaps_ms"] = gaps
        refusal = refused("finding", "approve", "--range", "127.0.0.2-127.0.0.4", "--every-ms", EVERY, "--wait-ms", WAIT)
        check("overlaps the never-ask list at 127.0.0.4" in refusal, refusal)
        show = cli("finding", "show")
        rows = {line.split(" | ")[0]: line for line in show.splitlines() if line.startswith("127.")}
        check(set(rows) == {"127.0.0.2", "127.0.0.3", "127.0.0.5", "127.0.0.6"}, show)
        check("file, asked" in rows["127.0.0.2"] and " | 2 | " in rows["127.0.0.2"], "seen twice is not one proposal")
        check("line2 (answers the same reader" in rows["127.0.0.3"], rows["127.0.0.3"])
        check("none yet" in rows["127.0.0.6"], rows["127.0.0.6"])

        # Stop ends asking within one interval.
        approve(cli, "127.0.0.8-127.0.0.40", EVERY, WAIT, "Ann")
        log = work / "ask-stopped.log"
        asking = SMOKE["Owned"]([str(args.binary), "--config", str(config), "finding", "ask", "--reader", "line2"], log)
        owned.append(asking)
        SMOKE["wait"](lambda: log.read_text().count("no answer") >= 2, [])
        cli("finding", "stop", "--by", "Cy")
        stopped = time.monotonic()
        stopped_ms = time.time() * 1000
        while asking.process.poll() is None and time.monotonic() - stopped < 10:
            time.sleep(0.05)
        evidence["stop_seconds"] = round(time.monotonic() - stopped, 3)
        check(asking.process.poll() == 0, "asking did not end after stop")
        check(evidence["stop_seconds"] * 1000 <= EVERY + 500, f"stop took {evidence['stop_seconds']} s")
        check("Asking ended early" in log.read_text(), log.read_text())
        check(all(r["at_ms"] <= stopped_ms for r in read_records(work) if r["kind"] == "question"),
              "a question left after stop")

        # A device that stops answering is flagged, never removed.
        answers.stop()
        approve(cli, "127.0.0.2", EVERY, WAIT, "Ann")
        out = cli("finding", "ask", "--reader", "line2")
        check("flagged (kept)" in out, out)
        show = cli("finding", "show")
        check(any(line.startswith("127.0.0.2 |") and "stopped answering; kept" in line for line in show.splitlines()), show)

        # Nothing connects: the configured sources are exactly the ones a person set up.
        check(sorted(s["id"] for s in connections(cli, work)) == sources_before, "a proposal became a source")
        evidence["questions"] = len([r for r in read_records(work) if r["kind"] == "question"])
        (work / "finding-proof.txt").write_text(show, encoding="utf-8")
        (work / "finding-evidence.json").write_text(json.dumps(evidence), encoding="utf-8")
        print("Finding network PASS " + json.dumps(evidence), flush=True)
    finally:
        for child in reversed(owned):
            child.stop()


def approve(cli, address_range, every, wait, by):
    review = cli("finding", "approve", "--range", address_range, "--every-ms", every, "--wait-ms", wait)
    digest = next(line.removeprefix("Review digest: ") for line in review.splitlines()
                  if line.startswith("Review digest: "))
    cli("finding", "approve", "--range", address_range, "--every-ms", every, "--wait-ms", wait,
        "--confirm", digest, "--by", by)


def read_records(work):
    path = work / "state/finding/questions.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]


def connections(cli, work):
    path = work / f"export-{time.monotonic_ns()}.toml"
    cli("connections", "export", path)
    return tomllib.loads(path.read_text(encoding="utf-8")).get("source", [])


if __name__ == "__main__":
    main()
