"""The data folders the program reads at run time (packaging/data-folders.toml), copied beside it.

    python3 tools/data_folders.py copy <folder>     # into the release folder, beside kyubi
    python3 tools/data_folders.py list              # what is shipped, one path per line

tools/package-release.ps1 runs `copy` for the archive every install form is made from.
"""

from __future__ import annotations

import fnmatch
import shutil
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIST = ROOT / "packaging/data-folders.toml"


def folders() -> list[dict]:
    entries = tomllib.loads(LIST.read_text(encoding="utf-8"))["folders"]
    for entry in entries:
        path = entry["path"]
        if "/" in path or "\\" in path or path in ("", ".", "..") or not (ROOT / path).is_dir():
            raise SystemExit(f"data_folders: {path!r} is not a folder at the repository's top")
        if entry.get("only") and entry.get("leave_out"):
            raise SystemExit(f"data_folders: {path} has both only and leave_out")
    return entries


def shipped(entry: dict) -> list[Path]:
    """The repository paths one entry ships: the folder, or the named children of it."""
    top = ROOT / entry["path"]
    children = sorted(top.iterdir())
    if entry.get("only"):
        chosen = [c for c in children if any(fnmatch.fnmatch(c.name, p) for p in entry["only"])]
        if not chosen:
            raise SystemExit(f"data_folders: nothing in {entry['path']} matches {entry['only']}")
        return chosen
    left_out = set(entry.get("leave_out", []))
    return [c for c in children if c.name not in left_out]


def copy(into: Path) -> list[Path]:
    copied = []
    for entry in folders():
        for path in shipped(entry):
            target = into / path.relative_to(ROOT)
            target.parent.mkdir(parents=True, exist_ok=True)
            if path.is_dir():
                shutil.copytree(path, target, dirs_exist_ok=True)
            else:
                shutil.copy2(path, target)
            copied.append(path.relative_to(ROOT))
    return copied


def main() -> int:
    if len(sys.argv) == 3 and sys.argv[1] == "copy":
        for path in copy(Path(sys.argv[2]).resolve()):
            print(path.as_posix())
        return 0
    if len(sys.argv) == 2 and sys.argv[1] == "list":
        for entry in folders():
            for path in shipped(entry):
                print(path.relative_to(ROOT).as_posix())
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
