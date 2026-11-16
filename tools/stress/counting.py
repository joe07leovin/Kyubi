"""Bounded on-disk comparison of independent sent, sealed and delivered evidence."""
import json
import sqlite3


class Ledger:
    def __init__(self, path, maximum, repeat_field=None, channel_limit=None, guard=None):
        self.db = sqlite3.connect(path)
        self.maximum = maximum
        self.total = 0
        self.sent_replays = 0
        self.repeat_field = repeat_field
        self.channel_limit, self.guard = channel_limit, guard
        for table, columns in {
            "sent": "channel TEXT, value TEXT",
            "sealed": "sequence INTEGER UNIQUE, channel TEXT, value TEXT",
            "delivered": "sequence INTEGER, stamp TEXT",
            "records": "sequence INTEGER UNIQUE, kind TEXT",
        }.items():
            # Only these immutable internal identifiers, never input names, enter SQL.
            self.db.execute(f"CREATE TABLE {table} (ordinal INTEGER PRIMARY KEY, {columns})")
        self.db.execute("CREATE INDEX sent_key ON sent(channel,value)")
        self.db.execute("CREATE INDEX sealed_key ON sealed(channel,value)")
        self.db.execute("CREATE INDEX delivered_key ON delivered(sequence)")

    def insert(self, table, row):
        self.total += 1
        if self.total > self.maximum:
            raise RuntimeError("Counting record budget exhausted; evidence kept")
        statements = {
            "sent": "INSERT INTO sent(channel,value) VALUES (?,?)",
            "sealed": "INSERT INTO sealed(sequence,channel,value) VALUES (?,?,?)",
            "delivered": "INSERT INTO delivered(sequence,stamp) VALUES (?,?)",
            "records": "INSERT INTO records(sequence,kind) VALUES (?,?)",
        }
        self.db.execute(statements[table], row)

    def sent(self, row):
        if (set(row) - {"channel", "value", "replayed"} or not isinstance(row["channel"], str)
                or not row["channel"] or type(row.get("replayed", False)) is not bool):
            raise ValueError("Invalid simulator sent-ledger record")
        key = (row["channel"], self.key(row["value"]))
        if row.get("replayed", False):
            if not self.db.execute("SELECT 1 FROM sent WHERE channel=? AND value=?", key).fetchone():
                raise ValueError("Producer replay has no independently witnessed first send")
            self.sent_replays += 1
            self.total += 1
            if self.total > self.maximum:
                raise RuntimeError("Counting record budget exhausted; evidence kept")
        else:
            self.insert("sent", key)

    @staticmethod
    def key(value):
        return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)

    def sealed(self, row):
        self.insert("records", (row["record"], row["kind"]))
        if row["kind"] == "reading":
            self.insert("sealed", (row["record"], row["name"], self.key(row["value"])))

    def delivered(self, row):
        value = row.get(self.repeat_field)
        self.insert("delivered", (row["sequence"], self.key(value) if value is not None else None))

    def compare(self, source_repeats=False, destination_repeats=False, producer_replays=False, claimed_sent=None):
        self.db.commit()
        counts = {}
        for table in ("sent", "sealed", "delivered"):
            counts[table] = self.db.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
        counts["delivered"] = self.db.execute("SELECT count(*) FROM delivered d JOIN sealed l ON l.sequence=d.sequence").fetchone()[0]
        # A producer ledger itself must have unique event keys, or loss is not decidable.
        ambiguous = self.db.execute("SELECT count(*) FROM (SELECT 1 FROM sent GROUP BY channel,value HAVING count(*)>1)").fetchone()[0]
        lost_seal = self.db.execute("SELECT count(*) FROM sent s WHERE NOT EXISTS (SELECT 1 FROM sealed l WHERE l.channel=s.channel AND l.value=s.value)").fetchone()[0]
        lost_delivery = self.db.execute("SELECT count(*) FROM sealed l WHERE NOT EXISTS (SELECT 1 FROM delivered d WHERE d.sequence=l.sequence)").fetchone()[0]
        unexpected = self.db.execute("SELECT count(*) FROM sealed l WHERE NOT EXISTS (SELECT 1 FROM sent s WHERE s.channel=l.channel AND s.value=l.value)").fetchone()[0]
        unknown_receipts = self.db.execute("SELECT count(*) FROM delivered d WHERE NOT EXISTS (SELECT 1 FROM records r WHERE r.sequence=d.sequence)").fetchone()[0]
        duplicates = self.db.execute("SELECT coalesce(sum(n-1),0) FROM (SELECT count(*) n FROM sealed GROUP BY channel,value)").fetchone()[0]
        repeats = self.db.execute("SELECT coalesce(sum(n-1),0) FROM (SELECT count(*) n FROM delivered GROUP BY sequence)").fetchone()[0]
        changed_repeats = self.db.execute("SELECT count(*) FROM (SELECT sequence FROM delivered GROUP BY sequence HAVING count(*)>1 AND (count(stamp)!=count(*) OR count(DISTINCT stamp)!=1))").fetchone()[0]
        order = 0
        for query in (
            "SELECT l.channel,s.ordinal FROM sealed l JOIN sent s ON s.channel=l.channel AND s.value=l.value ORDER BY l.sequence",
            "SELECT l.channel,s.ordinal FROM delivered d JOIN sealed l ON l.sequence=d.sequence JOIN sent s ON s.channel=l.channel AND s.value=l.value ORDER BY d.ordinal",
        ):
            previous = {}
            # Keep the long-run seen index in owned evidence, not system TEMP.
            self.db.execute("CREATE TABLE IF NOT EXISTS seen(channel TEXT, position INTEGER, PRIMARY KEY(channel,position))")
            self.db.execute("DELETE FROM seen")
            for channel, position in self.db.execute(query):
                if self.guard:
                    self.guard()
                if channel not in previous and self.channel_limit is not None and len(previous) >= self.channel_limit:
                    raise RuntimeError("Counting channel budget exceeded")
                fresh = self.db.execute("INSERT OR IGNORE INTO seen VALUES (?,?)", (channel, position)).rowcount
                if fresh:
                    order += int(position < previous.get(channel, position))
                    previous[channel] = position
        result = dict(sent=counts["sent"], in_log=counts["sealed"], at_destination=counts["delivered"],
                      lost=lost_seal + lost_delivery, lost_before_seal=lost_seal,
                      lost_after_seal=lost_delivery, doubled=duplicates + repeats,
                      source_repeats=duplicates, destination_repeats=repeats,
                      producer_replays=self.sent_replays, sent_attempts=counts["sent"] + self.sent_replays,
                      changed_repeats=changed_repeats,
                      unique_at_destination=self.db.execute("SELECT count(DISTINCT d.sequence) FROM delivered d JOIN sealed l ON l.sequence=d.sequence").fetchone()[0],
                      out_of_order=order, unexpected=unexpected, unknown_receipts=unknown_receipts, ambiguous_sent=ambiguous)
        result["passed"] = not (lost_seal or lost_delivery or order or unexpected or unknown_receipts or ambiguous
                                or (duplicates and not source_repeats) or (repeats and not destination_repeats) or changed_repeats)
        result["passed"] &= not self.sent_replays or producer_replays
        if claimed_sent is not None:
            result["claimed_sent"] = claimed_sent
            result["passed"] &= claimed_sent == result["sent_attempts"]
        return result

    def close(self):
        self.db.close()

    def head(self):
        return self.db.execute("SELECT coalesce(max(sequence),0) FROM records").fetchone()[0]

    def prefix_delivered(self, through, kinds):
        placeholders = ",".join("?" for _ in kinds)
        query = f"SELECT count(*),sum(NOT EXISTS (SELECT 1 FROM delivered d WHERE d.sequence=r.sequence)) FROM records r WHERE r.sequence<=? AND r.kind IN ({placeholders})"
        total, missing = self.db.execute(query, (through, *kinds)).fetchone()
        return bool(total) and not missing


class Tail:
    """Only complete bounded lines; retain the offset, not the growing file contents."""
    def __init__(self, path, maximum_line, maximum_lines=None):
        self.path, self.maximum_line, self.offset = path, maximum_line, 0
        self.maximum_lines = maximum_lines

    def read(self):
        if not self.path.exists():
            return
        if self.path.stat().st_size < self.offset:
            raise RuntimeError("Evidence was truncated during the run")
        with self.path.open("rb") as stream:
            stream.seek(self.offset)
            # One finite byte snapshot per poll, never chase a faster live writer.
            head = self.path.stat().st_size
            count = 0
            while stream.tell() < head and (self.maximum_lines is None or count < self.maximum_lines):
                line = stream.readline(min(self.maximum_line + 1, head - stream.tell()))
                if len(line) > self.maximum_line:
                    raise RuntimeError("Evidence line budget exceeded")
                if not line.endswith(b"\n"):
                    return
                self.offset = stream.tell()
                count += 1
                yield json.loads(line)
