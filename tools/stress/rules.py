"""Measure the evaluator's bounded fixtures with the shared owned-process meter.

Build with cargo test --release -p kyubi-rules-engine --test main --no-run,
then pass the printed executable path. The executable owns only disposable fixtures.
"""
import argparse
import json
from pathlib import Path
import runpy
import re
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
runpy.run_path(str(ROOT / "tools/python_runtime.py"))["ensure"]()
import tomllib


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--case", default="", help="Optional Rust test name filter")
    args = parser.parse_args()
    import psutil

    smoke = runpy.run_path(str(ROOT / "tools/smoke/run.py"))
    measure = runpy.run_path(str(ROOT / "tools/stress/measurement.py"))
    policy = tomllib.loads((ROOT / "tools/stress/settings.toml").read_text(encoding="utf-8"))
    limits = json.loads((ROOT / "crates/kyubi-rules-engine/tests/fixtures/bounds.json").read_text(encoding="utf-8"))
    policy["budget"].update(
        collector_peak_bytes=limits["maximum_resident_bytes"],
        runtime_peak_bytes=limits["maximum_resident_bytes"],
        collector_cpu_percent=policy["budget"]["runtime_cpu_percent"],
    )
    args.output.mkdir(parents=True, exist_ok=True)
    child = smoke["Owned"](
        [str(args.executable.resolve()), "--ignored", "--nocapture", "--test-threads=1", "bounds::" + args.case],
        args.output / "tests.log",
    )
    meter = measure["Meter"](psutil, policy, None)
    code = 1
    failure = None
    try:
        while child.process.poll() is None:
            try:
                meter.sample(child, {})
            except psutil.NoSuchProcess:
                if child.process.poll() is None:
                    raise
                break
            time.sleep(policy["poll_seconds"])
        code = child.process.returncode
        if code == 0 and not re.search(r"test result: ok\. [1-9][0-9]* passed", (args.output / "tests.log").read_text(encoding="utf-8")):
            code = 1
            failure = {"cause": "No measurement test ran"}
    except measure["BudgetExceeded"] as error:
        failure = {"cause": str(error), "totals": error.totals}
    finally:
        child.stop()
        result = {"exit_code": code, "peaks": meter.peaks, "failure": failure}
        (args.output / "resources.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps(result), flush=True)
    return code


if __name__ == "__main__":
    sys.exit(main())
