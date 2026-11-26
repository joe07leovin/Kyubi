"""One-off Mac mini proof for the seed lane, excluded from the fixture fix branch."""
import concurrent.futures
import json
import subprocess
import sys


def test_binary():
    output = subprocess.check_output([
        "cargo", "test", "--locked", "-p", "kyubi-host", "--lib", "--no-run",
        "--message-format=json",
    ], text=True)
    for line in output.splitlines():
        msg = json.loads(line)
        if (msg.get("executable") and msg["target"]["name"] == "kyubi_host"
                and msg["profile"]["test"]):
            return msg["executable"]
    raise RuntimeError("No kyubi-host library test executable in Cargo artifacts")


def suite(binary, cohort):
    module = "legacy_probe" if cohort == "before" else "download_tests"
    args = [binary, f"update::fetch::{module}::download_"]
    if cohort == "before":
        args.append("--ignored")
    run = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if "running 6 tests" not in run.stdout:
        raise RuntimeError(f"Wrong test selection: {run.stdout[:500]}")
    return run.returncode, run.stdout


def stress(binary, workspace):
    failures = {"before": 0, "after": 0}
    overlap = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pair:
        for index in range(1, 51):
            jobs = {key: pair.submit(suite, binary, key) for key in failures}
            for key, job in jobs.items():
                code, output = job.result()
                if code:
                    failures[key] += 1
                    lines = output.splitlines()
                    for line in lines:
                        if "BASELINE unexpected" in line or " ... FAILED" in line or "left:" in line or "right:" in line:
                            print(f"FETCH STRESS {key} round={index} {line}", flush=True)
                    if failures[key] == 1:
                        print(output, flush=True)
            overlap += workspace.poll() is None
    print(f"FETCH STRESS before={50-failures['before']}/50 passed; "
          f"after={50-failures['after']}/50 passed; workspace overlap={overlap}/50", flush=True)
    return overlap == 50 and not failures["after"]


def main():
    binary = test_binary()
    cmd = ["cargo", "test", "--locked", "--workspace", "--no-fail-fast"]
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as workspace:
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            proof = None
            for line in workspace.stdout:
                print(line, end="", flush=True)
                if proof is None and line.lstrip().startswith("Running "):
                    proof = pool.submit(stress, binary, workspace)
            code = workspace.wait()
            valid = proof is not None and proof.result()
            print(f"FETCH WORKSPACE exit={code}", flush=True)
            return int(bool(code) or not valid)


if __name__ == "__main__":
    sys.exit(main())
