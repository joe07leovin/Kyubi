"""Admission of site vocabulary files. The rights ledger belongs to the installation."""

import hashlib
import json
import os
from pathlib import Path
import re
import stat

ROOT = Path(__file__).resolve().parent
MAX_FILE = 16 * 1024 * 1024
MAX_SELECTION = 128 * 1024 * 1024
AXES = ("equipment_classes", "signal_properties", "units", "context_terms")
KEY = re.compile(r"[a-z0-9][a-z0-9-]{0,127}")
LOCAL = re.compile(r"urn:kyubi:site:[0-9a-f]{32}:[0-9a-f]{32}")


def regular(path, limit):
    before = path.lstat()
    if (
        not stat.S_ISREG(before.st_mode)
        or before.st_size > limit
        or getattr(before, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    ):
        raise ValueError(f"expected a bounded regular file: {path}")
    flags = (
        os.O_RDONLY
        | getattr(os, "O_NOFOLLOW", 0)
        | getattr(os, "O_BINARY", 0)
        | getattr(os, "O_NONBLOCK", 0)
    )
    with os.fdopen(os.open(path, flags), "rb") as handle:
        after = os.fstat(handle.fileno())
        if not os.path.samestat(before, after):
            raise ValueError(f"file changed during admission: {path}")
        data = handle.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"file exceeds byte budget: {path}")
    return data


def pairs(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("duplicate JSON field")
    return result


def unpack(data):
    return json.loads(data, object_pairs_hook=pairs)


def pack_path(root, name):
    if not KEY.fullmatch(name):
        raise ValueError("invalid pack identifier")
    directory = root / name
    info = directory.lstat()
    if (
        not stat.S_ISDIR(info.st_mode)
        or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    ):
        raise ValueError("the pack folder must be a regular directory")
    return directory / "pack.json"


def discover(root):
    return sorted(
        p.name
        for p in root.iterdir()
        if KEY.fullmatch(p.name) and not p.is_symlink() and (p / "pack.json").is_file()
    )


def provenance(term):
    return hashlib.sha256(
        json.dumps(
            [term[k] for k in ("source", "source_iri", "licence", "source_version")],
            ensure_ascii=False,
            separators=(",", ":"),
        ).encode()
    ).hexdigest()


def permitted(term, grants):
    if term["source"] == "site-authored":
        return (
            term["licence"] == "site-owned"
            and LOCAL.fullmatch(term["source_iri"]) is not None
        )
    return provenance(term) in grants


def compile_schema(schema, defs):
    """Compile the small JSON Schema vocabulary used by the shipped format once."""
    if "$ref" in schema:
        return compile_schema(defs[schema["$ref"].rsplit("/", 1)[1]], defs)
    if schema["type"] == "string":
        pattern = re.compile(schema["pattern"])
        limit = schema.get("maxLength", 4096)

        def string(value):
            if (
                not isinstance(value, str)
                or len(value) > limit
                or not pattern.fullmatch(value)
            ):
                raise ValueError("invalid pack text or identifier")

        return string
    if schema["type"] == "array":
        item = compile_schema(schema["items"], defs)

        def array(value):
            if not isinstance(value, list) or len(value) > schema["maxItems"]:
                raise ValueError("invalid pack array")
            for entry in value:
                item(entry)

        return array
    columns = {k: compile_schema(v, defs) for k, v in schema["properties"].items()}
    required = set(schema["required"])

    def record(value):
        if (
            not isinstance(value, dict)
            or required - value.keys()
            or value.keys() - columns.keys()
        ):
            raise ValueError("missing or unexpected pack field")
        for key, field in value.items():
            columns[key](field)

    return record


def validator():
    schema = unpack(regular(ROOT / "sector-pack.schema.json", MAX_FILE))
    return compile_schema(schema, schema["$defs"])


def admit(raw, name, validate, grants):
    data = unpack(raw)
    validate(data)
    if data["id"] != name:
        raise ValueError("pack id differs from folder")
    identities = set()
    keys = set()
    for axis in AXES:
        for term in data.get(axis, []):
            if not permitted(term, grants):
                raise ValueError(f"licence hold or unreviewed provenance in {name}")
            identity = (term["source"], term["source_iri"])
            key = term.get("name", term.get("code"))
            if identity in identities or key in keys:
                raise ValueError(f"duplicate term identity or stored name in {name}")
            identities.add(identity)
            keys.add(key)
            yield axis, key, term
