"""Bounded restart-safe delivery state, never an authoritative business journal."""
import json
import re
import sqlite3
from pathlib import Path
from .contract import submission, identity_digest, _digest, _identity


class OutboxError(Exception):
    """Redacted recovery/admission failure. Pending submissions remain intact."""


def validated_wire(value):
    required = {"version", "scope", "instance", "entity_kind", "external_id", "revision",
                "config_digest", "source_updated_at_ms", "operation", "payload_kind",
                "payload_hex", "content_digest"}
    if not isinstance(value, dict) or set(value) != required or type(value["version"]) is not int or value["version"] != 1:
        raise OutboxError("invalid submission shape")
    rev = value["revision"]
    if not isinstance(rev, dict) or set(rev) != {"strategy", "value"} or rev["strategy"] not in ("native", "content_sha256"):
        raise OutboxError("invalid submission revision")
    raw = value["payload_hex"]
    if not isinstance(raw, str) or len(raw) > 2_097_152 or len(raw) % 2 or any(c not in "0123456789abcdef" for c in raw):
        raise OutboxError("invalid payload hex")
    try:
        actual = submission(scope=value["scope"], instance=value["instance"], entity_kind=value["entity_kind"],
                            external_id=value["external_id"], config_digest=value["config_digest"],
                            revision=rev["value"] if rev["strategy"] == "native" else None,
                            payload=bytes.fromhex(raw), source_updated_at_ms=value["source_updated_at_ms"],
                            operation=value["operation"], payload_kind=value["payload_kind"])
    except (ValueError, TypeError):
        raise OutboxError("invalid submission") from None
    if actual != value:
        raise OutboxError("submission digest mismatch")
    return json.dumps(actual, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()


class Outbox:
    """One page in flight per dataset/instance, bounded bytes and item count.

    SQLite FULL sync + DELETE journal. A separate SQLite exclusive transaction
    fences concurrent local owners on Windows/macOS/Linux. Never delete the
    owner file while running. Network filesystem/distributed leasing unsupported.
    """
    def __init__(self, path, *, scope, instance, max_items=500, max_bytes=33_554_432):
        if type(max_items) is not int or not 1 <= max_items <= 500 or type(max_bytes) is not int or not 1024 <= max_bytes <= 268_435_456:
            raise ValueError("invalid outbox capacity")
        self.scope, self.instance = _identity(scope), _identity(instance)
        self.max_items, self.max_bytes = max_items, max_bytes
        self.owner = None
        self.db = None
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        try:
            self.owner = sqlite3.connect(str(path) + ".owner", timeout=0)
            self.owner.execute("BEGIN EXCLUSIVE")
            self.db = sqlite3.connect(path, timeout=0, isolation_level=None)
            self.db.execute("PRAGMA journal_mode=DELETE")
            self.db.execute("PRAGMA synchronous=FULL")
            self.db.executescript("""
                CREATE TABLE IF NOT EXISTS binding(scope TEXT, instance TEXT, checkpoint TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS page(next_token TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS pending(ordinal INTEGER PRIMARY KEY, identity TEXT UNIQUE NOT NULL,
                    content TEXT NOT NULL, body BLOB NOT NULL, receipt TEXT);
            """)
            existing = self.db.execute("SELECT scope, instance FROM binding").fetchall()
            if not existing:
                self.db.execute("INSERT INTO binding VALUES (?,?,?)", (scope, instance, "null"))
            elif existing != [(scope, instance)]:
                raise OutboxError("outbox belongs to another dataset/instance")
            count, size = self.db.execute("SELECT COUNT(*), COALESCE(SUM(LENGTH(body)),0) FROM pending").fetchone()
            if count > max_items or size > max_bytes:
                raise OutboxError("retained outbox exceeds configured capacity")
        except (sqlite3.Error, OutboxError):
            self.close()
            raise OutboxError("outbox unavailable, already owned, invalid binding or capacity") from None

    def close(self):
        if self.db is not None:
            self.db.close()
            self.db = None
        if self.owner is not None:
            self.owner.close()
            self.owner = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    @property
    def checkpoint(self):
        return json.loads(self.db.execute("SELECT checkpoint FROM binding").fetchone()[0])

    @property
    def has_page(self):
        return self.db.execute("SELECT COUNT(*) FROM page").fetchone()[0] != 0

    def stage(self, values, *, expected_checkpoint, next_token):
        """Atomically retain a whole page before delivery; no cursor advance."""
        token = self._token(next_token)
        # Bound before constructing a serialized list; inputs may be generators.
        bodies, keys, size = [], {}, 0
        for scanned, value in enumerate(values):
            if scanned >= self.max_items:
                raise OutboxError("outbox item capacity exhausted")
            body = validated_wire(value)
            if (value["scope"], value["instance"]) != (self.scope, self.instance):
                raise OutboxError("submission outside outbox scope")
            identity, content = identity_digest(value), value["content_digest"]
            if identity in keys:
                if keys[identity] != content:
                    raise OutboxError("conflicting source revision within page")
                continue
            size += len(body)
            if size > self.max_bytes:
                raise OutboxError("outbox byte capacity exhausted")
            keys[identity] = content
            bodies.append((len(bodies), identity, content, body))
        self.db.execute("BEGIN IMMEDIATE")
        try:
            if self.has_page or self.checkpoint != expected_checkpoint:
                raise OutboxError("unfinished page or stale checkpoint")
            self.db.execute("INSERT INTO page VALUES (?)", (token,))
            self.db.executemany("INSERT INTO pending(ordinal,identity,content,body) VALUES (?,?,?,?)", bodies)
            self.db.execute("COMMIT")
        except BaseException:
            self.db.execute("ROLLBACK")
            raise

    @staticmethod
    def _token(token):
        if token is not None and (not isinstance(token, str) or not 1 <= len(token.encode()) <= 8192):
            raise OutboxError("invalid checkpoint token")
        return json.dumps(token)

    def next_pending(self):
        """At most one bounded body in memory; previously ACKed items are skipped."""
        row = self.db.execute("SELECT identity,content,body FROM pending WHERE receipt IS NULL ORDER BY ordinal LIMIT 1").fetchone()
        return row

    def acknowledge(self, receipt):
        """Only an exact receipt for this retained page can be marked accepted.

        Caller obtains it through authenticated ingress, never from plugin data.
        This check validates receipt shape, not a cryptographic attestation.
        """
        required = {"version", "durable", "identity_digest", "content_digest", "record_ref", "record_hash"}
        if not isinstance(receipt, dict) or set(receipt) != required or type(receipt["version"]) is not int or receipt["version"] != 1 or receipt["durable"] is not True:
            raise OutboxError("invalid durable receipt")
        try:
            identity, content = _digest(receipt["identity_digest"]), _digest(receipt["content_digest"])
            _digest(receipt["record_hash"])
        except (ValueError, TypeError):
            raise OutboxError("invalid durable receipt digest") from None
        reference = receipt["record_ref"]
        if (not isinstance(reference, dict) or set(reference) != {"log", "seq"}
                or not isinstance(reference["log"], str)
                or re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?/raw", reference["log"]) is None
                or type(reference["seq"]) is not int or not 1 <= reference["seq"] < 2**64):
            raise OutboxError("invalid durable record reference")
        old = self.db.execute("SELECT content,receipt FROM pending WHERE identity=?", (identity,)).fetchone()
        if old is None or old[0] != content:
            raise OutboxError("receipt does not belong to this page")
        encoded = json.dumps(receipt, sort_keys=True, separators=(",", ":"))
        if old[1] is not None and old[1] != encoded:
            raise OutboxError("durable receipt changed")
        self.db.execute("UPDATE pending SET receipt=? WHERE identity=?", (encoded, identity))

    def finish(self):
        """Atomically advance the checkpoint and clear only a fully ACKed page."""
        self.db.execute("BEGIN IMMEDIATE")
        try:
            page = self.db.execute("SELECT next_token FROM page").fetchone()
            if page is None or self.db.execute("SELECT COUNT(*) FROM pending WHERE receipt IS NULL").fetchone()[0]:
                raise OutboxError("page not fully acknowledged")
            self.db.execute("UPDATE binding SET checkpoint=?", (page[0],))
            self.db.execute("DELETE FROM pending")
            self.db.execute("DELETE FROM page")
            self.db.execute("COMMIT")
        except BaseException:
            self.db.execute("ROLLBACK")
            raise

    def deliver(self, sender, *, check_cancelled=None):
        """Resume retained bytes; lost replies leave an item ready for retry."""
        if not self.has_page:
            return
        while (row := self.next_pending()) is not None:
            if check_cancelled is not None:
                check_cancelled()
            self.acknowledge(sender.send(row[2]))
        self.finish()
