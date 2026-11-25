#!/usr/bin/env python3
"""Mini check queue: runs affected.py for every queued branch at its newest commit, one at a time.

Reads queue/*.txt from the coord checkout, writes ~/checkq/results/<branch>@<sha>.{log,txt}.
Waits while any other affected.py is running on this machine, so lanes never collide.
"""
import os
import re
import subprocess
import time
from pathlib import Path

HOME = Path.home()
COORD = Path(os.environ.get("CHECKQ_COORD", HOME / "coord"))
WORK = Path(os.environ.get("CHECKQ_WORK", HOME / "kyubi-check"))
RESULTS = Path(os.environ.get("CHECKQ_RESULTS", HOME / "checkq" / "results"))
REMOTE = os.environ.get("CHECKQ_REMOTE", "origin")
POLL_SECONDS = int(os.environ.get("CHECKQ_POLL_SECONDS", "60"))
SUMMARY = re.compile(r"AFFECTED RUN|panicked at|^test .* FAILED|Missing build tool|error(\[E\d+\])?:")


def sh(cmd, cwd=None, check=True):
    return subprocess.run(cmd, cwd=cwd, check=check, text=True, capture_output=True).stdout.strip()


def other_check_running():
    out = subprocess.run(["pgrep", "-f", "tools/affected.py"], text=True, capture_output=True).stdout
    return bool(out.strip())


def queued_branches():
    names = []
    for f in sorted((COORD / "queue").glob("*.txt")):
        for line in f.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if line and not line.startswith("#") and line not in names:
                names.append(line)
    return names


def safe(name):
    return re.sub(r"[^A-Za-z0-9._-]", "_", name)


def run_one(branch, sha):
    stem = RESULTS / f"{safe(branch)}@{sha[:8]}"
    log = stem.with_suffix(".log")
    started = time.time()
    sh(["git", "checkout", "-q", "--detach", sha], cwd=WORK)
    with open(log, "w", encoding="utf-8") as out:
        code = subprocess.run(
            ["caffeinate", "-i", "python3", "tools/build_setup.py", "--",
             "python3", "tools/affected.py", "--base", f"{REMOTE}/main"],
            cwd=WORK, stdout=out, stderr=subprocess.STDOUT).returncode
    lines = [l for l in log.read_text(encoding="utf-8", errors="replace").splitlines() if SUMMARY.search(l)]
    minutes = (time.time() - started) / 60
    stem.with_suffix(".txt").write_text(
        f"{branch} {sha[:8]} exit={code} minutes={minutes:.1f}\n" + "\n".join(lines[-30:]) + "\n",
        encoding="utf-8")


def main():
    RESULTS.mkdir(parents=True, exist_ok=True)
    print(f"checkq started: work={WORK}, remote={REMOTE}, results={RESULTS}", flush=True)
    while True:
        try:
            sh(["git", "pull", "-q", "--rebase"], cwd=COORD)
            sh(["git", "fetch", "-q", "--prune", REMOTE], cwd=WORK)
            for branch in queued_branches():
                sha = sh(["git", "rev-parse", f"{REMOTE}/{branch}"], cwd=WORK, check=False)
                if not re.fullmatch(r"[0-9a-f]{40}", sha):
                    continue
                if (RESULTS / f"{safe(branch)}@{sha[:8]}.txt").exists():
                    continue
                while other_check_running():
                    time.sleep(POLL_SECONDS)
                run_one(branch, sha)
        except Exception as e:  # keep the queue alive; the error is visible in the runner log
            print(f"{time.strftime('%H:%M:%S')} {e}", flush=True)
        time.sleep(POLL_SECONDS)


if __name__ == "__main__":
    main()
