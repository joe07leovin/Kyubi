"""The data folders the program reads at run time (packaging/data-folders.toml), copied beside it.

    python3 tools/data_folders.py copy <folder>     # into a release or install folder, beside kyubi
    python3 tools/data_folders.py list              # what is shipped, one path per line

tools/package-release.ps1 runs `copy` for the archive every install form is made from; a site
updated by hand runs it into its install folder.

`copy` makes each shipped folder hold exactly what this release ships, by one rule:
- every file the release ships is written, unless the folder already holds those very bytes;
- a file an earlier release shipped (named in the install folder's manifest, MANIFEST) that this
  release no longer ships is removed;
- a file the site made (in no manifest) is never removed;
- a shipped file whose bytes the site changed is never overwritten or removed silently: it is
  renamed aside to `<name>.site-edit-<UTC time>` (a name no loader matches) and reported.
The manifest, every shipped file's path and SHA-256, is written last, so a copy cut short is
finished by running it again. The program's self-update (kyubi-host) never writes these folders.
"""

from __future__ import annotations

import fnmatch
import hashlib
import json
import os
import shutil
import stat
import sys
import tomllib
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
LIST = Path("packaging/data-folders.toml")
# In the install folder, beside the program: what the release installed there last.
MANIFEST = "data-folders.manifest.json"
FORMAT = 1
ASIDE = ".site-edit-"


def folders(root: Path = ROOT) -> list[dict]:
    entries = tomllib.loads((root / LIST).read_text(encoding="utf-8"))["folders"]
    for entry in entries:
        path = entry["path"]
        if "/" in path or "\\" in path or path in ("", ".", "..") or not (root / path).is_dir():
            raise SystemExit(f"data_folders: {path!r} is not a folder at the repository's top")
        if entry.get("only") and entry.get("leave_out"):
            raise SystemExit(f"data_folders: {path} has both only and leave_out")
    return entries


def shipped(entry: dict, root: Path = ROOT) -> list[Path]:
    """The repository paths one entry ships: the folder, or the named children of it."""
    top = root / entry["path"]
    children = sorted(top.iterdir())
    if entry.get("only"):
        chosen = [c for c in children if any(fnmatch.fnmatch(c.name, p) for p in entry["only"])]
        if not chosen:
            raise SystemExit(f"data_folders: nothing in {entry['path']} matches {entry['only']}")
        return chosen
    left_out = set(entry.get("leave_out", []))
    return [c for c in children if c.name not in left_out]


def is_left_out(entry: dict, source: Path, root: Path = ROOT) -> bool:
    """A file under a deeper `leave_out` path of its folder (`packs/x/test-only.mjs`)."""
    inner = source.relative_to(root / entry["path"]).as_posix()
    return any(inner == name or inner.startswith(name + "/") for name in entry.get("leave_out", []))


def digest(path: Path) -> str:
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            sha.update(block)
    return sha.hexdigest()


def release_files(root: Path = ROOT) -> dict[str, Path]:
    """Every file this release ships: its path in the install folder (with /) and its source."""
    files: dict[str, Path] = {}
    for entry in folders(root):
        for path in shipped(entry, root):
            for source in sorted(path.rglob("*")) if path.is_dir() else [path]:
                if source.is_file() and not is_left_out(entry, source, root):
                    files[source.relative_to(root).as_posix()] = source
    return files


@dataclass
class Copied:
    """What one copy did: the shipped paths, and every file it wrote, removed or kept aside."""

    shipped: list[Path] = field(default_factory=list)
    written: list[str] = field(default_factory=list)
    removed: list[str] = field(default_factory=list)
    kept_aside: list[tuple[str, str]] = field(default_factory=list)


def inside(name: str, tops: set[str]) -> bool:
    """A manifest path that names a file inside one of the shipped folders, and nothing else."""
    if not name or "\\" in name or ":" in name or "\0" in name or name.startswith("/"):
        return False
    parts = name.split("/")
    return len(parts) >= 2 and parts[0] in tops and all(p not in ("", ".", "..") for p in parts)


def read_manifest(into: Path, tops: set[str]) -> dict[str, str]:
    """The files an earlier release shipped into `into`, by path; none on a first install.

    A manifest that cannot be read stops the copy: nothing is removed on a guess. An entry that
    does not name a plain file path inside a shipped folder is left out, so a manifest never
    leads a removal outside the shipped folders."""
    path = into / MANIFEST
    refuse_link(path)
    if not path.exists():
        return {}
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
        files = document["files"]
        if document.get("format") != FORMAT or not isinstance(files, dict):
            raise ValueError(f"format {document.get('format')!r}")
    except (OSError, ValueError, KeyError, TypeError) as fault:
        raise SystemExit(f"data_folders: cannot read {path} ({fault}); nothing was changed")
    return {
        name: sha
        for name, sha in files.items()
        if isinstance(name, str) and isinstance(sha, str) and inside(name, tops)
    }


def is_link(path: Path) -> bool:
    """Any path that can lead elsewhere: a symbolic link, a Windows junction, any reparse point.

    `is_symlink()` is False for a junction, which Windows follows like a folder. A path that
    cannot even be looked at is treated as a link: nothing is done through it."""
    try:
        status = os.lstat(path)
    except FileNotFoundError:
        return False
    except OSError:
        return True
    if stat.S_ISLNK(status.st_mode):
        return True
    return bool(getattr(status, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def refuse_link(path: Path) -> None:
    if is_link(path):
        raise SystemExit(f"data_folders: {path} is a link; nothing is done through it")


def target_of(into: Path, name: str) -> Path | None:
    """The file `name` in `into`, or None when a link on the way could lead out of the folder."""
    walk = into
    for part in name.split("/"):
        walk = walk / part
        if is_link(walk):
            return None
    return walk


def aside_name(target: Path, stamp: str) -> Path:
    aside = target.with_name(f"{target.name}{ASIDE}{stamp}")
    n = 2
    while aside.exists() or is_link(aside):
        aside = target.with_name(f"{target.name}{ASIDE}{stamp}-{n}")
        n += 1
    return aside


def write(source: Path, target: Path) -> None:
    """Replace `target` with `source` in one step: never a half-written file under its name."""
    target.parent.mkdir(parents=True, exist_ok=True)
    temporary = target.with_name(f".{target.name}.data-folders-new")
    refuse_link(temporary)
    shutil.copy2(source, temporary)
    os.replace(temporary, target)


def prune(directory: Path, top: Path) -> None:
    """Remove folders left empty by a removal, up to (not including) the shipped folder."""
    while directory != top and top in directory.parents:
        try:
            directory.rmdir()
        except OSError:
            return
        directory = directory.parent


def copy(into: Path, root: Path = ROOT, now: datetime | None = None) -> Copied:
    into.mkdir(parents=True, exist_ok=True)
    stamp = (now or datetime.now(timezone.utc)).strftime("%Y%m%dT%H%M%SZ")
    entries = folders(root)
    tops = {entry["path"] for entry in entries}
    release = release_files(root)
    wanted = {name: digest(source) for name, source in release.items()}
    before = read_manifest(into, tops)
    done = Copied(shipped=[p.relative_to(root) for e in entries for p in shipped(e, root)])

    def keep_aside(name: str, target: Path) -> None:
        aside = aside_name(target, stamp)
        os.replace(target, aside)
        done.kept_aside.append((name, aside.relative_to(into).as_posix()))

    # Removals first: on a folder that ignores case, a file renamed only in case is then
    # written afresh rather than removed after it was written.
    for name, sha in sorted(before.items()):
        if name in wanted:
            continue
        target = target_of(into, name)
        if target is None or not target.is_file():
            continue
        if digest(target) == sha:
            target.unlink()
            done.removed.append(name)
        else:
            keep_aside(name, target)
        prune(target.parent, into / name.split("/")[0])

    for name, sha in sorted(wanted.items()):
        target = target_of(into, name)
        if target is None or (target.exists() and not target.is_file()):
            raise SystemExit(f"data_folders: {into / name} is a link or not a plain file; not written")
        if target.exists():
            have = digest(target)
            if have == sha:
                continue
            if before.get(name) != have:
                keep_aside(name, target)
        write(release[name], target)
        done.written.append(name)

    document = {"format": FORMAT, "files": dict(sorted(wanted.items()))}
    temporary = into / f".{MANIFEST}.new"
    refuse_link(temporary)
    temporary.write_text(json.dumps(document, indent=1) + "\n", encoding="utf-8")
    os.replace(temporary, into / MANIFEST)
    return done


def main() -> int:
    if len(sys.argv) == 3 and sys.argv[1] == "copy":
        done = copy(Path(sys.argv[2]).resolve())
        for path in done.shipped:
            print(path.as_posix())
        for name in done.removed:
            print(f"removed (no longer shipped): {name}")
        for name, aside in done.kept_aside:
            print(f"kept aside (changed on this site): {name} -> {aside}")
        if done.kept_aside:
            print(f"data_folders: {len(done.kept_aside)} file(s) changed on this site were kept aside; "
                  "the release's copies are in place", file=sys.stderr)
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
