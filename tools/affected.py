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
import shutil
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
    dirs, dependents, _ = workspace_packages()
    return dirs, dependents


def workspace_packages() -> tuple[dict[str, pathlib.Path], dict[str, set[str]], dict[str, str]]:
    meta = json.loads(run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"]))
    dirs = {p["name"]: pathlib.Path(p["manifest_path"]).parent.resolve() for p in meta["packages"]}
    versions = {p["name"]: p.get("version", "") for p in meta["packages"]}
    dependents: dict[str, set[str]] = {name: set() for name in dirs}
    for package in meta["packages"]:
        for dep in package["dependencies"]:
            if dep["name"] in dirs and dep.get("path"):
                dependents[dep["name"]].add(package["name"])
    return dirs, dependents, versions


# The library search variable Cargo sets when it runs a test program, per platform.
LIBRARY_PATH = {"win32": "PATH", "darwin": "DYLD_FALLBACK_LIBRARY_PATH"}


def test_programs(affected: set[str], dirs: dict[str, pathlib.Path],
                  also: frozenset = frozenset()) -> list[dict] | None:
    """Build every workspace test program once, with one feature set (hole 59), and return the
    affected packages' programs. A build per subset of packages resolves different features for
    the shared crates, and each feature set is another copy of every program in the target.
    `also` adds single programs, (package, target), outside the affected packages."""
    owner = {path: name for name, path in dirs.items()}
    build = subprocess.run(["cargo", "test", "--locked", "--workspace", "--no-run",
                            "--message-format=json-render-diagnostics"],
                           cwd=ROOT, stdout=subprocess.PIPE, text=True)
    programs = []
    for line in build.stdout.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") != "compiler-artifact" or not message.get("executable"):
            continue
        if not message.get("profile", {}).get("test"):
            continue  # a binary built for tests to start (CARGO_BIN_EXE_*), not a test program
        package = owner.get(pathlib.Path(message["manifest_path"]).parent.resolve())
        if package in affected or (package, message["target"]["name"]) in also:
            programs.append({"package": package, "path": message["executable"],
                             "target": message["target"]["name"],
                             "kind": message["target"]["kind"][0]})
    if build.returncode != 0:
        return None
    return sorted(programs, key=lambda p: (p["package"], p["kind"] != "lib", p["target"]))


def run_programs(programs: list[dict], dirs: dict[str, pathlib.Path], versions: dict[str, str]) -> bool:
    """Run each test program as `cargo test` would: from its package folder, with the variables
    Cargo gives a test at run time, every program even after a failure (--no-fail-fast)."""
    cargo = shutil.which("cargo") or "cargo"
    failed = []
    for program in programs:
        package = program["package"]
        env = dict(os.environ, CARGO=cargo, CARGO_PKG_NAME=package,
                   CARGO_PKG_VERSION=versions.get(package, ""),
                   CARGO_MANIFEST_DIR=str(dirs[package]),
                   CARGO_MANIFEST_PATH=str(dirs[package] / "Cargo.toml"),
                   CARGO_CRATE_NAME=program["target"].replace("-", "_"),
                   CARGO_PRIMARY_PACKAGE="1")
        library = LIBRARY_PATH.get(sys.platform, "LD_LIBRARY_PATH")
        deps = str(pathlib.Path(program["path"]).parent)
        env[library] = os.pathsep.join(filter(None, [deps, os.environ.get(library, "")]))
        print(f"     Running {program['path']} ({package})", flush=True)
        if subprocess.run([program["path"]], cwd=dirs[package], env=env).returncode != 0:
            failed.append(f"{package} {program['kind']} {program['target']}")
    for name in failed:
        print(f"== tests: FAILED in {name}", flush=True)
    return not failed


def tests_step(affected: set[str], dirs: dict[str, pathlib.Path], versions: dict[str, str],
               also: frozenset = frozenset()) -> bool:
    title = "tests"
    print(f"== {title}: one workspace build, {len(affected)} packages' test programs run", flush=True)
    try:
        with phase(title):
            programs = test_programs(affected, dirs, also)
            if programs is None:
                print(f"== {title}: FAILED (build)", flush=True)
                return False
            ok = run_programs(programs, dirs, versions)
            # Doc tests: the same workspace feature set, so no second copy of any library.
            ok = subprocess.run(["cargo", "test", "--locked", "--workspace", "--doc"],
                                cwd=ROOT).returncode == 0 and ok
    except (OSError, ValueError, KeyError) as error:
        print(f"== {title}: REFUSED: {error}", flush=True)
        return False
    print(f"== {title}: {'ok' if ok else 'FAILED'}", flush=True)
    return ok


def budget_step() -> bool:
    """After the run: trim this target to tools/build-budget.toml and enforce max_target_gb."""
    title = "build budget"
    target = BUDGET["target_dir"]()
    trim = subprocess.run([sys.executable, str(ROOT / "tools/trim_target.py"), "--target", str(target)],
                          cwd=ROOT)
    broken = BUDGET["check"]("test", None, target)
    for line in broken:
        print(f"BUILD BUDGET EXCEEDED: {line}", flush=True)
    ok = not broken
    print(f"== {title}: {'ok' if ok else 'FAILED'}"
          + ("" if trim.returncode == 0 else " (trim refused; see above)"), flush=True)
    return ok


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
    dirs, dependents, versions = workspace_packages()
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
    # A build never starts below the machine's floor: something else (a plant) shares the disk.
    short = BUDGET["room_short"](profile="debug")
    if short:
        print(f"AFFECTED RUN REFUSED: {short}")
        return 3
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
    if packages:
        # The whole workspace, one feature set: unchanged crates are fresh and replay their
        # cached result, so the work is the affected set without a second copy of each crate.
        results.append(step("clippy", ["cargo", "clippy", "--locked", "--workspace", "--all-targets",
                                       "--", "-D", "warnings"]))
    if packages:
        # The architecture tests are in kyubi-connectors' test programs, built with the rest.
        results.append(tests_step(set(affected), dirs, versions,
                                  frozenset({("kyubi-connectors", "architecture")})))
    else:
        results.append(step("architecture", ["cargo", "test", "--locked", "--workspace",
                                             "--test", "architecture"]))
    for check in sorted(selected.checks):
        command = [sys.executable if arg == "{python}" else arg
                   for arg in policy["checks"][check]["command"]]
        results.append(step(check, command))
    if web:
        results.append(step("web", [sys.executable, "tools/checks.py", "web"]))
    if packages:
        results.append(budget_step())
    passed = all(results)
    print(f"AFFECTED RUN {'PASSED' if passed else 'FAILED'}: base {args.base}, "
          f"{len(affected)} crates, head {run(['git', 'rev-parse', '--short', 'HEAD']).strip()}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
