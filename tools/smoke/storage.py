"""Owned smoke evidence and nonblocking file leases (also used by build cleanup)."""
from contextlib import contextmanager
import json
import math
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile
import time
import tomllib
import uuid

WORKSPACE = str(Path(__file__).resolve().parents[2])


def policy():
    return tomllib.loads(Path(__file__).with_name("settings.toml").read_text(encoding="utf-8"))


def evidence_parent():
    return (Path(WORKSPACE) / policy()["evidence_directory"]).resolve()


def native_path(path):
    """Extended absolute Windows paths are a filesystem detail, not fixture config."""
    path = Path(path).absolute()
    text = str(path)
    if os.name != "nt" or text.startswith("\\\\?\\"):
        return path
    return Path("\\\\?\\UNC\\" + text[2:] if text.startswith("\\\\") else "\\\\?\\" + text)


@contextmanager
def temporary_evidence(prefix):
    path = Path(tempfile.mkdtemp(prefix=prefix))
    try:
        yield path
    except BaseException:
        print(f"Failed test evidence: {path}", file=sys.stderr, flush=True)
        raise
    else:
        plain_tree(path)
        shutil.rmtree(native_path(path))


def linked(path):
    path = native_path(path)
    attributes = getattr(path.lstat(), "st_file_attributes", 0)
    return path.is_symlink() or bool(attributes & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0))


@contextmanager
def lease(path):
    """Use Cargo-compatible OS locks; never remove a lock file while held."""
    with Path(path).open("a+b") as handle:
        if os.name == "nt":
            import msvcrt
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        try:
            yield
        finally:
            if os.name == "nt":
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                fcntl.flock(handle, fcntl.LOCK_UN)


def plain_tree(path):
    """Refuse links/junctions rather than traversing outside the owned tree."""
    path = Path(path)
    if linked(path):
        raise ValueError(f"cleanup refuses linked directory: {path}")
    if native_path(path).is_dir():
        for _ in inventory(path):
            pass


def inventory(path):
    """Use directory-entry metadata: repeated stat opens are expensive on Windows."""
    with os.scandir(native_path(path)) as entries:
        for entry in entries:
            info = entry.stat(follow_symlinks=False)
            if (entry.is_symlink() or getattr(info, "st_file_attributes", 0)
                    & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0)):
                raise ValueError(f"cleanup refuses linked directory: {entry.path}")
            directory = entry.is_dir(follow_symlinks=False)
            child = Path(path) / entry.name
            yield child, directory, info
            if directory:
                yield from inventory(child)


class Evidence:
    def __init__(self, parent=None):
        self.limits = policy() if parent is None else None
        self.parent = Path(parent).resolve() if parent is not None else evidence_parent()
        self.parent.mkdir(parents=True, exist_ok=True)
        if parent is None:
            limits = policy()
            expire(limits["evidence_retention_seconds"], self.parent, limits["build_limit_bytes"])
        self.path = Path(tempfile.mkdtemp(prefix="kyubi-smoke-", dir=self.parent))
        self.owner = "kyubi-smoke-" + uuid.uuid4().hex
        self.lock = lease(self.path / ".smoke-lock")
        self.lock.__enter__()
        (self.path / ".smoke-owner.json").write_text(json.dumps({
            "owner": self.owner, "created": time.time(), "directory": self.path.name,
            "workspace": WORKSPACE,
        }), encoding="utf-8")

    def enforce(self):
        """Check between completed cases/runs, while active evidence remains leased."""
        if self.limits is not None:
            expire(self.limits["evidence_retention_seconds"], self.parent, self.limits["build_limit_bytes"])

    def finish(self, passed):
        if self.lock is not None:
            self.lock.__exit__(None, None, None)
            self.lock = None
        if passed:
            plain_tree(self.path)
            shutil.rmtree(native_path(self.path))


def expire(retention_seconds, parent=None, limit_bytes=None):
    if parent is None:
        parent = evidence_parent()
        if limit_bytes is None:
            limit_bytes = policy()["build_limit_bytes"]
    parent = Path(parent).resolve()
    if (type(retention_seconds) not in (int, float) or not math.isfinite(retention_seconds)
            or retention_seconds < 0 or (limit_bytes is not None
            and (type(limit_bytes) is not int or limit_bytes <= 0))):
        raise ValueError("Evidence retention and size limits must be finite nonnegative time and positive integer bytes")
    owned = []
    total = 0
    for path in parent.glob("kyubi-smoke-*"):
        try:
            if linked(path) or not path.is_dir():
                continue
            marker = json.loads((path / ".smoke-owner.json").read_text(encoding="utf-8"))
            if (marker["directory"] != path.name or marker.get("workspace") != WORKSPACE
                    or not marker["owner"].startswith("kyubi-smoke-")):
                continue
            uuid.UUID(hex=marker["owner"].removeprefix("kyubi-smoke-"))
            size = sum(info.st_size for _, directory, info in inventory(path) if not directory)
            total += size
            owned.append((marker["created"], path, size))
        except (OSError, ValueError, KeyError, TypeError):
            continue  # Active, foreign or unreadable evidence is never a cleanup target.
    for created, path, size in sorted(owned):
        if time.time() - created <= retention_seconds and (limit_bytes is None or total <= limit_bytes):
            continue
        try:
            # Resolve again before any recursive deletion: only immediate, owned children.
            if path.resolve().parent != parent or linked(path):
                continue
            with lease(path / ".smoke-lock"):
                plain_tree(path)
            shutil.rmtree(native_path(path))
            total -= size
        except (OSError, ValueError):
            continue
    if limit_bytes is not None and total > limit_bytes:
        raise RuntimeError(f"Evidence exceeds {limit_bytes} bytes; active or unreadable evidence was preserved in {parent}")
