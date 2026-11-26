"""Check only what a change can break (rules.md 16).

Finds the crates a branch touches since its merge base with the base branch, adds every
workspace crate that depends on one of them (normal, dev or build dependency, transitively),
and runs on that set: cargo fmt --check, clippy -D warnings, the architecture tests, and the
tests (with `cargo nextest run` and then the doctests when nextest is installed, else
`cargo test`). A change to the workspace manifest or lock file affects every crate. A change under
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

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUDGET = runpy.run_path(str(pathlib.Path(__file__).with_name("build_budget.py")))
# Check runs build from scratch or from a shared cache, never incrementally (build diet).
os.environ["CARGO_INCREMENTAL"] = "0"


def run(cmd: list[str], **kw) -> str:
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True, **kw).stdout


def changed_files(base: str) -> list[str]:
    merge_base = run(["git", "merge-base", base, "HEAD"]).strip()
    committed = run(["git", "diff", "--name-only", merge_base, "HEAD"]).split()
    working = run(["git", "diff", "--name-only", "HEAD"]).split()
    untracked = run(["git", "ls-files", "--others", "--exclude-standard"]).split()
    return sorted(set(committed + working + untracked))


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
    crates: set[str] = set()
    web = False
    everything = False
    for name in files:
        path = (ROOT / name).resolve()
        parts = pathlib.Path(name).parts
        if name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml") or parts[:1] == (".cargo",):
            # Every crate is affected, but keep looking: a web change still needs the web checks.
            everything = True
            continue
        if parts[:1] == ("web",):
            web = True
        owner = [c for c, d in dirs.items() if d in path.parents or d == path]
        if owner:
            crates.add(max(owner, key=lambda c: len(dirs[c].parts)))
        elif parts[:1] == ("connectors",) and len(parts) > 1:
            needle = f"connectors/{parts[1]}"
            for crate, folder in dirs.items():
                if any(needle in f.read_text(encoding="utf-8", errors="ignore")
                       for f in folder.rglob("*.rs")):
                    crates.add(crate)
    return (set(dirs) if everything else crates), web


def with_dependents(crates: set[str], dependents: dict[str, set[str]]) -> set[str]:
    out, todo = set(crates), list(crates)
    while todo:
        for user in dependents.get(todo.pop(), ()):
            if user not in out:
                out.add(user)
                todo.append(user)
    return out


def nextest() -> bool:
    """Whether `cargo nextest` is installed; without it the tests run with `cargo test`."""
    try:
        return subprocess.run(["cargo", "nextest", "--version"], cwd=ROOT,
                              capture_output=True).returncode == 0
    except OSError:
        return False


def step(title: str, cmd: list[str]) -> bool:
    print(f"== {title}: {' '.join(cmd) if len(cmd) < 12 else ' '.join(cmd[:11]) + ' ...'}", flush=True)
    ok = subprocess.run(cmd, cwd=ROOT).returncode == 0
    print(f"== {title}: {'ok' if ok else 'FAILED'}", flush=True)
    return ok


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
    touched, web = touched_crates(files, dirs)
    affected = sorted(with_dependents(touched, dependents))
    print(f"changed files: {len(files)}; touched crates: {len(touched)}; affected: {len(affected)}")
    print("affected: " + (", ".join(affected) or "none"))
    if args.list:
        return 0
    # Low disk: make room for this debug build, keeping the cache (tools/build-budget.toml).
    BUDGET["clean_if_low"](profile="debug")
    packages = [arg for crate in affected for arg in ("-p", crate)]
    results = []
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
    if any(f.startswith(("tools/seed_ontology/", "ontology/")) or
           f == "context/dictionary/ont-001.toml" for f in files):
        results.append(step("seed ontology", [sys.executable, "tools/seed_ontology/check.py"]))
    if packages:
        results.append(step("clippy", ["cargo", "clippy", "--locked", "--all-targets", *packages,
                                       "--", "-D", "warnings"]))
    results.append(step("architecture", ["cargo", "test", "--locked", "-p", "kyubi-connectors",
                                         "--test", "architecture"]))
    if packages:
        if nextest():
            # Test programs side by side, each test in its own process; nextest does not run
            # doctests, so they run here as before.
            results.append(step("tests", ["cargo", "nextest", "run", "--locked", "--no-fail-fast",
                                          *packages]))
            results.append(step("doctests", ["cargo", "test", "--locked", "--doc", *packages]))
        else:
            results.append(step("tests", ["cargo", "test", "--locked", "--no-fail-fast",
                                          *packages]))
    if web:
        results.append(step("web", [sys.executable, "tools/checks.py", "web"]))
    passed = all(results)
    print(f"AFFECTED RUN {'PASSED' if passed else 'FAILED'}: base {args.base}, "
          f"{len(affected)} crates, head {run(['git', 'rev-parse', '--short', 'HEAD']).strip()}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
