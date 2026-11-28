"""Exercise reporting through the normal CLI and the existing disposable source harness."""
import argparse
import os
from pathlib import Path
import sys
import tomllib
import run as smoke


# Disposable simulator policy, not an operating default.
ABSOLUTE = 10


def check_history(records):
    baseline = None
    changes = []
    receipts = []
    for row in records:
        if row.get("kind") == "context":
            # The existing collector conservatively starts a baseline at a table revision.
            baseline = None
        elif row.get("kind") == "reading":
            value = int(row["value"])
            if row.get("sealed_kind") == "folded":
                if baseline is None or abs(value - baseline) > ABSOLUTE:
                    raise AssertionError("A receipt crossed a context or deadband boundary")
                if row.get("received", 0) <= 0:
                    raise AssertionError("A receipt did not account for its inputs")
                receipts.append(row)
            else:
                if baseline is not None and abs(value - baseline) <= ABSOLUTE:
                    raise AssertionError("A within-band reading became a history sample")
                baseline = value
                changes.append(row)
    return changes, receipts


class Reporting:
    def plan(self, plan):
        return plan

    def configure(self, cli, variables):
        Path(variables["config"]).with_name("reporting.toml").write_text(
            f"[defaults]\nabsolute={ABSOLUTE}\nunit='fixture-count'\nheartbeat_ms=60000\n",
            encoding="utf-8")

    def prepare(self, item, variables):
        pass

    def qualify(self, **kwargs):
        pass

    def run(self, case, variables, cli, environment, simulations, owned):
        collector = smoke.Owned([variables["binary"], "--config", str(variables["config"]), "run"],
                                Path(variables["work"]) / "reporting-run.log", env=environment)
        owned.append(collector)

        def reported():
            records = smoke.rows(cli)
            changes, receipts = check_history(records)
            return (changes, receipts) if len(changes) >= 3 and receipts else None

        changes, receipts = smoke.wait(reported, [collector])
        collector.stop()
        records = smoke.rows(cli)
        changes, receipts = check_history(records)
        if len(changes) < 3 or not receipts:
            raise AssertionError("Normal CLI did not show changes and durable input counts")
        # The shared command helper refuses a nonzero verify exit; no English-text parsing.
        cli("verify")
        print(f"REPORTING CLI: {len(changes)} changes; {len(receipts)} count receipts; chain verified", flush=True)
        print("STORE CHANGES CHECK PASSED", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--binary", type=Path, default=smoke.ROOT / "target/debug" / ("kyubi.exe" if os.name == "nt" else "kyubi"))
    args = parser.parse_args()
    smoke.PREBUILT = args.no_build
    manifest = smoke.ROOT / "connectors/template-source/smoke.toml"
    case = next(c for c in tomllib.loads(manifest.read_text(encoding="utf-8"))["case"] if c["id"] == "template-source")
    smoke.CARDS[case["id"]] = manifest.parent / "card.toml"
    evidence = smoke.STORAGE["Evidence"]()
    variables = dict(root=smoke.ROOT, python=sys.executable, suffix=".exe" if os.name == "nt" else "",
                     binary=str(args.binary.resolve()), work=evidence.path, owner=evidence.owner)
    try:
        if not args.no_build:
            smoke.collect_builds([case], variables)
        smoke.execute(case, "short", variables, Reporting())
        evidence.enforce()
        evidence.finish(True)
    except Exception:
        print("Evidence retained:", evidence.path, file=sys.stderr)
        raise
    finally:
        evidence.finish(False)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
