"""Build footprint guard (docs/designs/build-footprint.md, steps 1, 2, 6 and 7).

Static checks over the manifests and tracked files. Nothing here compiles: `cargo metadata`
and `cargo tree` resolve, they never build. `tools/affected.py` runs `check` on every change.

  python tools/build_footprint.py check     fail when a measure is above tools/build-footprint.json
  python tools/build_footprint.py measure   print the current measures as JSON
"""

from __future__ import annotations

import collections
import json
import pathlib
import re
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
RECORD = ROOT / "tools/build-footprint.json"
# Tracked text the stale-target search reads. Task history is a record, never a caller.
SKIPPED = ("tasks/done/",)
TEXT_SUFFIXES = {".md", ".toml", ".yml", ".yaml", ".py", ".ps1", ".sh", ".rs", ".json", ".txt", ""}
# Targets of one crate whose libtest names carry the module path: `<module>::<test>`.
MAIN = "main"


def run(cmd: list[str]) -> str:
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def metadata() -> list[dict]:
    return json.loads(run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"]))["packages"]


def link_targets(packages: list[dict]) -> collections.Counter:
    """What `cargo test --no-run` links: one executable per tested target."""
    count: collections.Counter = collections.Counter()
    for package in packages:
        for target in package["targets"]:
            kinds = set(target["kind"])
            if target["test"] and kinds & {"lib", "proc-macro", "bin", "test", "cdylib", "rlib", "dylib", "staticlib"}:
                count["test" if "test" in kinds else "unit"] += 1
    return count


def integration_targets(packages: list[dict]) -> dict[str, list[str]]:
    return {p["name"]: sorted(t["name"] for t in p["targets"] if "test" in t["kind"])
            for p in packages if any("test" in t["kind"] for t in p["targets"])}


def all_targets(packages: list[dict]) -> dict[str, set[str]]:
    names: dict[str, set[str]] = {}
    for package in packages:
        names[package["name"]] = {t["name"] for t in package["targets"]}
    return names


def tracked_text() -> list[tuple[str, str]]:
    files = run(["git", "ls-files", "-z"]).split("\0")
    out = []
    for name in files:
        if not name or name.startswith(SKIPPED) or pathlib.PurePosixPath(name).suffix not in TEXT_SUFFIXES:
            continue
        try:
            out.append((name, (ROOT / name).read_text(encoding="utf-8")))
        except (OSError, UnicodeDecodeError):
            continue
    return out


# `-p NAME` / `--package NAME` / `--manifest-path crates/NAME/Cargo.toml` inside one command.
PACKAGE_FLAG = re.compile(r"(?:-p|--package)[ =]+([A-Za-z0-9_.-]+)|--manifest-path[ =]+\S*?crates/([A-Za-z0-9_.-]+)/Cargo\.toml")
COMMAND = re.compile(r"cargo(?: \+\S+)? test[^`;\n|&'\")]*|cargo_exact[^`;\n|&'\")]*")
FLAG_FORM = re.compile(r"--test[ =]+([A-Za-z0-9_-]+)")
ARRAY_FORM = re.compile(r"""["']--test["']\s*,\s*["']([A-Za-z0-9_-]+)["']""")
KEY_FORM = re.compile(r"""(?m)^\s*["']?([A-Za-z0-9_]*(?:_test|test_target[A-Za-z0-9_]*))["']?\s*[=:]\s*["']([A-Za-z0-9_-]+)["']""")
TARGET_NAME_COMPARE = re.compile(r"""\[["']target["']\]\s*\[["']name["']\]\s*==\s*["']([A-Za-z0-9_-]+)["']""")
TEST_PROGRAM = re.compile(r"""test_program\(\s*["']([A-Za-z0-9_-]+)["']\s*,\s*["']([A-Za-z0-9_-]+)["']""")
EXPECTED = re.compile(r'(?m)^package = "([^"]+)"\r?\ntarget = "([^"]+)"')
EXACT_LITERAL = re.compile(r'"--exact"\s*,\s*"([A-Za-z0-9_]+)"')


def stale_targets(packages: list[dict], files: list[tuple[str, str]]) -> list[str]:
    """Every place that names a test target that is not one, in all the forms a caller takes."""
    targets = all_targets(packages)
    tests = {p["name"]: {t["name"] for t in p["targets"] if "test" in t["kind"]} for p in packages}
    every_test = set().union(*tests.values())
    one_main = {name for name, found in tests.items() if MAIN in found}
    problems: list[str] = []

    def line(text: str, at: int) -> int:
        return text.count("\n", 0, at) + 1

    for name, text in files:
        for command in COMMAND.finditer(text):
            body = command.group(0)
            named = [a or b for a, b in PACKAGE_FLAG.findall(body)]
            allowed = set().union(*(tests.get(p, set()) for p in named)) if named else every_test
            for flag in FLAG_FORM.finditer(body):
                if flag.group(1) not in allowed:
                    problems.append(f"{name}:{line(text, command.start() + flag.start())}: --test {flag.group(1)} "
                                    f"is no test target{' of ' + ', '.join(named) if named else ''}")
            exact = body.startswith("cargo_exact")
            if (exact or "--exact" in body) and named and all(p in one_main for p in named) \
                    and "--lib" not in body and "--bin" not in body and "--test" in body:
                rest = body.split()[1:] if exact else body.split("--exact", 1)[1].split()
                for token in rest[:1]:
                    if not token.startswith("-") and "::" not in token:
                        problems.append(f"{name}:{line(text, command.start())}: --exact name {token} has no module path")
        for found in ARRAY_FORM.finditer(text):
            if found.group(1) not in every_test:
                problems.append(f"{name}:{line(text, found.start())}: \"--test\", \"{found.group(1)}\" is no test target")
        for found in TEST_PROGRAM.finditer(text):
            package, target = found.groups()
            if package in targets and target not in targets[package]:
                problems.append(f"{name}:{line(text, found.start())}: test_program({package}, {target}) names no target")
        for found in TARGET_NAME_COMPARE.finditer(text):
            if found.group(1) not in every_test and found.group(1) not in set().union(*targets.values()):
                problems.append(f"{name}:{line(text, found.start())}: compares a target name with {found.group(1)}")
        if name.endswith((".toml", ".json")):
            for found in KEY_FORM.finditer(text):
                key, value = found.groups()
                if (key.endswith("_test") or "test_target" in key) and value not in every_test:
                    problems.append(f"{name}:{line(text, found.start())}: {key} = {value} names no test target")
        if name == ".github/checks.toml":
            for found in EXPECTED.finditer(text):
                package, target = found.groups()
                if package in targets and target not in targets[package]:
                    problems.append(f"{name}:{line(text, found.start())}: expected test names {package}/{target}, "
                                    "which is no target")
        if name.endswith(".rs") and "/tests/" in name:
            crate = name.split("crates/", 1)[-1].split("/", 1)[0]
            if crate in one_main:
                for found in EXACT_LITERAL.finditer(text):
                    problems.append(f"{name}:{line(text, found.start())}: --exact {found.group(1)} has no module path; "
                                    "build it with own_test!")
    return problems


DEP_SECTIONS = ("dependencies", "dev-dependencies", "build-dependencies")


def manifest_dependencies(manifest: dict):
    """(section, name, spec) for every dependency, target-specific ones included."""
    for section in DEP_SECTIONS:
        for name, spec in manifest.get(section, {}).items():
            yield section, name, spec
    for table in manifest.get("target", {}).values():
        for section in DEP_SECTIONS:
            for name, spec in table.get(section, {}).items():
                yield section, name, spec


def pinned_feature_violations(root: pathlib.Path = ROOT) -> list[str]:
    """One feature set per dependency: the workspace entry names the union, crates add nothing.

    Every third-party entry of [workspace.dependencies] is used as `x.workspace = true`, with
    exactly one allowance: `test-util` on tokio, in [dev-dependencies] or in a `test-support`
    feature of the crate. No other exception.
    """
    pinned = {name for name, spec in tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
              ["workspace"]["dependencies"].items() if not (isinstance(spec, dict) and "path" in spec)}
    problems = []
    for manifest_path in sorted(root.glob("crates/*/Cargo.toml")):
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        where = manifest_path.relative_to(root).as_posix()
        for section, name, spec in manifest_dependencies(manifest):
            if name not in pinned:
                continue
            if not (isinstance(spec, dict) and spec.get("workspace")):
                problems.append(f"{where}: {name} is pinned in the workspace; write `{name}.workspace = true`")
                continue
            extra = set(spec.get("features", []))
            if name == "tokio" and section == "dev-dependencies":
                extra -= {"test-util"}
            if extra:
                problems.append(f"{where}: {name} adds features {sorted(extra)}; add them to the workspace entry")
            if spec.get("default-features") is not None:
                problems.append(f"{where}: {name} sets default-features beside the workspace entry")
        for feature, members in manifest.get("features", {}).items():
            for member in members:
                crate, _, flag = member.partition("/")
                crate = crate.rstrip("?")
                if crate in pinned and flag and not (crate == "tokio" and flag == "test-util" and feature == "test-support"):
                    problems.append(f"{where}: feature {feature} switches on {member}; only tokio/test-util in test-support is allowed")
    return problems


def measure() -> dict:
    packages = metadata()
    count = link_targets(packages)
    found = {"test_link_targets": sum(count.values()), "integration_executables": count["test"]}
    return found


def check() -> list[str]:
    recorded = json.loads(RECORD.read_text(encoding="utf-8"))
    packages = metadata()
    now = measure()
    failures = []
    for key in ("test_link_targets", "integration_executables"):
        if now[key] > recorded[key]:
            failures.append(f"{key} is {now[key]}, above the recorded {recorded[key]} "
                            "(merge test files into the crate's tests/main.rs, or test = false for a target with no tests)")
        elif now[key] < recorded[key]:
            print(f"build footprint: {key} is {now[key]}, below the recorded {recorded[key]}; lower it in {RECORD.name}")
    failures += stale_targets(packages, tracked_text())
    failures += pinned_feature_violations()
    return failures


def main(argv: list[str]) -> int:
    if len(argv) != 1 or argv[0] not in ("check", "measure"):
        print(__doc__)
        return 2
    if argv[0] == "measure":
        print(json.dumps(measure(), indent=2))
        return 0
    failures = check()
    for failure in failures:
        print("FOOTPRINT: " + failure)
    print("build footprint " + ("FAILED" if failures else "ok"))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
