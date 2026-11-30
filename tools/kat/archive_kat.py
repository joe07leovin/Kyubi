"""Independent reference for the Parquet archive's own hashes (docs/designs/parquet-archive-clr.md):
a data row's `row_sha`, the ledger digest chained over `_ledger` rows, and a chapter's link.

Written from the design, not from the Rust code, standard library only. The fixtures mirror
crates/native-parquet/src/tests/kat.rs; keep the two in sync. See README.md in this folder.
"""
import hashlib
import struct

sha = lambda b: hashlib.sha256(b).digest()
lp = lambda b: struct.pack("<Q", len(b)) + b
INTS = {"i8": "<b", "i16": "<h", "i32": "<i", "i64": "<q", "u8": "<B", "u16": "<H",
        "u32": "<I", "u64": "<Q", "time_ms": "<q"}


def value(kind, v):
    """A cell's value bytes by its column type: fixed-width little-endian numbers and times,
    UTF-8 text, raw bytes; none for no value."""
    if v is None:
        return b""
    if kind == "bool":
        return bytes([1 if v else 0])
    if kind in INTS:
        return struct.pack(INTS[kind], v)
    if kind == "f32":
        return struct.pack("<f", v)
    if kind == "f64":
        return struct.pack("<d", v)
    if kind == "text":
        return v.encode()
    return bytes(v)


def row_sha(table, position, cells):
    out = lp(table.encode()) + struct.pack("<Q", position)
    for kind, v in cells:
        out += lp(kind.encode()) + bytes([1 if v is None else 0]) + lp(value(kind, v))
    return sha(out)


def ledger_row(position, hash_, prev, kind, disposition, table, why, fmt, losses, row):
    out = struct.pack("<Q", position) + hash_ + prev + bytes([kind, disposition])
    for text in (table, why):
        out += b"\x00" if text is None else b"\x01" + lp(text.encode())
    out += lp(fmt.encode()) + struct.pack("<Q", len(losses))
    for field, reason in losses:
        out += lp(field.encode()) + lp(reason.encode())
    out += b"\x00" if row is None else b"\x01" + row
    return out


def link(first, last, digest, counts, previous):
    return sha(lp(b"kyubi.parquet.chapter.v1") + struct.pack("<QQ", first, last) + digest
               + struct.pack("<QQQ", *counts) + (previous or bytes(32)))


CELLS = [("text", "pump"), ("i64", None), ("u64", 18446744073709551615), ("f64", -0.25),
         ("bool", True), ("u8", 192), ("bytes", b"\x00\xff"), ("time_ms", 1700000000000)]
row = row_sha("readings", 7, CELLS)
print("row_sha", row.hex())
rows = [
    ledger_row(7, sha(b"h7"), sha(b"h6"), 1, 1, "readings", None, "readable-row@4",
               [("value_text", "text holding NUL")], row),
    ledger_row(8, sha(b"h8"), sha(b"h7"), 3, 2, None, "a check's outcome", "readable-row@4", [], None),
]
digest = bytes(32)
for r in rows:
    digest = sha(digest + r)
print("ledger_digest", digest.hex())
print("link_first", link(7, 8, digest, (1, 1, 0), None).hex())
print("link_chained", link(7, 8, digest, (1, 1, 0), sha(b"previous")).hex())
