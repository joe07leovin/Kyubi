"""Trim stale artifacts of this workspace's packages, never registry dependencies.

Uses Cargo's profile locks without waiting. Run from any directory; policy is shared
with the smoke runner. A limit below the protected dependency set fails explicitly.
"""
from contextlib import ExitStack
import json
from pathlib import Path
import re
import runpy
import shutil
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


def trim(target, packages, limit, stale_seconds):
    if limit <= 0 or stale_seconds <= 0:
        raise ValueError("Build limit and stale age must be positive")
    target = STORAGE["native_path"](target)
    if not target.exists():
        result = {"before": 0, "after": 0, "freed": 0}
        print(json.dumps(result), flush=True)
        return result
    # Scan once before taking any deletion decisions. Linked trees are never traversed.
    if STORAGE["linked"](target):
        raise ValueError("cleanup refuses linked target")
    with ExitStack() as locks:
        locks.enter_context(STORAGE["lease"](target / ".kyubi-trim-lock"))
        # Cargo creates the same lock before writing a profile. Include nested trybuild
        # targets and supported standard profiles, even when their lock doesn't exist yet.
        profiles = {target / "debug", target / "release"}
        snapshot = list(STORAGE["inventory"](target))
        profiles.update(p.parent for p, _, _ in snapshot if p.name in (".cargo-lock", ".fingerprint"))
        for profile in sorted(profiles):
            if profile.is_dir():
                locks.enter_context(STORAGE["lease"](profile / ".cargo-lock"))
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
