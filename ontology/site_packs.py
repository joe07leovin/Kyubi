"""Provision a site vocabulary and publish its active Kyubi dictionary. Python 3.11+."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import sys
import tomllib

from pack_format import (
    AXES,
    KEY,
    MAX_FILE,
    ROOT,
    discover,
    permitted,
    regular,
    validator,
)
from site_catalog import (
    activate,
    approve,
    atomic,
    compact,
    connect,
    import_evidence,
    projection,
    ranked,
    refresh,
)


def settings(site):
    return (
        "\n[dictionary]\ndirectory = "
        + compact(str((site / "dictionary").resolve()))
        + '\npacks = ["ONT-001"]\n'
    )


def bootstrap(config, site):
    """Add the dictionary to the installer's new, unpublished configuration candidate."""
    raw = regular(config, MAX_FILE)
    current = tomllib.loads(raw.decode("utf-8-sig"))
    expected = tomllib.loads(settings(site))["dictionary"]
    if "dictionary" in current:
        if current["dictionary"] != expected:
            raise ValueError(
                "existing dictionary selection differs; use the reviewed configuration flow"
            )
        return
    atomic(config, raw + settings(site).encode())


def promote(db, name, directory):
    if directory.exists():
        raise ValueError("promotion requires a new folder")
    if not KEY.fullmatch(directory.name):
        raise ValueError("invalid destination pack identifier")
    found = db.execute(
        "SELECT axis,payload FROM entry WHERE pack='@site' AND name=?", (name,)
    ).fetchone()
    if not found:
        raise ValueError("no approved site kind with that name")
    axis, payload = found
    pack = {k: [] for k in AXES}
    pack.update(id=directory.name, version="1")
    pack[axis].append(json.loads(payload))
    directory.mkdir()
    try:
        atomic(directory / "pack.json", (compact(pack) + "\n").encode())
    except BaseException:
        directory.rmdir()
        raise


def process(args):
    if args.action == "available":
        return discover(args.root)
    site = args.site.resolve()
    db = connect(site)
    try:
        db.execute("BEGIN IMMEDIATE")
        raw = regular(ROOT / "approved-provenance.sha256", MAX_FILE)
        fingerprint = hashlib.sha256(raw).hexdigest()
        previous = db.execute("SELECT value FROM setting WHERE key='rights'").fetchone()
        grants = set(raw.decode("ascii").splitlines())
        if previous != (fingerprint,):
            for (payload,) in db.execute("SELECT payload FROM pin"):
                if not permitted(json.loads(payload), grants):
                    raise ValueError("licence hold on a previously used site term")
            db.execute("UPDATE pack SET digest='' WHERE id!='@site'")
        current = [
            row[0]
            for row in db.execute(
                "SELECT id FROM pack WHERE id NOT LIKE '@%' ORDER BY id"
            )
        ]
        if args.action in ("setup", "sync") or previous != (fingerprint,):
            ids = args.packs if args.action == "setup" else current
            refresh(db, args.root, ids, grants, validator())
            db.execute(
                "INSERT OR REPLACE INTO setting VALUES('rights',?)", (fingerprint,)
            )
        supplied = getattr(args, "tags", None)
        prior = db.execute(
            "SELECT value FROM setting WHERE key='evidence_path'"
        ).fetchone()
        evidence = (
            supplied.resolve()
            if supplied
            else Path(prior[0])
            if prior
            else site.parent / "mapping.csv"
        )
        evidence_changed = False
        if supplied or evidence.is_file():
            content = regular(evidence, MAX_FILE)
            digest = hashlib.sha256(content).hexdigest()
            stored = db.execute(
                "SELECT value FROM setting WHERE key='evidence_hash'"
            ).fetchone()
            if stored != (digest,):
                import_evidence(db, content)
                db.execute(
                    "INSERT OR REPLACE INTO setting VALUES('evidence_hash',?)",
                    (digest,),
                )
                evidence_changed = True
            db.execute(
                "INSERT OR REPLACE INTO setting VALUES('evidence_path',?)",
                (str(evidence),),
            )
        if args.action in ("setup", "sync"):
            result = settings(site)
        elif args.action == "approve":
            approve(db, args.tag, args.axis, args.name)
            result = args.name
        elif args.action == "promote":
            promote(db, args.name, args.folder)
            result = str(args.folder)
        elif args.action == "kind-proposals":
            result = list(db.execute("SELECT tag,axis FROM proposal ORDER BY tag,axis"))
        else:
            result = ranked(db, getattr(args, "query", None), args.limit)
        if (
            args.action in ("setup", "sync", "approve")
            or evidence_changed
            or previous != (fingerprint,)
        ):
            db.execute(
                "INSERT OR REPLACE INTO setting VALUES('pending_dictionary',?)",
                (projection(db),),
            )
        db.commit()
        activate(db, site)
        if getattr(args, "new_config", None):
            bootstrap(args.new_config, site)
        return result
    finally:
        db.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--site", type=Path, help="site-owned vocabulary state directory"
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=ROOT / "packs",
        help="installed sector pack folders",
    )
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("available")
    setup = actions.add_parser("setup")
    setup.add_argument(
        "--packs",
        nargs="*",
        default=None,
        help="replace selection (empty selects core and site kinds)",
    )
    setup.add_argument(
        "--new-config",
        type=Path,
        help="attach dictionary to an installer-owned candidate",
    )
    for p in (setup, actions.add_parser("sync")):
        p.add_argument(
            "--tags", type=Path, help="replace evidence from a real mapping or tag CSV"
        )
    for p in (actions.add_parser("list"), actions.add_parser("search")):
        p.add_argument("--limit", type=int, default=100)
        if p.prog.endswith("search"):
            p.add_argument("query")
    actions.add_parser("kind-proposals")
    a = actions.add_parser("approve")
    a.add_argument("tag")
    a.add_argument("axis", choices=AXES)
    a.add_argument("name")
    a = actions.add_parser("promote")
    a.add_argument("name")
    a.add_argument("folder", type=Path)
    args = parser.parse_args()
    if args.action != "available" and not args.site:
        parser.error("--site is required")
    if args.action == "setup" and args.packs is None:
        args.packs = os.environ.get("KYUBI_SECTOR_PACKS", "").replace(",", " ").split()
    try:
        result = process(args)
        print(
            result
            if isinstance(result, str)
            else json.dumps(result, ensure_ascii=True, indent=2)
        )
    except (OSError, ValueError, RecursionError, sqlite3.Error) as exc:
        parser.exit(1, f"sector packs: {exc}\n")


if __name__ == "__main__":
    main()
