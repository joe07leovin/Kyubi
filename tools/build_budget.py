"""Build budgets: make room for the next build while keeping the cache, and check size and time.

Settings: tools/build-budget.toml. Used by tools/affected.py, tools/build_setup.py and CI.

  python tools/build_budget.py clean --profile release [--dry-run]   # make room, keep the cache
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
# The environment variable a machine sets to keep more of its disk free than floor_gb.
FLOOR_ENV = "KYUBI_BUILD_FLOOR_GB"


NUMBERS = ("reserve_gb", "warm_build_gb", "cold_build_gb", "max_target_gb",
           "max_merge_minutes", "max_release_minutes")
# Folders in a target that hold no build a later run needs (cargo makes them again).
LOOSE = ("doc", "tmp", "package", "cargo-timings", "nextest")


def settings(path: pathlib.Path = SETTINGS_FILE, env: dict | None = None) -> dict:
    values = tomllib.loads(path.read_text(encoding="utf-8"))
    for key in NUMBERS:
        if not isinstance(values.get(key), (int, float)) or values[key] < 0:
            raise ValueError(f"{path.name}: {key} must be a number >= 0")
    # A machine that runs something else (a plant) keeps more free: FLOOR_ENV overrides floor_gb.
    env = os.environ if env is None else env
    if env.get(FLOOR_ENV):
        try:
            values["floor_gb"] = float(env[FLOOR_ENV])
        except ValueError:
            raise ValueError(f"{FLOOR_ENV} must be a number of GB") from None
    floor = values.get("floor_gb", 0)
    if not isinstance(floor, (int, float)) or isinstance(floor, bool) or floor < 0:
        raise ValueError(f"{path.name}: floor_gb must be a number >= 0")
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


def profile_of(command: list[str]) -> str:
    """The cargo profile folder a command builds into: release, a named profile, or debug."""
    for i, arg in enumerate(command):
        if arg in ("--release", "-r"):
            return "release"
        if arg == "--profile" and i + 1 < len(command):
            return {"dev": "debug", "test": "debug", "bench": "release"}.get(command[i + 1], command[i + 1])
        if arg.startswith("--profile="):
            name = arg.split("=", 1)[1]
            return {"dev": "debug", "test": "debug", "bench": "release"}.get(name, name)
    return "debug"


def _is_profile(folder: pathlib.Path) -> bool:
    return (folder / ".fingerprint").is_dir() or (folder / ".cargo-lock").exists() or (folder / "deps").is_dir()


def _lock_held(lock: pathlib.Path) -> bool:
    """True when a running cargo holds this lock file (cargo locks it for the whole build)."""
    try:
        handle = open(lock, "a+b")
    except OSError:
        return True
    try:
        if os.name == "nt":
            import msvcrt
            try:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            except OSError:
                return True
        else:
            import fcntl
            try:
                fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)
            except OSError:
                return True
        return False
    finally:
        handle.close()


def _held_locks(target: pathlib.Path) -> list[pathlib.Path]:
    held = []
    for lock in target.glob("**/.cargo-lock"):
        if lock.parent.parent == target or lock.parent.parent.parent == target:
            if _lock_held(lock):
                held.append(lock)
    return held


def _candidates(target: pathlib.Path, profile: str) -> list[tuple[pathlib.Path, str]]:
    """What may go, stalest first: never the profile about to build until nothing else is left."""
    host = [p for p in sorted(target.iterdir()) if p.is_dir() and _is_profile(p)]
    triples = [p for p in sorted(target.iterdir())
               if p.is_dir() and not _is_profile(p) and any(_is_profile(q) for q in p.iterdir() if q.is_dir())]
    other = [p for p in host if p.name != profile]
    using = [p for p in host if p.name == profile]
    order = []
    order += [(p / "incremental", f"incremental cache of the {p.name} profile, not building now")
              for p in other if (p / "incremental").is_dir()]
    order += [(p, f"the {p.name} profile, not building now") for p in other]
    order += [(p, f"builds for another target ({p.name})") for p in triples]
    order += [(target / name, "files cargo makes again") for name in LOOSE if (target / name).is_dir()]
    order += [(p / "incremental", f"incremental cache of the {p.name} profile") for p in using
              if (p / "incremental").is_dir()]
    order += [(p, f"the {p.name} profile itself: the disk cannot hold its build otherwise") for p in using]
    return order


def clean_if_low(target: pathlib.Path | None = None, values: dict | None = None,
                 log=print, profile: str = "debug", dry_run: bool = False,
                 free=None) -> bool:
    """Make room for the next build of `profile`, keeping as much of the cache as fits.

    The room a build needs is floor_gb and reserve_gb plus warm_build_gb when its profile is
    already built, or cold_build_gb when it is not (tools/build-budget.toml). Only when free disk is below that,
    stale parts go first (other profiles' incremental caches, other profiles, other targets,
    loose files), then the building profile's incremental cache, and the building profile itself
    last. Nothing is removed while a cargo build holds the target's lock. Returns True if anything
    was (or, in a dry run, would be) removed.
    """
    target = target_dir() if target is None else target
    values = settings() if values is None else values
    free = free_bytes if free is None else free
    if not target.is_dir():
        return False
    if target.name != "target" and not (target / "CACHEDIR.TAG").is_file():
        log(f"build budget: {target} does not look like a cargo target folder; not cleaned")
        return False
    built = (target / profile).is_dir()
    need = (values.get("floor_gb", 0) + values["reserve_gb"]
            + (values["warm_build_gb"] if built else values["cold_build_gb"])) * GB
    have = free(target)
    if have >= need:
        log(f"build budget: {have / GB:.1f} GB free, the {profile} build needs {need / GB:.1f} GB; "
            f"cache kept")
        return False
    held = _held_locks(target)
    if held:
        log(f"build budget: {have / GB:.1f} GB free < {need / GB:.1f} GB needed, but a cargo build "
            f"is running ({held[0]} is locked); nothing removed")
        return False
    removed = False
    verb = "would remove" if dry_run else "removed"
    for path, why in _candidates(target, profile):
        if have >= need:
            break
        if not path.exists():
            continue
        bytes_ = size_bytes(path)
        if not dry_run:
            shutil.rmtree(path, ignore_errors=True)
        have += bytes_
        removed = True
        log(f"build budget: {verb} {path} ({bytes_ / GB:.1f} GB): {why}")
    if have < need:
        log(f"build budget: {have / GB:.1f} GB free after cleaning, {need / GB:.1f} GB needed for the "
            f"{profile} build; the build may run out of disk")
    else:
        log(f"build budget: {have / GB:.1f} GB free for the {profile} build "
            f"(needs {need / GB:.1f} GB, tools/build-budget.toml)")
    return removed


def room_short(target: pathlib.Path | None = None, values: dict | None = None,
               profile: str = "debug", free=None) -> str | None:
    """Why a build must not start, or None: free disk below floor_gb plus the room the build
    needs (reserve_gb and warm_build_gb or cold_build_gb). Checked after clean_if_low."""
    target = target_dir() if target is None else target
    values = settings() if values is None else values
    free = free_bytes if free is None else free
    built = (target / profile).is_dir()
    need = (values.get("floor_gb", 0) + values["reserve_gb"]
            + (values["warm_build_gb"] if built else values["cold_build_gb"])) * GB
    have = free(target)
    if have >= need:
        return None
    return (f"{have / GB:.1f} GB free, a {profile} build here needs {need / GB:.1f} GB "
            f"(floor_gb {values.get('floor_gb', 0)} kept for the rest of this machine; "
            f"tools/build-budget.toml, {FLOOR_ENV})")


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
    cleaned = sub.add_parser("clean")
    cleaned.add_argument("--profile", default="debug")
    cleaned.add_argument("--dry-run", action="store_true")
    checked = sub.add_parser("check")
    checked.add_argument("--kind", choices=["merge", "release", "test"], required=True)
    checked.add_argument("--minutes", type=float)
    args = parser.parse_args(argv)
    if args.command == "clean":
        clean_if_low(profile=args.profile, dry_run=args.dry_run)
        return 0
    broken = check(args.kind, args.minutes)
    for line in broken:
        print("BUILD BUDGET EXCEEDED: " + line)
    if not broken:
        print("build budget: within tools/build-budget.toml")
    return 1 if broken else 0


if __name__ == "__main__":
    sys.exit(main())
