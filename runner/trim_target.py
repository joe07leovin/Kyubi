#!/usr/bin/env python3
"""Keep a Cargo build folder under a size limit.

Cargo writes a new hash-named copy of every crate and test program for each branch it
builds and never deletes the old ones, so a check folder only grows. This removes the
least recently used files from the `deps` folders until the build output is back under
the limit. Cargo rebuilds a missing output, so what is still in use is at worst rebuilt.

Only `deps` is trimmed: build-script output elsewhere is not tracked file by file by
Cargo, so deleting it would break later builds instead of triggering a rebuild.

Usage: trim_target.py <target dir> [--max-gb N] [--keep-gb N]
"""
import argparse
import os
import stat
from pathlib import Path

GB = 1024 ** 3
MAX_GB = float(os.environ.get("CHECKQ_TARGET_MAX_GB", "40"))
KEEP_GB = float(os.environ.get("CHECKQ_TARGET_KEEP_GB", "30"))
TRIMMED_FOLDER = "deps"


def trim(target, max_bytes, keep_bytes):
    """Returns (bytes before, bytes freed). Nothing is deleted at or under max_bytes."""
    target = Path(target)
    total = 0
    candidates = []
    for root, _dirs, names in os.walk(target):
        trimmable = TRIMMED_FOLDER in Path(root).relative_to(target).parts
        for name in names:
            path = os.path.join(root, name)
            try:
                info = os.lstat(path)
            except OSError:
                continue
            if not stat.S_ISREG(info.st_mode):
                continue
            # Space taken on disk where the system reports it (not on Windows), else length.
            blocks = getattr(info, "st_blocks", None)
            size = blocks * 512 if blocks is not None else info.st_size
            total += size
            if trimmable:
                # Last read or last written, whichever is later: a library built days ago
                # and linked by every check since counts as in use.
                candidates.append((max(info.st_atime, info.st_mtime), size, path))
    if total <= max_bytes:
        return total, 0
    candidates.sort()
    freed = 0
    for _used, size, path in candidates:
        if total - freed <= keep_bytes:
            break
        try:
            os.unlink(path)
            freed += size
        except OSError:
            continue
    return total, freed


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("target")
    parser.add_argument("--max-gb", type=float, default=MAX_GB)
    parser.add_argument("--keep-gb", type=float, default=KEEP_GB)
    args = parser.parse_args()
    before, freed = trim(args.target, args.max_gb * GB, args.keep_gb * GB)
    print(f"{args.target}: {before / GB:.1f} GB, freed {freed / GB:.1f} GB")


if __name__ == "__main__":
    main()
