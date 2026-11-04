#!/usr/bin/env python3
"""Independent canonical business record code 13 known answers; stdout only."""
import hashlib
import struct

frame = lambda value: struct.pack(">Q", len(value)) + value
text = lambda value: frame(value.encode())
sha = lambda value: hashlib.sha256(value).digest()
previous = sha(frame(b"selvedge.genesis.v1") + text("business-test") + b"\x01")
for seq, (strategy, payload, source_time, operation, kind) in enumerate([
    (0, b'{"id":"WO-1042","status":"Open"}', None, 0, 0),
    (1, b"\x00\xff", 1761739200000, 1, 1),
], 1):
    revision = b"\0" + text("7") if strategy == 0 else b"\1" + sha(payload)
    content = sha(b"selvedge/business-content/v1\0" + bytes([operation, kind]) + frame(payload))
    record = b"\x0d" + b"".join(text(v) for v in ["plant-a", "cmms-1", "work_order", "WO-1042"])
    record += revision + bytes(32)
    record += b"\0" if source_time is None else b"\1" + struct.pack(">q", source_time)
    record += struct.pack(">q", 1761739200001 + seq) + bytes([operation, kind]) + frame(payload) + content
    body = struct.pack(">Q", seq) + previous + record
    digest = sha(frame(b"selvedge.envelope.v1") + body)
    print(f"business_env{seq}", digest.hex())
    print(f"business_stored{seq}", (body + digest).hex())
    previous = digest
