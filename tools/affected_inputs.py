"""Reviewed ownership of non-Cargo inputs; selection never executes a command."""
from __future__ import annotations

from dataclasses import dataclass, field
import fnmatch
import re
from pathlib import Path, PurePosixPath
import tomllib


class SelectionError(ValueError):
    """An input cannot safely be assigned a scoped gate."""


@dataclass
class Selection:
    crates: set[str] = field(default_factory=set)
    checks: set[str] = field(default_factory=set)
    web: bool = False


def relative_name(name: str) -> str:
    # Git supplies POSIX paths, even on Windows. Reject rather than normalize escapes.
    path = PurePosixPath(name)
    if (not name or path.is_absolute() or ".." in path.parts or "\\" in name
            or ":" in name or path.as_posix() != name):
        raise SelectionError(f"not a repository-relative Git path: {name!r}")
    return name


def load(path: Path, crates: set[str]) -> dict:
    policy = tomllib.loads(path.read_text(encoding="utf-8"))
    if set(policy) != {"version", "always", "checks", "inputs"} or policy["version"] != 1:
        raise SelectionError("invalid affected ownership policy header")
    checks = policy["checks"]
    if not isinstance(checks, dict):
        raise SelectionError("affected checks must be a table")
    for key, check in checks.items():
        if (set(check) != {"command"} or not isinstance(check["command"], list)
                or not check["command"] or not all(isinstance(v, str) and v for v in check["command"])):
            raise SelectionError(f"invalid affected check: {key}")
    if (set(policy["always"]) != {"checks"}
            or not isinstance(policy["always"]["checks"], list)
            or not set(policy["always"]["checks"]) <= checks.keys()):
        raise SelectionError("invalid always-on affected checks")
    for entry in policy["inputs"]:
        if (not isinstance(entry, dict)
                or set(entry) - {"paths", "crates", "checks", "web", "reason", "documentation", "workspace"}
                or not isinstance(entry.get("paths"), list) or not entry["paths"]
                or not all(isinstance(v, str) and v for v in entry["paths"])
                or not isinstance(entry.get("reason"), str) or not entry["reason"].strip()
                or not isinstance(entry.get("crates", []), list)
                or not isinstance(entry.get("checks", []), list)
                or not all(isinstance(v, str) for v in entry.get("crates", []) + entry.get("checks", []))
                or not isinstance(entry.get("workspace", False), bool)
                or not isinstance(entry.get("web", False), bool)
                or not isinstance(entry.get("documentation", False), bool)):
            raise SelectionError("invalid affected input rule")
        if not set(entry.get("crates", [])) <= crates:
            raise SelectionError("unknown crate in affected input rule: " + repr(entry["paths"]))
        if not set(entry.get("checks", [])) <= checks.keys():
            raise SelectionError("unknown check in affected input rule: " + repr(entry["paths"]))
        action = bool(entry.get("crates") or entry.get("checks") or entry.get("web") or entry.get("workspace"))
        if action == entry.get("documentation", False):
            raise SelectionError("each affected rule needs checks/owners or an explicit documentation reason")
    return policy


def select(files: list[str], dirs: dict[str, Path], root: Path, policy: dict) -> Selection:
    selected = Selection(checks=set(policy["always"]["checks"]))
    unknown = []
    # Read each crate's source at most once, not once per changed connector/input.
    references = None
    includes = None
    for raw in dict.fromkeys(files):
        name = relative_name(raw)
        path = (root / name).resolve()
        if not path.is_relative_to(root.resolve()):
            raise SelectionError(f"input escapes checkout: {name}")
        parts = PurePosixPath(name).parts
        classified = False
        if name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml") or parts[:1] == (".cargo",):
            selected.crates.update(dirs)
            classified = True
        if parts[:1] == ("web",):
            selected.web = True
            classified = True
        owners = [c for c, folder in dirs.items() if path == folder or folder in path.parents]
        if owners:
            selected.crates.add(max(owners, key=lambda c: len(dirs[c].parts)))
            classified = True
        for entry in policy["inputs"]:
            if any(fnmatch.fnmatchcase(name, pattern) for pattern in entry["paths"]):
                selected.crates.update(dirs if entry.get("workspace") else entry.get("crates", []))
                selected.checks.update(entry.get("checks", []))
                selected.web |= entry.get("web", False)
                classified = True
        if parts[:1] == ("connectors",) and len(parts) > 1:
            if references is None:
                references = {crate: "\n".join(f.read_text(encoding="utf-8")
                              for f in sorted(folder.rglob("*.rs"))) for crate, folder in dirs.items()}
            needle = f"connectors/{parts[1]}"
            consumers = {crate for crate, text in references.items() if needle in text}
            selected.crates.update(consumers)
            classified |= bool(consumers)
        if not owners:
            if includes is None:
                includes = {}
                for crate, folder in dirs.items():
                    for source in folder.rglob("*.rs"):
                        text = source.read_text(encoding="utf-8")
                        for match in re.finditer(r'include_(?:str|bytes)!\s*\(\s*"([^"\n]+)"', text):
                            target = (source.parent / match[1]).resolve()
                            includes.setdefault(target, set()).add(crate)
            included_by = includes.get(path, set())
            selected.crates.update(included_by)
            classified |= bool(included_by)
        if not classified:
            unknown.append(name)
    if unknown:
        raise SelectionError("unclassified inputs (add reviewed owners/checks in .github/affected.toml): "
                             + ", ".join(repr(name) for name in unknown))
    return selected
