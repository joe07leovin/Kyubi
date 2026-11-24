"""Helpers the install checks share (linux_check.py, container_check.py).

Each check proves an install form with the same yardstick: a producer sends numbered readings
and moves on only after Kyubi confirmed the last one sealed, so the sealed numbers must run from
1 up with no gap, and the log must verify. Steps are timed for the lane's Result.
"""

import json
import os
import re
import subprocess
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PLACES = tomllib.loads((ROOT / "packaging/places.toml").read_text())
TIMES = []
# The page marker the web build writes (web/vite.config.ts): the commit the screens came from.
BUILD_MARK = re.compile(rb'<meta name="kyubi-build" content="([^"]*)">')


def release_commit():
    """The commit being released: KYUBI_BUILD_ID if the release set it, else this checkout's HEAD."""
    given = os.environ.get("KYUBI_BUILD_ID")
    if given:
        return given
    return run(["git", "-C", str(ROOT), "rev-parse", "HEAD"]).stdout.strip()


def screens_are_from(page, expected):
    """The served or embedded page names the commit `expected`; else why not, in plain words."""
    found = BUILD_MARK.search(page)
    if found is None:
        raise AssertionError("the screens carry no build marker: they were built before it, or not at all")
    built = found.group(1).decode()
    if built != expected:
        raise AssertionError(f"the screens were built from {built}, the release is {expected}: stale web build")
    return built


def run(argv, *, check=True, capture=True, timeout=600, env=None):
    result = subprocess.run(argv, text=True, capture_output=capture, timeout=timeout, env=env)
    if check and result.returncode:
        raise RuntimeError(f"{' '.join(map(str, argv))} exited {result.returncode}:\n"
                           f"{result.stdout}\n{result.stderr}")
    return result


def until(check, what, seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.5)
    raise RuntimeError(f"timed out waiting for {what}")


def step(name):
    """Time one step of the check."""
    def wrap(function):
        def timed(*args):
            started = time.monotonic()
            result = function(*args)
            TIMES.append((name, time.monotonic() - started))
            print(f"ok  {name}  {TIMES[-1][1]:.1f} s", flush=True)
            return result
        return timed
    return wrap


def sealed_values(machine):
    """The producer's numbers in the log; `machine.kyubi(*words)` runs one Kyubi command."""
    rows = [json.loads(line) for line in machine.kyubi("read", "--since", "1", "--json").stdout.splitlines() if line.strip()]
    # The producer's number is the reading's value as it arrived on the wire.
    return [int(row["value"]["value"]) for row in rows if row.get("kind") == "reading"]


def nothing_missing(machine):
    """The producer sends the next number only after Kyubi confirmed the last one sealed, so
    every confirmed number from 1 up must be in the log: repeats are allowed, gaps are not."""
    machine.kyubi("verify")
    values = sorted(set(sealed_values(machine)))
    assert values, "no reading was sealed"
    assert values == list(range(1, values[-1] + 1)), f"a gap in the sealed readings: {values[:20]}..."
    return values[-1]


def sealing(machine, more_than):
    until(lambda: len(sealed_values(machine)) > more_than, f"more than {more_than} sealed readings", 90)


def report():
    print("\n| Step | Seconds |\n| --- | ---: |")
    for name, seconds in TIMES:
        print(f"| {name} | {seconds:.1f} |")
