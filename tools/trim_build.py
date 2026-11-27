"""Build-output cleanup behind the existing Cargo-compatible profile leases.

The original trim policy removes stale workspace artifacts and preserves registry
outputs. The idle cache policy trims recorded LRU deps while preserving all other
output. Each policy keeps its own declared budgets and fails when they cannot be met.
"""
from contextlib import ExitStack, contextmanager
import json
from pathlib import Path
import re
import runpy
import shutil
import stat
import subprocess
import tomllib
import time

ROOT = Path(__file__).resolve().parents[1]
STORAGE = runpy.run_path(str(ROOT / "tools/smoke/storage.py"))
POLICY = tomllib.loads((ROOT / "tools/smoke/settings.toml").read_text())


def size(path):
    if path.is_file():
        return path.stat().st_size
    return sum(info.st_size for _, directory, info in STORAGE["inventory"](path) if not directory)


def bounded_inventory(target, entry_limit=None):
    snapshot = []
    for entry in STORAGE["inventory"](target):
        if entry_limit is not None and len(snapshot) >= entry_limit:
            raise RuntimeError("Build cache inventory exceeds its configured entry budget")
        snapshot.append(entry)
    return snapshot


@contextmanager
def locked_snapshot(target, entry_limit=None):
    """One trim owner and Cargo's existing profile locks, held through removal."""
    if STORAGE["linked"](target):
        raise ValueError("cleanup refuses linked target")
    with ExitStack() as locks:
        locks.enter_context(STORAGE["lease"](target / ".kyubi-trim-lock"))
        snapshot = bounded_inventory(target, entry_limit)
        profiles = {target / "debug", target / "release"}
        profiles.update(p.parent for p, _, _ in snapshot if p.name in (".cargo-lock", ".fingerprint"))
        for profile in sorted(profiles):
            if profile.is_dir():
                locks.enter_context(STORAGE["lease"](profile / ".cargo-lock"))
        yield snapshot, profiles


def trim_cache(target, limit, keep, entry_limit, cargo_busy, dry_run=False):
    """Recorded least-recently-used deps only; all other Cargo output stays intact."""
    if any(type(n) is not int or n <= 0 for n in (limit, keep, entry_limit)) or keep >= limit:
        raise ValueError("Cache bytes and entry budget must be positive; keep must be below cap")

    def idle():
        if cargo_busy():
            raise RuntimeError("Cargo is running; build cache was not trimmed further")

    idle()  # Even another lane's build makes this command refuse.
    target = STORAGE["native_path"](target)
    if not target.exists():
        return {"before": 0, "after": 0, "removed": 0, "dry_run": dry_run}
    with locked_snapshot(target, entry_limit) as (snapshot, profiles):
        idle()
        before = sum(info.st_size for _, directory, info in snapshot if not directory)
        candidates = []
        for path, directory, info in snapshot:
            if (directory or not stat.S_ISREG(info.st_mode)
                    or path.name in (".cargo-lock", ".kyubi-trim-lock")):
                continue
            if any(parent.name == "deps" and parent.parent in profiles for parent in path.parents):
                # Windows DirEntry omits file IDs; capture full identity under the leases.
                recorded = path.stat(follow_symlinks=False)
                if (not stat.S_ISREG(recorded.st_mode)
                        or (recorded.st_size, recorded.st_mtime_ns) != (info.st_size, info.st_mtime_ns)):
                    raise RuntimeError("Build artifact changed during inventory; nothing removed")
                candidates.append((max(info.st_atime_ns, info.st_mtime_ns), str(path), recorded))
        if before <= limit:
            return {"before": before, "after": before, "removed": 0, "dry_run": dry_run}
        if before - sum(info.st_size for _, _, info in candidates) > keep:
            raise RuntimeError("Protected build output exceeds keep budget; nothing removed")
        current = before
        for _, name, recorded in sorted(candidates):
            if current <= keep:
                break
            idle()
            path = Path(name)
            # The inventory refuses links; recheck containment and identity before unlink.
            if (STORAGE["linked"](path) or not path.resolve().is_relative_to(target.resolve())
                    or any(STORAGE["linked"](parent) for parent in path.parents
                           if parent != target and parent.is_relative_to(target))):
                raise ValueError("cleanup refuses changed or linked artifact")
            now = path.stat()
            if (now.st_dev, now.st_ino, now.st_size, now.st_mtime_ns) != (
                    recorded.st_dev, recorded.st_ino, recorded.st_size, recorded.st_mtime_ns):
                raise RuntimeError("Build artifact changed during trim; nothing more removed")
            if not dry_run:
                path.unlink()
            current -= recorded.st_size
        after = current if dry_run else sum(info.st_size for _, directory, info
                                           in bounded_inventory(target, entry_limit) if not directory)
        if after > keep:
            raise RuntimeError("Build cache still exceeds keep budget; protected output preserved")
        return {"before": before, "after": after, "removed": before - after, "dry_run": dry_run}


def trim(target, packages, limit, stale_seconds):
    if limit <= 0 or stale_seconds <= 0:
        raise ValueError("Build limit and stale age must be positive")
    target = STORAGE["native_path"](target)
    if not target.exists():
        result = {"before": 0, "after": 0, "freed": 0}
        print(json.dumps(result), flush=True)
        return result
    with locked_snapshot(target) as (snapshot, profiles):
        before = sum(info.st_size for _, directory, info in snapshot if not directory)
        if before <= limit:
            result = {"before": before, "after": before, "freed": 0}
            print(json.dumps(result), flush=True)
            return result
        current = before
        candidates = []
        cutoff = time.time() - stale_seconds
        names = {package["name"] for package in packages}
        target_names = {item["name"].replace("-", "_")
                        for package in packages for item in package["targets"]}
        for profile in profiles:
            fingerprint = profile / ".fingerprint"
            if not fingerprint.is_dir():
                continue
            artifacts = {}
            for directory in (profile / "deps", profile / "examples"):
                if directory.is_dir():
                    for artifact in directory.iterdir():
                        match = re.fullmatch(r"(?:lib)?(.+)-([0-9a-f]{16})(?:\..+)?", artifact.name)
                        if match and match[1] in target_names:
                            artifacts.setdefault(match[2], []).append(artifact)
            for group in fingerprint.iterdir():
                match = re.fullmatch(r"(.+)-([0-9a-f]{16})", group.name)
                if not match or match[1] not in names or not group.is_dir():
                    continue
                outputs = [group]
                build = profile / "build" / group.name
                if build.exists():
                    outputs.append(build)
                outputs.extend(artifacts.get(match[2], []))
                # Cargo hard-links unhashed public outputs to hashed artifacts. Remove
                # both owned names or deleting one link would reclaim no disk space.
                for artifact in list(outputs):
                    if not artifact.is_file():
                        continue
                    public_name = re.sub(r"-[0-9a-f]{16}(?=\.|$)", "", artifact.name)
                    public = (profile / "examples" if artifact.parent.name == "examples"
                              else profile) / public_name
                    if public != artifact and public.is_file() and public.samefile(artifact):
                        outputs.append(public)
                files = [f for output in outputs for f in
                         ([output] if output.is_file() else output.rglob("*")) if f.is_file()]
                latest = max((f.stat().st_mtime for f in files), default=group.stat().st_mtime)
                if latest < cutoff:
                    candidates.append((latest, outputs))
        for _, outputs in sorted(candidates, key=lambda item: item[0]):
            if current <= limit:
                break
            removed = 0
            for path in outputs:
                removed += size(path)
                if path.is_dir():
                    shutil.rmtree(path)
                else:
                    path.unlink()
            current -= removed
        result = {"before": before, "after": size(target)}
        result["freed"] = result["before"] - result["after"]
        print(json.dumps(result), flush=True)
        if result["after"] > limit:
            raise RuntimeError("Build limit cannot be met using stale workspace artifacts; "
                               "fresh and third-party artifacts were preserved")
        return result


def main():
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], cwd=ROOT))
    target = Path(metadata["target_directory"]).resolve()
    if target != ROOT / "target":
        raise RuntimeError("Build cleanup only supports this workspace's target/ directory")
    trim(target, metadata["packages"], POLICY["build_limit_bytes"], POLICY["build_stale_seconds"])


if __name__ == "__main__":
    main()
