"""Repeat an existing named gate under owned, bounded CPU/disk pressure."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import sys
import time
runpy.run_path(str(Path(__file__).with_name("python_runtime.py")))["ensure"]()
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SMOKE = runpy.run_path(str(ROOT / "tools/smoke/run.py"))

def command(argv):
    return [sys.executable if item == "python" else item for item in argv]

def worker(kind, directory, policy):
    ready = directory / (kind + ".ready")
    ready.touch()
    if kind.startswith("cpu"):
        block = bytes(policy["cpu_block_bytes"])
        while True:
            until = time.monotonic() + policy["cpu_period_seconds"] * policy["cpu_duty"]
            while time.monotonic() < until:
                block = hashlib.sha256(block).digest()
            time.sleep(policy["cpu_period_seconds"] * (1 - policy["cpu_duty"]))
    else:
        block = bytes(policy["disk_block_bytes"])
        with (directory / "load.tmp").open("w+b") as output:
            while True:
                output.seek(0)
                output.write(block)
                output.flush()
                os.fsync(output.fileno())
                time.sleep(policy["disk_pause_seconds"])

def wait(child, seconds, poll):
    until = time.monotonic() + seconds
    while child.process.poll() is None and time.monotonic() < until:
        time.sleep(poll)
    return child.process.poll()

@contextmanager
def awake(enabled):
    """Hold a reversible process/thread power request, not a machine setting."""
    if not enabled or os.name != "nt":
        yield
        return
    import ctypes
    state = ctypes.WinDLL("kernel32", use_last_error=True).SetThreadExecutionState
    state.argtypes = [ctypes.c_uint32]
    state.restype = ctypes.c_uint32
    # Immutable Windows EXECUTION_STATE flags: continuous and system required.
    continuous, required = 0x80000000, 0x00000001
    previous = state(continuous | required)
    if not previous:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        yield
    finally:
        state(previous | continuous)


def run(policy, name, prepare=True):
    case = policy["case"][name]
    if policy["runs"] <= 0 or policy["cpu_workers"] < 1 or not 0 < policy["cpu_duty"] <= 1:
        raise ValueError("Invalid repeat count or CPU load")
    for key in ("run_timeout_seconds", "poll_seconds", "ready_timeout_seconds", "cpu_period_seconds", "cpu_block_bytes", "disk_block_bytes", "disk_pause_seconds", "output_preview_bytes"):
        if policy[key] <= 0 or not math.isfinite(policy[key]):
            raise ValueError("Invalid load/time budget: " + key)
    with awake(policy["prevent_sleep"]):
        evidence = SMOKE["STORAGE"]["Evidence"]()
        (evidence.path / "policy.json").write_text(json.dumps(policy, indent=2), encoding="utf-8")
        print("START " + name + " evidence=" + str(evidence.path), flush=True)
        owned = []
        def start(argv, filename):
            child = SMOKE["Owned"](command(argv), evidence.path / filename)
            owned.append(child)
            return child
        results = []
        workers = []
        try:
            if prepare:
                child = start(case["prepare"], "prepare.log")
                status = wait(child, policy["run_timeout_seconds"], policy["poll_seconds"])
                child.stop()
                if status != 0:
                    raise RuntimeError("Preparation failed; evidence " + str(evidence.path))
            for kind in ["cpu-" + str(n) for n in range(policy["cpu_workers"])] + ["disk"]:
                child = start([sys.executable, str(Path(__file__).resolve()), "--worker", kind, "--directory", str(evidence.path), "--policy", str(evidence.path / "policy.json")], kind + ".log")
                workers.append(child)
                until = time.monotonic() + policy["ready_timeout_seconds"]
                while not (evidence.path / (kind + ".ready")).exists():
                    if child.process.poll() is not None or time.monotonic() >= until:
                        raise RuntimeError("Load worker did not start; evidence " + str(evidence.path))
                    time.sleep(policy["poll_seconds"])
            first = None
            def require_load():
                for child in workers:
                    if child.process.poll() is not None:
                        raise RuntimeError("Load worker exited; see " + str(child.path))
            for index in range(policy["runs"]):
                require_load()
                child = start(case["command"], "run-" + str(index + 1) + ".log")
                started = time.monotonic()
                status = wait(child, policy["run_timeout_seconds"], policy["poll_seconds"])
                child.stop()
                require_load()
                row = dict(run=index + 1, exit=status, timed_out=status is None, seconds=time.monotonic() - started, output=str(child.path))
                results.append(row)
                if status != 0 and first is None:
                    first = row
                    with child.path.open("rb") as output:
                        print("FIRST FAILURE (full output: " + str(child.path) + "): " + output.read(policy["output_preview_bytes"]).decode("utf-8", "replace"), flush=True)
                summary = dict(case=name, runs=len(results), failures=sum(r["exit"] != 0 for r in results), first_failure=first, results=results)
                (evidence.path / "result.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
                evidence.enforce()
                print(f"{name}: runs={summary['runs']} failures={summary['failures']} evidence={evidence.path}", flush=True)
            return int(any(r["exit"] != 0 for r in results))
        finally:
            for child in reversed(owned):
                child.stop()
            evidence.finish(False)  # Keep every run and the summary, including all failures.

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case")
    parser.add_argument("--policy", type=Path, default=Path(__file__).with_suffix(".toml"))
    parser.add_argument("--no-prepare", action="store_true")
    parser.add_argument("--worker")
    parser.add_argument("--directory", type=Path)
    args = parser.parse_args()
    policy = (json.loads if args.policy.suffix == ".json" else tomllib.loads)(args.policy.read_text(encoding="utf-8"))
    policy["path"] = str(args.policy.resolve())
    if args.worker:
        worker(args.worker, args.directory, policy)
        return 0
    if args.case not in policy["case"]:
        parser.error("Choose a named case from the policy")
    return run(policy, args.case, not args.no_prepare)

if __name__ == "__main__":
    raise SystemExit(main())
