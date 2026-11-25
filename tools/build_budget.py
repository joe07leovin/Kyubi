"""Build budgets: clean the target folder when the disk runs low, and check size and time.

Settings: tools/build-budget.toml. Used by tools/affected.py, tools/build_setup.py and CI.

  python tools/build_budget.py clean                 # clean target if free disk < min_free_gb
  python tools/build_budget.py check --kind merge --minutes 27.5
"""
from __future__ import annotations

import argparse
import os
import pathlib
import shutil
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SETTINGS_FILE = pathlib.Path(__file__).with_name("build-budget.toml")
GB = 1024 ** 3


def settings(path: pathlib.Path = SETTINGS_FILE) -> dict:
    values = tomllib.loads(path.read_text(encoding="utf-8"))
    for key in ("min_free_gb", "max_target_gb", "max_merge_minutes", "max_release_minutes"):
        if not isinstance(values.get(key), (int, float)) or values[key] < 0:
            raise ValueError(f"{path.name}: {key} must be a number >= 0")
    return values


def target_dir(env: dict | None = None) -> pathlib.Path:
    env = os.environ if env is None else env
    configured = env.get("CARGO_TARGET_DIR")
    return pathlib.Path(configured).resolve() if configured else ROOT / "target"


def size_bytes(path: pathlib.Path) -> int:
    total = 0
    for folder, _, files in os.walk(path, followlinks=False):
        for name in files:
            try:
                total += os.lstat(os.path.join(folder, name)).st_size
            except OSError:
                pass
    return total


def free_bytes(path: pathlib.Path) -> int:
    probe = path
    while not probe.exists() and probe != probe.parent:
        probe = probe.parent
    return shutil.disk_usage(probe).free


def clean_if_low(target: pathlib.Path | None = None, values: dict | None = None,
                 log=print) -> bool:
    """Remove the target folder when free disk is below min_free_gb. Returns True if cleaned."""
    target = target_dir() if target is None else target
    values = settings() if values is None else values
    if not target.is_dir():
        return False
    free = free_bytes(target)
    limit = values["min_free_gb"] * GB
    if free >= limit:
        return False
    if target.name != "target" and not (target / "CACHEDIR.TAG").is_file():
        log(f"build budget: free disk {free / GB:.1f} GB < {values['min_free_gb']} GB, "
            f"but {target} does not look like a cargo target folder; not cleaned")
        return False
    held = size_bytes(target)
    shutil.rmtree(target, ignore_errors=True)
    log(f"build budget: free disk {free / GB:.1f} GB < {values['min_free_gb']} GB "
        f"(tools/build-budget.toml min_free_gb); cleaned {target} ({held / GB:.1f} GB)")
    return True


def check(kind: str, minutes: float | None, target: pathlib.Path | None = None,
          values: dict | None = None) -> list[str]:
    """The budgets a build broke, in plain words; empty when within budget."""
    target = target_dir() if target is None else target
    values = settings() if values is None else values
    broken = []
    size = size_bytes(target) / GB if target.is_dir() else 0.0
    if kind in ("merge", "test") and size > values["max_target_gb"]:
        broken.append(f"target folder {size:.1f} GB > max_target_gb {values['max_target_gb']}")
    limit = {"merge": values["max_merge_minutes"], "release": values["max_release_minutes"]}.get(kind)
    if minutes is not None and limit is not None and minutes > limit:
        broken.append(f"{kind} took {minutes:.1f} min > max_{kind}_minutes {limit}")
    return broken


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("clean")
    checked = sub.add_parser("check")
    checked.add_argument("--kind", choices=["merge", "release", "test"], required=True)
    checked.add_argument("--minutes", type=float)
    args = parser.parse_args(argv)
    if args.command == "clean":
        clean_if_low()
        return 0
    broken = check(args.kind, args.minutes)
    for line in broken:
        print("BUILD BUDGET EXCEEDED: " + line)
    if not broken:
        print("build budget: within tools/build-budget.toml")
    return 1 if broken else 0


if __name__ == "__main__":
    sys.exit(main())
