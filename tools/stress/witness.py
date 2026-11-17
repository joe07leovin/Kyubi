"""Passive bounded JSONL witness for existing Python simulators, not a generator."""
import json
import time


class Witness:
    def __init__(self, path, maximum_bytes):
        self.file = path.open("xb")
        self.maximum, self.bytes = maximum_bytes, 0

    def sent(self, channel, value, replayed=False):
        raw = (json.dumps(dict(channel=channel, value=value, replayed=replayed,
                               time_ms=time.time_ns() // 1_000_000), ensure_ascii=False) + "\n").encode("utf-8")
        if self.bytes + len(raw) > self.maximum:
            raise RuntimeError("Simulator sent-ledger byte budget exhausted")
        self.file.write(raw)
        self.bytes += len(raw)

    def flush(self):
        self.file.flush()

    def close(self):
        self.file.close()
