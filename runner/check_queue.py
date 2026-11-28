#!/usr/bin/env python3
"""Mini check queue: checks queued branches at their newest commit as merge trains.

Up to CHECKQ_TRAIN_SIZE pending branches are merged onto main and checked together once;
if that fails, each member is checked alone. One check at a time on this machine.

Reads queue/*.txt from the coord checkout, writes ~/checkq/results/<branch>@<sha>.{log,txt}.
Waits while any other affected.py is running on this machine, so lanes never collide.
"""
import os
import re
import subprocess
import time
from pathlib import Path

import trim_target

HOME = Path.home()
COORD = Path(os.environ.get("CHECKQ_COORD", HOME / "coord"))
WORK = Path(os.environ.get("CHECKQ_WORK", HOME / "kyubi-check"))
RESULTS = Path(os.environ.get("CHECKQ_RESULTS", HOME / "checkq" / "results"))
REMOTE = os.environ.get("CHECKQ_REMOTE", "origin")
POLL_SECONDS = int(os.environ.get("CHECKQ_POLL_SECONDS", "60"))
# Two lanes check at once (owner 2026-11-28): each lane is one runner with its own checkout
# (CHECKQ_WORK) and its own queue files. CHECKQ_ONLY names the queue files a lane reads (comma
# separated; empty = all); CHECKQ_EXCEPT names files another lane owns: they are not read, and a
# branch named in one of them is left to that lane even if a file of this lane names it too.
# CHECKQ_SHARE=1: do not wait for another lane's check to end. CHECKQ_NAME marks the lane in
# the runner log and in train names.
ONLY = [n for n in os.environ.get("CHECKQ_ONLY", "").split(",") if n]
EXCEPT = [n for n in os.environ.get("CHECKQ_EXCEPT", "").split(",") if n]
SHARE = os.environ.get("CHECKQ_SHARE", "") == "1"
NAME = os.environ.get("CHECKQ_NAME", "")
SUMMARY = re.compile(r"AFFECTED RUN|panicked at|^test .* FAILED|Missing build tool|error(\[E\d+\])?:")


def sh(cmd, cwd=None, check=True):
    return subprocess.run(cmd, cwd=cwd, check=check, text=True, capture_output=True).stdout.strip()


def other_check_running():
    out = subprocess.run(["pgrep", "-f", "tools/affected.py"], text=True, capture_output=True).stdout
    return bool(out.strip())


def must_wait():
    """A lane that shares the machine starts beside another lane's check; a single lane waits."""
    return not SHARE and other_check_running()


def names_in(f):
    return [l.strip() for l in f.read_text(encoding="utf-8").splitlines()
            if l.strip() and not l.strip().startswith("#")]


def queued_branches():
    names, elsewhere = [], set()
    files = sorted((COORD / "queue").glob("*.txt"))
    for f in files:
        if f.name in EXCEPT:
            elsewhere.update(names_in(f))
    for f in files:
        if f.name in EXCEPT or (ONLY and f.name not in ONLY):
            continue
        for line in names_in(f):
            if line not in names and line not in elsewhere:
                names.append(line)
    return names


def safe(name):
    return re.sub(r"[^A-Za-z0-9._-]", "_", name)


def run_one(branch, sha):
    stem = RESULTS / f"{safe(branch)}@{sha[:8]}"
    log = stem.with_suffix(".log")
    started = time.time()
    clean_work(f"{safe(branch)}-{sha[:8]}-before")
    # Test what would land: the branch merged onto current main, not the branch on its old base.
    sh(["git", "checkout", "-q", "--detach", f"{REMOTE}/main"], cwd=WORK)
    merged = subprocess.run(["git", *GIT_ID, "merge", "-q", "--no-edit", sha], cwd=WORK,
                            text=True, capture_output=True)
    if merged.returncode != 0:
        subprocess.run(["git", "merge", "--abort"], cwd=WORK, capture_output=True)
        write_result(branch, sha, f"{branch} {sha[:8]} exit=conflict: does not merge onto {REMOTE}/main\n")
        return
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


TRAIN_SIZE = int(os.environ.get("CHECKQ_TRAIN_SIZE", "6"))
GIT_ID = ["-c", "user.name=checkq", "-c", "user.email=checkq@localhost"]


def pending():
    out = []
    for branch in queued_branches():
        sha = sh(["git", "rev-parse", f"{REMOTE}/{branch}"], cwd=WORK, check=False)
        if re.fullmatch(r"[0-9a-f]{40}", sha) and not (RESULTS / f"{safe(branch)}@{sha[:8]}.txt").exists():
            out.append((branch, sha))
    return out


def clean_work(label):
    """Keep what the last check wrote into tracked files (screenshots), then reset the checkout."""
    changed = sh(["git", "status", "--porcelain"], cwd=WORK).splitlines()
    if changed:
        keep = RESULTS / f"outputs-{label}"
        keep.mkdir(parents=True, exist_ok=True)
        for line in changed:
            path = line[3:].strip().strip('"')
            src = WORK / path
            if src.is_file():
                dst = keep / path
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_bytes(src.read_bytes())
    sh(["git", "merge", "--abort"], cwd=WORK, check=False)
    sh(["git", "reset", "-q", "--hard"], cwd=WORK)
    # Every untracked, non-ignored path goes: a leftover crates/<x> folder breaks the whole
    # workspace (cargo reads crates/*). Ignored build output (target/, node_modules/) stays.
    sh(["git", "clean", "-q", "-fd"], cwd=WORK, check=False)
    # A crate folder left by another branch (only ignored test data inside, no Cargo.toml)
    # survives git clean and breaks `cargo metadata` for every later check: remove it.
    for parent in ("crates", "connectors"):
        for d in (WORK / parent).iterdir() if (WORK / parent).is_dir() else []:
            if d.is_dir() and not (d / "Cargo.toml").exists() and not sh(
                    ["git", "ls-files", "--", str(d.relative_to(WORK))], cwd=WORK, check=False):
                import shutil
                shutil.rmtree(d, ignore_errors=True)


def write_result(branch, sha, text):
    (RESULTS / f"{safe(branch)}@{sha[:8]}.txt").write_text(text, encoding="utf-8")


def run_train(train):
    """Merge every member onto main and check the combination once.

    Pass: every member passes. Fail: members are checked one by one, so the culprit is named.
    A member that conflicts is left out of this train; alone on main it gets a conflict result.
    """
    sh(["git", "checkout", "-q", "--detach", f"{REMOTE}/main"], cwd=WORK)
    members = []
    for branch, sha in train:
        merged = subprocess.run(["git", *GIT_ID, "merge", "-q", "--no-edit", sha], cwd=WORK,
                                text=True, capture_output=True)
        if merged.returncode == 0:
            members.append((branch, sha))
            continue
        subprocess.run(["git", "merge", "--abort"], cwd=WORK, capture_output=True)
        if not members:
            write_result(branch, sha, f"{branch} {sha[:8]} exit=conflict: does not merge onto {REMOTE}/main\n")
    if len(members) < 2:
        for branch, sha in members:
            run_one(branch, sha)
        return
    stamp = time.strftime("%Y%m%d-%H%M%S") + (f"-{NAME}" if NAME else "")
    log = RESULTS / f"train-{stamp}.log"
    started = time.time()
    with open(log, "w", encoding="utf-8") as out:
        out.write("train: " + " ".join(f"{b}@{s[:8]}" for b, s in members) + "\n")
        out.flush()
        code = subprocess.run(
            ["caffeinate", "-i", "python3", "tools/build_setup.py", "--",
             "python3", "tools/affected.py", "--base", f"{REMOTE}/main"],
            cwd=WORK, stdout=out, stderr=subprocess.STDOUT).returncode
    minutes = (time.time() - started) / 60
    print(f"{time.strftime('%H:%M:%S')} train-{stamp} exit={code} minutes={minutes:.1f} members={len(members)}", flush=True)
    if code == 0:
        for branch, sha in members:
            write_result(branch, sha, f"{branch} {sha[:8]} exit=0 minutes={minutes:.1f} "
                                      f"train=train-{stamp} (passed merged with {len(members) - 1} others)\n")
        return
    for branch, sha in members:
        # A member whose branch moved on while the train ran is not worth a check of its own:
        # the new head is picked up as pending on the next round.
        sh(["git", "fetch", "-q", "--prune", REMOTE], cwd=WORK, check=False)
        if sh(["git", "rev-parse", f"{REMOTE}/{branch}"], cwd=WORK, check=False) != sha:
            write_result(branch, sha, f"{branch} {sha[:8]} exit=superseded: the branch has a newer commit" + chr(10))
            continue
        run_one(branch, sha)


def build_running():
    for name in ("cargo", "rustc"):
        if subprocess.run(["pgrep", "-x", name], text=True, capture_output=True).stdout.strip():
            return True
    return other_check_running()


def trim_build_output():
    """Build output never grows past the limit: least recently used files go first."""
    targets = [WORK / "target"]
    listed = Path(__file__).with_name("trim-dirs.txt")
    if listed.exists():
        for line in listed.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if line and not line.startswith("#"):
                targets.append(HOME / line)
    for target in targets:
        if not target.is_dir():
            continue
        # This lane's own folder is idle whenever this lane is between checks. Another
        # folder is only touched while nothing is building anywhere.
        if target != WORK / "target" and build_running():
            continue
        before, freed = trim_target.trim(target, trim_target.MAX_GB * trim_target.GB,
                                         trim_target.KEEP_GB * trim_target.GB)
        if freed:
            print(f"{time.strftime('%H:%M:%S')} trimmed {target}: {before / trim_target.GB:.1f} GB, "
                  f"freed {freed / trim_target.GB:.1f} GB", flush=True)


def main():
    RESULTS.mkdir(parents=True, exist_ok=True)
    print(f"checkq started: work={WORK}, remote={REMOTE}, results={RESULTS}, train={TRAIN_SIZE}"
          f"{', lane=' + NAME if NAME else ''}{', only=' + ','.join(ONLY) if ONLY else ''}"
          f"{', except=' + ','.join(EXCEPT) if EXCEPT else ''}{', shares the machine' if SHARE else ''}", flush=True)
    while True:
        try:
            sh(["git", "pull", "-q", "--rebase"], cwd=COORD)
            sh(["git", "fetch", "-q", "--prune", REMOTE], cwd=WORK)
            trim_build_output()
            todo = pending()
            if todo:
                while must_wait():
                    time.sleep(POLL_SECONDS)
                clean_work(time.strftime("%Y%m%d-%H%M%S"))
                if len(todo) == 1:
                    run_one(*todo[0])
                else:
                    run_train(todo[:TRAIN_SIZE])
        except Exception as e:  # keep the queue alive; the error is visible in the runner log
            print(f"{time.strftime('%H:%M:%S')} {e}", flush=True)
        time.sleep(POLL_SECONDS)


if __name__ == "__main__":
    main()
