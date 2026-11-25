"""Check only what a change can break (rules.md 16).

Finds the crates a branch touches since its merge base with the base branch, adds every
workspace crate that depends on one of them (normal, dev or build dependency, transitively),
and runs on that set: cargo fmt --check, clippy -D warnings, the architecture tests, and the
tests. A workspace manifest or external lock change affects every crate; local-only dependency edges select their owners. A change under
connectors/<name>/ affects the crates whose sources name that folder. A change under web/ runs
the web checks. Nothing here names a crate: the map comes from `cargo metadata`.

On the laptop: python tools/build_setup.py -- python tools/affected.py [--base origin/main]
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import runpy
import subprocess
import sys
if __package__:
    from .affected_inputs import Unowned, commands, policy, select
else:
    from affected_inputs import Unowned, commands, policy, select

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUDGET = runpy.run_path(str(pathlib.Path(__file__).with_name("build_budget.py")))
# Check runs build from scratch or from a shared cache, never incrementally (build diet).
os.environ["CARGO_INCREMENTAL"] = "0"


def run(cmd: list[str], **kw) -> str:
    # Decode after capture: text mode would normalize CR/LF in valid Unix Git paths.
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True,
                          **kw).stdout.decode("utf-8")


def changed_files(base: str) -> list[str]:
    merge_base = run(["git", "merge-base", base, "HEAD"]).strip()
    committed = run(["git", "diff", "--name-only", merge_base, "HEAD", "-z"]).split("\0")
    working = run(["git", "diff", "--name-only", "HEAD", "-z"]).split("\0")
    untracked = run(["git", "ls-files", "--others", "--exclude-standard", "-z"]).split("\0")
    return sorted(set(committed + working + untracked) - {""})


def workspace() -> tuple[dict[str, pathlib.Path], dict[str, set[str]]]:
    meta = json.loads(run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"]))
    dirs = {p["name"]: pathlib.Path(p["manifest_path"]).parent.resolve() for p in meta["packages"]}
    dependents: dict[str, set[str]] = {name: set() for name in dirs}
    for package in meta["packages"]:
        for dep in package["dependencies"]:
            if dep["name"] in dirs and dep.get("path"):
                dependents[dep["name"]].add(package["name"])
    return dirs, dependents


def touched_crates(files: list[str], dirs: dict[str, pathlib.Path]) -> tuple[set[str], bool]:
    selection = select(files, ROOT, dirs, policy(ROOT))
    return selection.crates, selection.web


def with_dependents(crates: set[str], dependents: dict[str, set[str]]) -> set[str]:
    out, todo = set(crates), list(crates)
    while todo:
        for user in dependents.get(todo.pop(), ()):
            if user not in out:
                out.add(user)
                todo.append(user)
    return out


def step(title: str, cmd: list[str]) -> bool:
    print(f"== {title}: {' '.join(cmd) if len(cmd) < 12 else ' '.join(cmd[:11]) + ' ...'}", flush=True)
    ok = subprocess.run(cmd, cwd=ROOT).returncode == 0
    print(f"== {title}: {'ok' if ok else 'FAILED'}", flush=True)
    return ok


def format_workspace(dirs: dict[str, pathlib.Path]) -> bool:
    """Check every selected package, one invocation at a time.

    cargo fmt --all expands every target into one rustfmt command line, which
    exceeds Windows' argument limit in this workspace. All affected packages keep
    the original formatter options; unaffected packages are outside this pass.
    """
    results = [step(f"fmt {crate}", ["cargo", "fmt", "-p", crate, "--check"])
               for crate in sorted(dirs)]
    return bool(results) and all(results)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--list", action="store_true", help="print the affected crates and stop")
    args = parser.parse_args()
    unmerged = run(["git", "diff", "--name-only", "--diff-filter=U"]).split()
    if unmerged:
        print("AFFECTED RUN REFUSED: unfinished merge in " + ", ".join(unmerged))
        return 2
    files = changed_files(args.base)
    dirs, dependents = workspace()
    try:
        rules = policy(ROOT)
        lock_base = run(["git", "merge-base", args.base, "HEAD"]).strip()
        selection = select(files, ROOT, dirs, rules, lock_base)
        additional = {check: commands(rules["check"][check]) for check in selection.checks}
    except (Unowned, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"AFFECTED RUN REFUSED: {error}")
        return 2
    touched, web = selection.crates, selection.web
    affected = sorted(with_dependents(touched, dependents))
    print(f"changed files: {len(files)}; touched crates: {len(touched)}; affected: {len(affected)}")
    print("affected: " + (", ".join(affected) or "none"))
    print("additional checks: " + (", ".join(sorted(selection.checks)) or "none"))
    if args.list:
        return 0
    # Low disk: the target folder goes before the build starts (tools/build-budget.toml).
    BUDGET["clean_if_low"]()
    packages = [arg for crate in affected for arg in ("-p", crate)]
    results = []
    if affected:
        results.append(format_workspace({crate: dirs[crate] for crate in affected}))
    if packages:
        results.append(step("clippy", ["cargo", "clippy", "--locked", "--all-targets", *packages,
                                       "--", "-D", "warnings"]))
    if affected:
        results.append(step("architecture", ["cargo", "test", "--locked", "-p", "kyubi-connectors",
                                             "--test", "architecture"]))
    if packages:
        results.append(step("tests", ["cargo", "test", "--locked", "--no-fail-fast", *packages]))
    if web:
        results.append(step("web", [sys.executable, "tools/checks.py", "web"]))
    for check in sorted(selection.checks):
        for command in additional[check]:
            results.append(step(check, [sys.executable if arg == "{python}" else arg
                                        for arg in command]))
    if not results:
        print("No executable checks: classified inputs change no executable behavior.")
    passed = all(results)
    print(f"AFFECTED RUN {'PASSED' if passed else 'FAILED'}: base {args.base}, "
          f"{len(affected)} crates, head {run(['git', 'rev-parse', '--short', 'HEAD']).strip()}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
