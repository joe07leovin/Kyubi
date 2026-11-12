"""Owned smoke evidence and nonblocking file leases (also used by build cleanup)."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile
import time
import uuid

WORKSPACE = str(Path(__file__).resolve().parents[2])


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
        self.parent = Path(parent or tempfile.gettempdir()).resolve()
        self.path = Path(tempfile.mkdtemp(prefix="kyubi-smoke-", dir=self.parent))
        self.owner = "kyubi-smoke-" + uuid.uuid4().hex
        self.lock = lease(self.path / ".smoke-lock")
        self.lock.__enter__()
        (self.path / ".smoke-owner.json").write_text(json.dumps({
            "owner": self.owner, "created": time.time(), "directory": self.path.name,
            "workspace": WORKSPACE,
        }), encoding="utf-8")

    def finish(self, passed):
        if self.lock is not None:
            self.lock.__exit__(None, None, None)
            self.lock = None
        if passed:
            plain_tree(self.path)
            shutil.rmtree(native_path(self.path))


def expire(retention_seconds, parent=None):
    parent = Path(parent or tempfile.gettempdir()).resolve()
    for path in parent.glob("kyubi-smoke-*"):
        try:
            if linked(path) or not path.is_dir():
                continue
            marker = json.loads((path / ".smoke-owner.json").read_text(encoding="utf-8"))
            if (marker["directory"] != path.name or marker.get("workspace") != WORKSPACE
                    or not marker["owner"].startswith("kyubi-smoke-")):
                continue
            uuid.UUID(hex=marker["owner"].removeprefix("kyubi-smoke-"))
            if time.time() - marker["created"] <= retention_seconds:
                continue
            with lease(path / ".smoke-lock"):
                plain_tree(path)
            shutil.rmtree(native_path(path))
        except (OSError, ValueError, KeyError, TypeError):
            continue  # Active, foreign or unreadable evidence is never a cleanup target.
