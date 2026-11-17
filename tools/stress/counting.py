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
            "sent": "channel TEXT, value TEXT, time_ms INTEGER",
            "sealed": "sequence INTEGER UNIQUE, channel TEXT, value TEXT",
            "delivered": "sequence INTEGER, stamp TEXT",
            "records": "sequence INTEGER UNIQUE, kind TEXT",
            "gaps": "sequence INTEGER UNIQUE, channel TEXT, start_ms INTEGER, end_ms INTEGER",
            "gap_bounds": "sequence INTEGER UNIQUE, channel TEXT, lower_ordinal INTEGER, upper_ordinal INTEGER",
        }.items():
            # Only these immutable internal identifiers, never input names, enter SQL.
            self.db.execute(f"CREATE TABLE {table} (ordinal INTEGER PRIMARY KEY, {columns})")
        self.db.execute("CREATE INDEX sent_key ON sent(channel,value)")
        self.db.execute("CREATE INDEX sealed_key ON sealed(channel,value)")
        self.db.execute("CREATE INDEX sealed_channel_order ON sealed(channel,sequence)")
        self.db.execute("CREATE INDEX delivered_key ON delivered(sequence)")
        self.db.execute("CREATE INDEX gap_order ON gap_bounds(channel,lower_ordinal,upper_ordinal)")

    def insert(self, table, row):
        self.total += 1
        if self.total > self.maximum:
            raise RuntimeError("Counting record budget exhausted; evidence kept")
        statements = {
            "sent": "INSERT INTO sent(channel,value,time_ms) VALUES (?,?,?)",
            "sealed": "INSERT INTO sealed(sequence,channel,value) VALUES (?,?,?)",
            "delivered": "INSERT INTO delivered(sequence,stamp) VALUES (?,?)",
            "records": "INSERT INTO records(sequence,kind) VALUES (?,?)",
            "gaps": "INSERT INTO gaps(sequence,channel,start_ms,end_ms) VALUES (?,?,?,?)",
        }
        self.db.execute(statements[table], row)

    def sent(self, row):
        if (set(row) - {"channel", "value", "replayed", "time_ms"} or not isinstance(row["channel"], str)
                or not row["channel"] or type(row.get("replayed", False)) is not bool
                or ("time_ms" in row and type(row["time_ms"]) is not int)):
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
            self.insert("sent", (*key, row.get("time_ms")))

    @staticmethod
    def key(value):
        return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)

    def sealed(self, row):
        self.insert("records", (row["record"], row["kind"]))
        if row["kind"] == "reading":
            self.insert("sealed", (row["record"], row["name"], self.key(row["value"])))
        elif row["kind"] == "gap":
            start, end = row["last_seen_ms"], row["time_ms"]
            if type(start) is not int or type(end) is not int:
                raise ValueError("Invalid sealed gap clock metadata")
            self.insert("gaps", (row["record"], row["name"], start, end))

    def delivered(self, row):
        value = row.get(self.repeat_field)
        self.insert("delivered", (row["sequence"], self.key(value) if value is not None else None))

    def bound_gaps(self):
        """One indexed row per sealed gap, bounded by the existing record budget.

        Reading order chooses each anchor; its unique witnessed value supplies
        send order. An unwitnessed/ambiguous anchor cannot excuse loss. An open
        edge extends only to the start/end of the captured sent ledger.
        """
        self.db.execute("DELETE FROM gap_bounds")
        self.db.execute("""
            INSERT INTO gap_bounds(sequence,channel,lower_ordinal,upper_ordinal)
            SELECT g.sequence,g.channel,
              CASE WHEN EXISTS(SELECT 1 FROM sealed l WHERE l.channel=g.channel AND l.sequence<g.sequence)
                THEN (SELECT CASE WHEN count(*)=1 THEN min(s.ordinal) END FROM sent s
                      WHERE s.channel=g.channel AND s.value=(SELECT l.value FROM sealed l
                        WHERE l.channel=g.channel AND l.sequence<g.sequence ORDER BY l.sequence DESC LIMIT 1))
                ELSE 0 END,
              CASE WHEN EXISTS(SELECT 1 FROM sealed l WHERE l.channel=g.channel AND l.sequence>g.sequence)
                THEN (SELECT CASE WHEN count(*)=1 THEN min(s.ordinal) END FROM sent s
                      WHERE s.channel=g.channel AND s.value=(SELECT l.value FROM sealed l
                        WHERE l.channel=g.channel AND l.sequence>g.sequence ORDER BY l.sequence LIMIT 1))
                ELSE (SELECT coalesce(max(ordinal),0)+1 FROM sent) END
            FROM gaps g
        """)

    def compare(self, source_repeats=False, destination_repeats=False, producer_replays=False, claimed_sent=None):
        self.bound_gaps()
        self.db.commit()
        counts = {}
        for table in ("sent", "sealed", "delivered"):
            counts[table] = self.db.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
        counts["delivered"] = self.db.execute("SELECT count(*) FROM delivered d JOIN sealed l ON l.sequence=d.sequence").fetchone()[0]
        # A producer ledger itself must have unique event keys, or loss is not decidable.
        ambiguous = self.db.execute("SELECT count(*) FROM (SELECT 1 FROM sent GROUP BY channel,value HAVING count(*)>1)").fetchone()[0]
        lost_seal = self.db.execute("SELECT count(*) FROM sent s WHERE NOT EXISTS (SELECT 1 FROM sealed l WHERE l.channel=s.channel AND l.value=s.value)").fetchone()[0]
        # Possible loss is between neighbouring sealed values in this channel's
        # order, not between clocks. Compare send ordinals, never numeric values.
        declared = self.db.execute("SELECT count(*) FROM sent s WHERE NOT EXISTS (SELECT 1 FROM sealed l WHERE l.channel=s.channel AND l.value=s.value) AND EXISTS (SELECT 1 FROM gap_bounds g WHERE g.channel=s.channel AND s.ordinal>g.lower_ordinal AND s.ordinal<g.upper_ordinal)").fetchone()[0]
        empty_gaps = self.db.execute("SELECT count(*) FROM gap_bounds g WHERE g.lower_ordinal IS NOT NULL AND g.upper_ordinal IS NOT NULL AND g.lower_ordinal<=g.upper_ordinal AND NOT EXISTS (SELECT 1 FROM sent s WHERE s.channel=g.channel AND s.ordinal>g.lower_ordinal AND s.ordinal<g.upper_ordinal)").fetchone()[0]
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
                      lost=lost_seal - declared + lost_delivery, lost_before_seal=lost_seal,
                      declared_lost=declared, silently_lost=lost_seal - declared + lost_delivery,
                      sealed_gaps=self.db.execute("SELECT count(*) FROM gaps").fetchone()[0],
                      gaps_covering_no_sent=empty_gaps,
                      lost_after_seal=lost_delivery, doubled=duplicates + repeats,
                      source_repeats=duplicates, destination_repeats=repeats,
                      producer_replays=self.sent_replays, sent_attempts=counts["sent"] + self.sent_replays,
                      changed_repeats=changed_repeats,
                      unique_at_destination=self.db.execute("SELECT count(DISTINCT d.sequence) FROM delivered d JOIN sealed l ON l.sequence=d.sequence").fetchone()[0],
                      out_of_order=order, unexpected=unexpected, unknown_receipts=unknown_receipts, ambiguous_sent=ambiguous)
        result["passed"] = not (result["silently_lost"] or order or unexpected or unknown_receipts or ambiguous
                                or (duplicates and not source_repeats) or (repeats and not destination_repeats) or changed_repeats)
        result["passed"] &= not self.sent_replays or producer_replays
        if claimed_sent is not None:
            result["claimed_sent"] = claimed_sent
            result["passed"] &= claimed_sent == result["sent_attempts"]
        return result

    def close(self):
        self.db.close()

    def missing(self):
        """One bounded streamed explanation per absent reading, never a result array."""
        self.bound_gaps()
        query = "SELECT s.channel,s.value,s.time_ms,(SELECT g.sequence FROM gap_bounds g WHERE g.channel=s.channel AND s.ordinal>g.lower_ordinal AND s.ordinal<g.upper_ordinal ORDER BY g.sequence LIMIT 1) FROM sent s WHERE NOT EXISTS (SELECT 1 FROM sealed l WHERE l.channel=s.channel AND l.value=s.value) ORDER BY s.ordinal"
        for channel, value, clock, gap in self.db.execute(query):
            if self.guard:
                self.guard()
            yield dict(channel=channel, value=json.loads(value), time_ms=clock,
                       gap_record=gap, classification="declared" if gap is not None else "silent")

    def head(self):
        return self.db.execute("SELECT coalesce(max(sequence),0) FROM records").fetchone()[0]

    def initial_ready(self, readings, channels, through=None, since=0):
        """Check a sealed range; old epochs cannot establish restart readiness."""
        total, distinct = self.db.execute(
            "SELECT count(*),count(DISTINCT channel) FROM sealed WHERE sequence>? AND sequence<=?",
            (since, self.head() if through is None else through,)).fetchone()
        return total >= readings and distinct >= channels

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
