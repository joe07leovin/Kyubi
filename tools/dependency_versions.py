"""Refuse growth in duplicate dependency versions, using the locked all-platform tree."""
from __future__ import annotations

import argparse
from collections import defaultdict
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
POLICY = "tools/dependency-versions.toml"
COMMAND = ["cargo", "tree", "--locked", "--offline", "-d", "--workspace",
           "--target", "all", "--prefix", "none", "--depth", "0"]
PACKAGE = re.compile(r"([A-Za-z0-9_-]+) v([0-9][^\s]*)(?: \([^\r\n]*\))*")


def counts(output):
    versions = defaultdict(set)
    for line in output.splitlines():
        if not line.strip():
            continue
        match = PACKAGE.fullmatch(line.strip())
        if not match:
            raise ValueError(f"unexpected cargo tree package line: {line!r}")
        versions[match[1]].add(match[2])
    return {name: len(values) for name, values in sorted(versions.items()) if len(values) > 1}


def policy(text):
    value = tomllib.loads(text)
    if set(value) != {"version", "duplicates"} or type(value["version"]) is not int or value["version"] != 1:
        raise ValueError("invalid dependency-version policy")
    table = value["duplicates"]
    if not isinstance(table, dict) or any(not name or type(cap) is not int or cap < 2
                                          for name, cap in table.items()):
        raise ValueError("duplicate-version counts must be integers of at least two")
    return table


def no_growth(current, previous):
    growth = {name: cap for name, cap in current.items() if cap > previous.get(name, 1)}
    if growth:
        raise ValueError(f"duplicate dependency versions grew: {growth}")


def history(root, current):
    def git(*args):
        return subprocess.run(["git", *args], cwd=root, text=True, capture_output=True,
                              check=True).stdout
    if git("rev-parse", "--is-shallow-repository").strip() != "false":
        raise ValueError("full policy history is required for the version ratchet")
    revisions = git("log", "--full-history", "--format=%H", "--", POLICY).splitlines()
    for revision in revisions:
        found = policy(git("show", f"{revision}:{POLICY}"))
        # Compare actual DAG parents, not chronological neighbors from independent branches.
        for parent in git("show", "-s", "--format=%P", revision).split():
            if git("ls-tree", "--name-only", parent, "--", POLICY).strip():
                no_growth(found, policy(git("show", f"{parent}:{POLICY}")))
    if revisions:
        no_growth(current, policy(git("show", f"HEAD:{POLICY}")))


def verify(actual, allowed):
    no_growth(actual, allowed)
    if actual != allowed:
        raise ValueError("dependency versions decreased: shrink the policy to the measured counts")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    try:
        allowed = policy((root / POLICY).read_text(encoding="utf-8"))
        history(root, allowed)
        result = subprocess.run(COMMAND, cwd=root, text=True, capture_output=True, check=True)
        actual = counts(result.stdout)
        verify(actual, allowed)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f"DEPENDENCY VERSIONS REFUSED: {error}", file=sys.stderr)
        return 1
    print(f"DEPENDENCY VERSIONS PASS: {len(actual)} duplicated packages; "
          f"{sum(actual.values())} distinct versions; locked all-platform tree")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
