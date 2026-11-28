"""Transactional, offline site catalogue. Collector ticks never open this database."""

import collections
import csv
import hashlib
import io
import json
import os
import re
import sqlite3
import tempfile
import tomllib
import uuid
from pathlib import Path
from pack_format import (
    AXES,
    KEY,
    MAX_FILE,
    MAX_SELECTION,
    ROOT,
    admit,
    pack_path,
    permitted,
    regular,
    validator,
)

SCHEMA = """
CREATE TABLE IF NOT EXISTS pack(id TEXT PRIMARY KEY, digest TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS entry(pack TEXT NOT NULL REFERENCES pack(id) ON DELETE CASCADE,
 identity TEXT NOT NULL, axis TEXT NOT NULL, name TEXT NOT NULL, payload TEXT NOT NULL,
 PRIMARY KEY(pack,identity));
CREATE INDEX IF NOT EXISTS entry_identity ON entry(identity);
CREATE TABLE IF NOT EXISTS pin(identity TEXT PRIMARY KEY, axis TEXT NOT NULL, name TEXT UNIQUE NOT NULL, payload TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS vocabulary(identity TEXT PRIMARY KEY, axis TEXT NOT NULL, name TEXT NOT NULL,
 label TEXT NOT NULL, payload TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS vocabulary_name ON vocabulary(axis,name);
CREATE TABLE IF NOT EXISTS spelling(word TEXT NOT NULL,identity TEXT NOT NULL, PRIMARY KEY(word,identity));
CREATE TABLE IF NOT EXISTS evidence(tag TEXT NOT NULL, axis TEXT NOT NULL, PRIMARY KEY(tag,axis));
CREATE TABLE IF NOT EXISTS hits(identity TEXT PRIMARY KEY, hits INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS proposal(tag TEXT NOT NULL, axis TEXT NOT NULL, PRIMARY KEY(tag,axis));
CREATE TABLE IF NOT EXISTS approval(tag TEXT NOT NULL, axis TEXT NOT NULL, identity TEXT NOT NULL, PRIMARY KEY(tag,axis));
CREATE TABLE IF NOT EXISTS setting(key TEXT PRIMARY KEY,value TEXT NOT NULL);
"""


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def normalized(text):
    text = re.sub(r"([a-z])([A-Z])", r"\1 \2", text)
    return " ".join(re.findall(r"[^\W_]+", text.casefold()))


def connect(site):
    site.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(site / "ontology.sqlite", timeout=30)
    db.execute("PRAGMA foreign_keys=ON")
    db.executescript(SCHEMA)
    db.execute("INSERT OR IGNORE INTO setting VALUES('site',?)", (uuid.uuid4().hex,))
    db.commit()
    return db


def put(db, pack, axis, name, term):
    identity = compact([term["source"], term["source_iri"]])
    db.execute(
        "INSERT INTO entry VALUES(?,?,?,?,?)",
        (pack, identity, axis, name, compact(term)),
    )


def load_core(db, raw):
    core = json.loads(raw)
    for axis in AXES:
        for term in core.get(axis, []):
            name = term.get("name", term.get("code"))
            term.update(
                source="core",
                source_iri="urn:kyubi:core:" + axis + ":" + name,
                label=name,
            )
            put(db, "@core", axis, name, term)


def validate_links(db):
    keys = {axis: set() for axis in AXES}
    parents = {}
    dependencies = []
    for axis, name, payload in db.execute("SELECT axis,name,payload FROM vocabulary"):
        keys[axis].add(name)
        term = json.loads(payload)
        if "parent" in term:
            parents[axis, name] = (axis, term["parent"])
        for field, dest in [
            ("measures", "signal_properties"),
            ("parts", "equipment_classes"),
            ("must_have", "signal_properties"),
            ("can_have", "signal_properties"),
            ("cannot_have", "signal_properties"),
        ]:
            targets = term.get(field, [])
            dependencies.extend(
                (name, dest, key)
                for key in ([targets] if isinstance(targets, str) else targets)
            )
    for (axis, name), (_, target) in parents.items():
        dependencies.append((name, axis, target))
    for name, dest, target in dependencies:
        if target not in keys[dest]:
            raise ValueError(f"unknown dependency of {name}: {target}")
    finished = set()
    for start in parents:
        visiting = set()
        cursor = start
        while cursor in parents and cursor not in finished:
            if cursor in visiting:
                raise ValueError(f"cyclic parent at {cursor[1]}")
            visiting.add(cursor)
            cursor = parents[cursor]
        finished.update(visiting)


def reindex(db):
    db.execute("DELETE FROM spelling")
    db.execute("DELETE FROM vocabulary")
    # A pin retains the stored site name if a newer pack changes the proposed one.
    db.execute("""INSERT INTO vocabulary
      SELECT identity,axis,name,json_extract(payload,'$.label'),payload FROM pin""")
    for identity, axis, name, payload in db.execute(
        "SELECT identity,axis,name,payload FROM entry ORDER BY pack"
    ):
        term = json.loads(payload)
        db.execute(
            "INSERT OR IGNORE INTO vocabulary VALUES(?,?,?,?,?)",
            (identity, axis, name, term["label"], payload),
        )
    conflict = db.execute(
        "SELECT name FROM vocabulary GROUP BY axis,name HAVING count(*)>1 LIMIT 1"
    ).fetchone()
    if conflict:
        raise ValueError(f"stored term collides with another identity: {conflict[0]}")
    validate_links(db)
    for identity, name, payload in db.execute(
        "SELECT identity,name,payload FROM vocabulary"
    ):
        t = json.loads(payload)
        words = {
            normalized(w)
            for w in (name, t["label"], t.get("display", ""), *t.get("synonyms", []))
            if w
        }
        db.executemany(
            "INSERT OR IGNORE INTO spelling VALUES(?,?)",
            ((w, identity) for w in words if w),
        )
    # Preserve the new label for exact evidence matches after an upgrade to a pinned term.
    for identity, payload in db.execute(
        "SELECT e.identity,e.payload FROM entry e JOIN pin USING(identity)"
    ):
        db.execute(
            "INSERT OR IGNORE INTO spelling VALUES(?,?)",
            (normalized(json.loads(payload)["label"]), identity),
        )
    rank(db)


def refresh(db, root, selected, grants, validate):
    desired = set(selected)
    if len(desired) != len(selected):
        raise ValueError("duplicate pack selection")
    dirty = False
    total = 0
    core = regular(ROOT / "ont-001.json", MAX_FILE)
    for pack in ["@core", *sorted(desired)]:
        raw = core if pack == "@core" else regular(pack_path(root, pack), MAX_FILE)
        total += len(raw)
        if total > MAX_SELECTION:
            raise ValueError("selected packs exceed total byte budget")
        digest = hashlib.sha256(raw).hexdigest()
        if db.execute("SELECT digest FROM pack WHERE id=?", (pack,)).fetchone() == (
            digest,
        ):
            continue
        db.execute("DELETE FROM pack WHERE id=?", (pack,))
        db.execute("INSERT INTO pack VALUES(?,?)", (pack, digest))
        if pack == "@core":
            load_core(db, raw)
        else:
            for axis, name, t in admit(raw, pack, validate, grants):
                put(db, pack, axis, name, t)
        dirty = True
    for (pack,) in db.execute("SELECT id FROM pack").fetchall():
        if not pack.startswith("@") and pack not in desired:
            db.execute("DELETE FROM pack WHERE id=?", (pack,))
            dirty = True
    if dirty:
        reindex(db)
    return dirty


def rank(db):
    db.execute("DELETE FROM hits")
    db.execute("DELETE FROM proposal")
    frequency = collections.Counter()
    used = set()
    for tag, axis in db.execute("SELECT tag,axis FROM evidence"):
        approved = db.execute("SELECT identity FROM approval WHERE tag=? AND axis=?", (tag, axis)).fetchone()
        if approved:
            frequency[approved[0]] += 1
            used.add(approved[0])
            continue
        tokens = normalized(tag).split()
        exact = " ".join(tokens)

        def candidates(phrases):
            slots = ",".join("?" for _ in phrases)
            query = (
                "SELECT DISTINCT s.identity FROM spelling s JOIN vocabulary v USING(identity) "
                f"WHERE s.word IN ({slots}) AND (?='' OR v.axis=?)"
            )
            return {row[0] for row in db.execute(query, (*phrases, axis, axis))}

        matches = candidates([exact])
        if not matches:
            phrases = {
                " ".join(tokens[i:j])
                for i in range(len(tokens))
                for j in range(i + 1, min(i + 12, len(tokens)) + 1)
            }
            if phrases:
                matches = candidates(sorted(phrases))
        if matches:
            frequency.update(matches)
            if len(matches) == 1:
                used.update(matches)
            else:
                db.execute("INSERT INTO proposal VALUES(?,?)", (tag, axis))
        else:
            db.execute("INSERT INTO proposal VALUES(?,?)", (tag, axis))
    db.executemany("INSERT INTO hits VALUES(?,?)", frequency.items())
    db.executemany(
        """INSERT OR IGNORE INTO pin SELECT identity,axis,name,payload FROM vocabulary
                    WHERE identity=? AND json_extract(payload,'$.source') != 'core'""",
        ((i,) for i in used),
    )


def import_evidence(db, content):
    data = content.decode("utf-8-sig")
    lines = io.StringIO(data, newline="")
    if not lines.readline().startswith("kyubi_mapping_schema,"):
        lines.seek(0)
    reader = csv.DictReader(lines)
    fields = {
        "equipment_class": "equipment_classes",
        "signal_property": "signal_properties",
        "uom": "units",
        "tag_name": "",
        "name": "",
        "tag": "",
        "address": "",
    }
    if not reader.fieldnames or not fields.keys() & set(reader.fieldnames):
        raise ValueError("expected a mapping CSV or tag/name column")
    db.execute("DELETE FROM evidence")
    for row in reader:
        for field, axis in fields.items():
            tag = (row.get(field) or "").strip()
            if not tag:
                continue
            if (
                len(tag) > 512
                or len(normalized(tag).split()) > 64
                or any(ord(c) < 32 for c in tag)
            ):
                raise ValueError("invalid tag evidence")
            db.execute("INSERT OR IGNORE INTO evidence VALUES(?,?)", (tag, axis))
    rank(db)


def approve(db, tag, axis, name):
    if axis not in AXES or not KEY.fullmatch(name):
        raise ValueError("invalid site kind axis or stored name")
    if not db.execute(
        "SELECT 1 FROM proposal WHERE tag=? AND axis IN ('',?)", (tag, axis)
    ).fetchone():
        raise ValueError("no unmatched tag for that proposal")
    site = db.execute("SELECT value FROM setting WHERE key='site'").fetchone()[0]
    term = dict(
        source="site-authored",
        source_iri=f"urn:kyubi:site:{site}:{uuid.uuid4().hex}",
        licence="site-owned",
        source_version="1",
        kind=axis,
        label=tag,
    )
    if axis == "units":
        term.update(code=name, display=tag)
    else:
        term.update(name=name, description=tag)
    db.execute("INSERT OR IGNORE INTO pack VALUES('@site','local')")
    put(db, "@site", axis, name, term)
    db.execute(
        "INSERT OR REPLACE INTO approval SELECT tag,axis,? FROM proposal WHERE tag=? AND axis IN ('',?)",
        (compact([term["source"], term["source_iri"]]), tag, axis),
    )
    reindex(db)


def ranked(db, query=None, limit=100):
    if not 1 <= limit <= 1000:
        raise ValueError("limit must be between 1 and 1000")
    word = normalized(query or "")
    if query is not None and not word:
        raise ValueError("search needs a word")
    if query is None:
        clause = "JOIN hits h USING(identity)"
        args = (limit,)
    else:
        clause = """LEFT JOIN hits h USING(identity) WHERE v.identity IN
                  (SELECT identity FROM spelling WHERE word>=? AND word<?)"""
        args = (word, word + chr(0x10FFFF), limit)
    return db.execute(
        "SELECT v.name,v.label,v.axis,coalesce(h.hits,0),v.identity FROM vocabulary v "
        + clause
        + " ORDER BY 4 DESC,v.label,v.identity LIMIT ?",
        args,
    ).fetchall()


def atomic(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        name = Path(tmp.name)
        try:
            tmp.write(data)
            tmp.flush()
            os.fsync(tmp.fileno())
        except BaseException:
            tmp.close()
            name.unlink(missing_ok=True)
            raise
    try:
        os.replace(name, path)
    finally:
        name.unlink(missing_ok=True)


def toml_value(value):
    """Encode the scalar, list and table types used by the dictionary grammar."""
    if isinstance(value, dict):
        return (
            "{"
            + ", ".join(compact(k) + " = " + toml_value(v) for k, v in value.items())
            + "}"
        )
    if isinstance(value, list):
        return "[" + ", ".join(map(toml_value, value)) + "]"
    return compact(value)


def projection(db):
    """Build the dictionary at setup time. Include dependencies of active rules."""
    config = tomllib.loads(
        (ROOT.parent / "context" / "dictionary" / "ont-001.toml").read_text(
            encoding="utf8"
        )
    )
    # A projected site dictionary is standalone. Preserve the base spelling index in it.
    if "base_language" in config:
        folder = config.pop("language_folder")
        tag = config.pop("base_language")
        path = ROOT.parent / "context" / "dictionary" / folder / (tag + ".toml")
        language = tomllib.loads(path.read_text(encoding="utf8"))
        if (language["language"], language["dictionary"]) != (tag, config["id"]):
            raise ValueError(f"language file {path} does not match the selected dictionary")
        for axis in ("equipment_classes", "signal_properties", "units"):
            terms = {row["id"]: row for row in config[axis]}
            for entry in language[axis]:
                term = terms[entry["id"]]
                if axis == "units":
                    term["display"] = entry["display"]
                    continue
                aliases = list(entry.get("synonyms", []))
                if entry["label"] != term["name"]:
                    aliases.append(entry["label"])
                if aliases:
                    term["synonyms"] = aliases
    core = {
        axis: {item.get("name", item.get("code")) for item in config.get(axis, [])}
        for axis in AXES
    }
    reserved = {
        axis: {
            word.casefold()
            for t in config.get(axis, [])
            for word in [
                t.get("name", ""),
                t.get("code", ""),
                t.get("display", ""),
                *t.get("synonyms", []),
            ]
        }
        for axis in AXES
    }
    verbs = {v["action"]: v["text"] for v in config["grammar"]["verbs"]}
    letter_set = {
        t["isa_letter"] for t in config["signal_properties"] if t.get("isa_letter")
    }
    pending = list(
        db.execute("""SELECT axis,name,payload FROM vocabulary
        WHERE json_extract(payload,'$.source')!='core' AND
        (identity IN (SELECT identity FROM pin JOIN hits USING(identity))
         OR identity IN (SELECT identity FROM entry WHERE pack='@site'))
        ORDER BY axis,name""")
    )
    done = set()
    while pending:
        axis, name, payload = pending.pop()
        if axis == "context_terms" or (axis, name) in done:
            continue
        done.add((axis, name))
        term = json.loads(payload)
        if name.casefold() in reserved[axis]:
            raise ValueError(
                f"stored name conflicts with core or site spelling: {name}"
            )
        reserved[axis].add(name.casefold())
        if axis == "units":
            display = term["display"].strip()
            fields = {
                "code": name,
                "display": display
                if display.casefold() not in reserved[axis]
                else name,
            }
            reserved[axis].add(fields["display"].casefold())
        else:
            fields = {"name": name, "description": term["description"].strip()}
            synonyms = []
            for word in [term["label"], *term.get("synonyms", [])]:
                word = word.strip()
                if word and word.casefold() not in reserved[axis]:
                    synonyms.append(word)
                    reserved[axis].add(word.casefold())
            if synonyms:
                fields["synonyms"] = synonyms
            letter = term.get("isa_letter")
            if letter:
                if axis != "signal_properties" or letter in letter_set:
                    raise ValueError(f"conflicting classification letter: {letter}")
                letter_set.add(letter)
                fields["isa_letter"] = letter

        def dependency(target_axis, target):
            if target not in core[target_axis] and (target_axis, target) not in done:
                row = db.execute(
                    "SELECT axis,name,payload FROM vocabulary WHERE axis=? AND name=?",
                    (target_axis, target),
                ).fetchone()
                if not row:
                    raise ValueError(
                        f"unknown {target_axis} dependency of {name}: {target}"
                    )
                pending.append(row)

        if term.get("measures"):
            dependency("signal_properties", term["measures"])
            fields["measures"] = term["measures"]
        for key, action, target_axis in [
            ("parent", "parent", axis),
            ("parts", "part", "equipment_classes"),
            ("must_have", "required", "signal_properties"),
            ("can_have", "allowed", "signal_properties"),
            ("cannot_have", "forbidden", "signal_properties"),
        ]:
            targets = term.get(key, [])
            for target in [targets] if isinstance(targets, str) else targets:
                dependency(target_axis, target)
                config["sentences"].append(f"{name} {verbs[action]} {target}")
        config[axis].append(fields)
    return (
        "\n".join(compact(k) + " = " + toml_value(v) for k, v in config.items()) + "\n"
    ).encode()


def activate(db, site):
    # Serialize publication with every writer. A stopped publisher can be retried with sync.
    db.execute("BEGIN IMMEDIATE")
    try:
        pending = db.execute(
            "SELECT value FROM setting WHERE key='pending_dictionary'"
        ).fetchone()
        if pending:
            atomic(site / "dictionary" / "active.toml", pending[0])
            db.execute("DELETE FROM setting WHERE key='pending_dictionary'")
        db.commit()
    except BaseException:
        db.rollback()
        raise
