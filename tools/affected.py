"""Check only what a change can break (rules.md 16).

Finds the crates a branch touches since its merge base with the base branch, adds every
workspace crate that depends on one of them (normal, dev or build dependency, transitively),
and runs on that set: cargo fmt --check, clippy -D warnings, the architecture tests, and the
tests. A change to the workspace manifest or lock file affects every crate. A change under
connectors/<name>/ affects the crates whose sources name that folder. A change under web/ runs
the web checks. External inputs have reviewed owners/checks in .github/affected.toml;
unclassified files refuse the gate. Crate dependencies come from `cargo metadata`.

On a build machine: python tools/build_setup.py -- python tools/affected.py [--base origin/main]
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
    from .affected_inputs import SelectionError, load, select
    from .test_resources import phase
else:
    from affected_inputs import SelectionError, load, select
    from test_resources import phase

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUDGET = runpy.run_path(str(pathlib.Path(__file__).with_name("build_budget.py")))
# Check runs build from scratch or from a shared cache, never incrementally (build diet).
os.environ["CARGO_INCREMENTAL"] = "0"


def run(cmd: list[str], **kw) -> str:
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True, **kw).stdout


def changed_files(base: str) -> list[str]:
    merge_base = run(["git", "merge-base", base, "HEAD"]).strip()
    committed = run(["git", "diff", "--no-renames", "--name-only", "-z", merge_base, "HEAD"]).split("\0")
    working = run(["git", "diff", "--no-renames", "--name-only", "-z", "HEAD"]).split("\0")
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


def selection(files: list[str], dirs: dict[str, pathlib.Path]):
    policy = load(ROOT / ".github/affected.toml", set(dirs))
    return select(files, dirs, ROOT, policy), policy


def touched_crates(files: list[str], dirs: dict[str, pathlib.Path]) -> tuple[set[str], bool]:
    # Preserve the existing selection API for callers; the driver also runs external checks.
    selected, _ = selection(files, dirs)
    return selected.crates, selected.web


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
    try:
        with phase(title):
            ok = subprocess.run(cmd, cwd=ROOT).returncode == 0
    except (OSError, ValueError, KeyError) as error:
        print(f"== {title}: REFUSED: {error}", flush=True)
        return False
    print(f"== {title}: {'ok' if ok else 'FAILED'}", flush=True)
    return ok


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--list", action="store_true", help="print affected crates and checks, without building")
    parser.add_argument("--path", action="append", help="preview an input with --list; repeat for more paths")
    args = parser.parse_args()
    if args.path and not args.list:
        parser.error("--path is only for --list previews; gates always use the actual diff")
    unmerged = run(["git", "diff", "--name-only", "--diff-filter=U", "-z"]).split("\0")
    unmerged = [name for name in unmerged if name]
    if unmerged:
        print("AFFECTED RUN REFUSED: unfinished merge in " + ", ".join(unmerged))
        return 2
    files = args.path if args.path else changed_files(args.base)
    dirs, dependents = workspace()
    try:
        selected, policy = selection(files, dirs)
    except (SelectionError, OSError, ValueError, TypeError, KeyError) as error:
        print(f"AFFECTED RUN REFUSED: {error}")
        return 2
    touched, web = selected.crates, selected.web
    affected = sorted(with_dependents(touched, dependents))
    print(f"changed files: {len(files)}; touched crates: {len(touched)}; affected: {len(affected)}")
    print("affected: " + (", ".join(affected) or "none"))
    print("external checks: " + (", ".join(sorted(selected.checks)) or "none"))
    print("web checks: " + ("yes" if web else "no"))
    if args.list:
        return 0
    # Low disk: make room for this debug build, keeping the cache (tools/build-budget.toml).
    BUDGET["clean_if_low"](profile="debug")
    packages = [arg for crate in affected for arg in ("-p", crate)]
    results = []
    # Manifests and tracked files only: the test link targets stay under the recorded number
    # and no caller names a test target that is not one (docs/designs/build-footprint.md).
    # Dependency changes also resolve the tree: built duplicate versions and compiled crypto stacks.
    resolve = any(name in ("Cargo.toml", "Cargo.lock") or name.endswith("/Cargo.toml")
                  or name.startswith("tools/build_footprint") for name in files)
    results.append(step("footprint", [sys.executable, "tools/build_footprint.py", "check",
                                      *(["--resolved"] if resolve else [])]))
    if sys.platform == "win32":
        # cargo fmt passes every target's absolute path to rustfmt. Checking the full workspace
        # in one invocation can exceed Windows' process command-line length.
        names = sorted(dirs)
        batch_size = 16
        for start in range(0, len(names), batch_size):
            fmt_packages = [flag for name in names[start:start + batch_size] for flag in ("-p", name)]
            results.append(step("fmt", ["cargo", "fmt", *fmt_packages, "--check"]))
    else:
        results.append(step("fmt", ["cargo", "fmt", "--all", "--check"]))
    if packages:
        results.append(step("clippy", ["cargo", "clippy", "--locked", "--all-targets", *packages,
                                       "--", "-D", "warnings"]))
    results.append(step("architecture", ["cargo", "test", "--locked", "-p", "kyubi-connectors",
                                         "--test", "main", "architecture::"]))
    if packages:
        results.append(step("tests", ["cargo", "test", "--locked", "--no-fail-fast", *packages]))
    for check in sorted(selected.checks):
        command = [sys.executable if arg == "{python}" else arg
                   for arg in policy["checks"][check]["command"]]
        results.append(step(check, command))
    if web:
        results.append(step("web", [sys.executable, "tools/checks.py", "web"]))
    passed = all(results)
    print(f"AFFECTED RUN {'PASSED' if passed else 'FAILED'}: base {args.base}, "
          f"{len(affected)} crates, head {run(['git', 'rev-parse', '--short', 'HEAD']).strip()}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
