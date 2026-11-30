"""Offline rebuild check of a native-parquet archive (docs/designs/parquet-archive-clr.md).

    readback.py <log folder> [--receipt first:last:link:written:not_sent:refused ...]

Reads the v2 manifest and walks its chapters from the head, then checks: every file's sha;
per chapter, the ledger digest recomputed from its `_ledger` rows and the link recomputed from
it, chained to the previous link; ledger positions contiguous from `start` to `frontier`; each
position's `_raw` bytes sealed with its ledger hash and linked to the one before; every
`written` ledger row has exactly one table row with the same position and hash whose `row_sha`
recomputed from its cells equals the ledger's; no table row lacks a ledger row; counts per
disposition equal the manifest's. Each `--receipt` (a retention receipt: range, chapter link
after its last position, ledger counts over it) is checked against the archive. A version 1
archive beside it is read as before (each part's sha). Exits 0 printing a JSON summary, or 1
with what differs, in words.

Independent of the Rust code: written from the design, with DuckDB as the Parquet reader.
"""
import hashlib
import json
import struct
import sys
from pathlib import Path

import duckdb

ENVELOPE_TAG = b"\x73elvedge.envelope.v1"
CHAPTER_TAG = b"kyubi.parquet.chapter.v1"
WRITTEN, NOT_SENT, REFUSED = 1, 2, 3
OWN = ("_ledger", "_raw")
INTS = {"i8": "<b", "i16": "<h", "i32": "<i", "i64": "<q", "u8": "<B", "u16": "<H",
        "u32": "<I", "u64": "<Q", "time_ms": "<q"}


class Differs(Exception):
    pass


def lp(b):
    return struct.pack("<Q", len(b)) + b


def sha(b):
    return hashlib.sha256(b).digest()


def check(condition, words):
    if not condition:
        raise Differs(words)


class Archive:
    def __init__(self, root):
        self.root = Path(root)
        self.db = duckdb.connect()

    def path(self, part):
        return self.root / "v2" / f"t={part['table']}" / part["key"] / f"{part['sha']}.parquet"

    def json(self, name):
        path = self.root / name
        check(path.is_file(), f"{name} is missing")
        return json.loads(path.read_text())

    def part(self, part):
        path = self.path(part)
        check(path.is_file(), f"part {part['sha']} of table {part['table']} is missing")
        data = path.read_bytes()
        check(hashlib.sha256(data).hexdigest() == part["sha"],
              f"part {part['sha']} of table {part['table']}: its bytes are not its name")
        return path

    def kv(self, path):
        rows = self.db.execute("SELECT key, value FROM parquet_kv_metadata(?)", [str(path)]).fetchall()
        return {bytes(k).decode(): bytes(v).decode() for k, v in rows}

    def rows(self, path, columns):
        select = ", ".join(columns)
        return self.db.execute(f"SELECT {select} FROM read_parquet(?)", [str(path)]).fetchall()


def ledger_bytes(r):
    position, hash_, prev, kind, disposition, table, why, fmt, losses, row_sha = r
    out = struct.pack("<Q", position) + hash_ + prev + bytes([kind, disposition])
    for text in (table, why):
        out += b"\x00" if text is None else b"\x01" + lp(text.encode())
    out += lp(fmt.encode()) + struct.pack("<Q", len(losses))
    for loss in losses:
        out += lp(loss["field"].encode()) + lp(loss["why"].encode())
    out += b"\x00" if row_sha is None else b"\x01" + row_sha
    return out


def link(first, last, digest, counts, previous):
    return sha(lp(CHAPTER_TAG) + struct.pack("<QQ", first, last) + digest
               + struct.pack("<QQQ", *counts) + (previous or bytes(32)))


def value_bytes(kind, value):
    if value is None:
        return b""
    if kind == "bool":
        return bytes([1 if value else 0])
    if kind in INTS:
        return struct.pack(INTS[kind], value)
    if kind == "f32":
        return struct.pack("<f", value)
    if kind == "f64":
        return struct.pack("<d", value)
    if kind == "text":
        return value.encode()
    if kind == "bytes":
        return bytes(value)
    raise Differs(f"a column of type {kind} this check does not know")


def row_sha(table, position, cells):
    out = lp(table.encode()) + struct.pack("<Q", position)
    for kind, value in cells:
        out += lp(kind.encode()) + bytes([1 if value is None else 0]) + lp(value_bytes(kind, value))
    return sha(out)


LEDGER_COLUMNS = ["position", "hash", "prev_hash", "kind", "disposition", "\"table\"", "why",
                  "format", "losses", "row_sha"]


def ledger_rows(a, parts):
    rows = []
    for p in parts:
        for r in a.rows(a.part(p), LEDGER_COLUMNS):
            r = list(r)
            for i in (1, 2, 9):
                r[i] = None if r[i] is None else bytes(r[i])
            r[8] = r[8] or []
            rows.append(tuple(r))
    rows.sort(key=lambda r: r[0])
    return rows


def check_chapter(first, last, rows, digest_hex, counts, previous, link_hex, where):
    positions = [r[0] for r in rows]
    check(positions == list(range(first, last + 1)),
          f"{where}: its ledger positions are not {first} to {last} one by one")
    digest = bytes(32)
    tally = {WRITTEN: 0, NOT_SENT: 0, REFUSED: 0}
    for r in rows:
        digest = sha(digest + ledger_bytes(r))
        check(r[4] in tally, f"position {r[0]}: a ledger disposition of {r[4]}")
        tally[r[4]] += 1
    check(digest.hex() == digest_hex, f"{where}: its ledger digest differs from its rows")
    got = [counts["written"], counts["not_sent"], counts["refused"]]
    check(got == [tally[WRITTEN], tally[NOT_SENT], tally[REFUSED]],
          f"{where}: its counts differ from its ledger")
    if link_hex is not None:
        check(link(first, last, digest, got, previous).hex() == link_hex,
              f"{where}: its link differs from its ledger, counts and previous link")
    return got


def main(argv):
    root = Path(argv[1])
    receipts = [r.split(":") for flag, r in zip(argv[2::2], argv[3::2]) if flag == "--receipt"]
    a = Archive(root)
    summary = {}
    if (root / "manifest.json").is_file():
        v1 = a.json("manifest.json")
        for p in v1["files"]:
            data = (root / p["file"]).read_bytes()
            check(hashlib.sha256(data).hexdigest() == p["sha256"], f"v1 part {p['file']} differs")
        summary["v1_parts"] = len(v1["files"])
    m = a.json("v2/manifest.json")
    check(m["version"] == 2, "the manifest is not version 2")
    chapters = []
    head = m["chapters"].get("head")
    seen = set()
    while head:
        check(head["first"] not in seen, f"the chapter chain loops at {head['first']}")
        seen.add(head["first"])
        c = a.json(f"v2/index/{head['first']}-{head['link']}.json")
        check(c["link"] == head["link"] and c["first"] == head["first"],
              f"chapter {head['first']}: its file is not the one its chain names")
        chapters.append(c)
        head = c.get("previous")
    chapters.reverse()
    check(len(chapters) == m["chapters"]["count"], "the chapter count differs from the chain")
    start = m["start"]["position"]
    expected = start
    previous = None
    ledger = []
    named = []
    for c in chapters:
        check(c["first"] == expected, f"chapter {c['first']} does not start where the one before ended")
        prev_link = bytes.fromhex(c["previous"]["link"]) if c.get("previous") else None
        check(prev_link == previous, f"chapter {c['first']}: its previous link differs")
        rows = ledger_rows(a, [p for p in c["parts"] if p["table"] == "_ledger"])
        check_chapter(c["first"], c["last"], rows, c["digest"], c["counts"], previous, c["link"],
                      f"chapter {c['first']}")
        previous = bytes.fromhex(c["link"])
        ledger += rows
        named += c["parts"]
        expected = c["last"] + 1
    o = m["open"]
    check(o["first"] == expected, "the open chapter does not start where the chapters end")
    rows = ledger_rows(a, [p for p in o["parts"] if p["table"] == "_ledger"])
    if o["rows"]:
        check_chapter(o["first"], o["first"] + o["rows"] - 1, rows, o["digest"], o["counts"],
                      None, None, "the open chapter")
    else:
        check(not rows, "the open chapter holds ledger rows it does not count")
    ledger += rows
    named += o["parts"]
    nxt = m["frontier"]["next"]
    check([r[0] for r in ledger] == list(range(start, nxt)),
          f"ledger positions are not contiguous from {start} to {nxt - 1}")
    check(nxt == o["first"] + o["rows"], "the frontier is not the open chapter's end")
    by_position = {r[0]: r for r in ledger}
    # Each position's sealed bytes, chunk by chunk, against its ledger hash and its neighbour.
    raw = {}
    for p in [p for p in named if p["table"] == "_raw"]:
        for position, hash_, chunk, data in a.rows(a.part(p), ["position", "hash", "chunk", "bytes"]):
            raw.setdefault(position, []).append((chunk, bytes(hash_), bytes(data)))
    check(sorted(raw) == list(range(start, nxt)), "the raw copy does not hold every position once")
    last_hash = bytes.fromhex(m["start"]["predecessor"]["last_hash"]) if m["start"].get("predecessor") else None
    if start == 1 and last_hash is None:
        last_hash = bytes.fromhex(m["genesis"])
    for position in range(start, nxt):
        chunks = sorted(raw[position])
        check([c for c, _, _ in chunks] == list(range(len(chunks))),
              f"position {position}: its raw chunks are not whole")
        data = b"".join(d for _, _, d in chunks)
        r = by_position[position]
        check(len(data) >= 72 and data[-32:] == r[1] and all(h == r[1] for _, h, _ in chunks),
              f"position {position}: its raw copy is not sealed with its ledger hash")
        check(struct.unpack(">Q", data[:8])[0] == position, f"position {position}: its raw copy is another position")
        body = data[:-32]
        check(sha(struct.pack(">Q", len(ENVELOPE_TAG)) + ENVELOPE_TAG + body) == r[1],
              f"position {position}: its raw bytes do not hash to its ledger hash")
        check(data[8:40] == r[2], f"position {position}: its raw copy links elsewhere than its ledger row")
        if last_hash is not None:
            check(r[2] == last_hash, f"position {position}: it does not link to the position before")
        last_hash = r[1]
    # Every written row has exactly one table row, same position and hash, same row_sha.
    found = {}
    for p in [p for p in named if p["table"] not in OWN]:
        path = a.part(p)
        kv = a.kv(path)
        table = kv["kyubi.table"]
        check(table == p["table"], f"part {p['sha']} holds table {table}, not {p['table']}")
        columns = json.loads(kv["kyubi.columns"])
        select = [f"epoch_ms(\"{n}\")" if t == "time_ms" else f"\"{n}\"" for n, t in columns]
        for row in a.rows(path, select + ["kyubi_position", "kyubi_hash"]):
            position, hash_hex = row[-2], row[-1]
            cells = list(zip([t for _, t in columns], row[:-2]))
            check(position not in found, f"position {position} has more than one table row")
            found[position] = (table, hash_hex, row_sha(table, position, cells))
    for position, r in by_position.items():
        if r[4] != WRITTEN:
            check(position not in found, f"position {position} has a table row but was not written")
            continue
        check(position in found, f"position {position} was written to {r[5]} but has no row there")
        table, hash_hex, got = found[position]
        check(table == r[5] and hash_hex == r[1].hex(),
              f"position {position}: its row in table {table} is another record's")
        check(got == r[9], f"row_sha of position {position} in table {table} differs from its ledger row")
    check(set(found) <= set(by_position), "a table row has no ledger row")
    tally = [sum(1 for r in ledger if r[4] == d) for d in (WRITTEN, NOT_SENT, REFUSED)]
    counts = m["counts"]
    check(tally == [counts["written"], counts["not_sent"], counts["refused"]],
          "the manifest's counts differ from the ledger")
    for first, last, link_hex, *n in receipts:
        first, last = int(first), int(last)
        at = [c for c in chapters if c["last"] == last]
        check(at and at[0]["link"] == link_hex, f"receipt {first}-{last}: no chapter ends there with its link")
        over = [sum(1 for r in ledger if first <= r[0] <= last and r[4] == d) for d in (WRITTEN, NOT_SENT, REFUSED)]
        check(over == [int(x) for x in n], f"receipt {first}-{last}: its counts differ from the ledger")
    summary.update(positions=nxt - start, written=tally[0], not_sent=tally[1], refused=tally[2],
                   chapters=len(chapters), parts=len(named))
    print(json.dumps(summary, sort_keys=True))


if __name__ == "__main__":
    try:
        main(sys.argv)
    except Differs as e:
        print(f"the archive does not hold: {e}", file=sys.stderr)
        sys.exit(1)
