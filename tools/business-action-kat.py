#!/usr/bin/env python3
"""Independent business action audit code 14 vectors; stdout only."""
import hashlib
import struct

def frame(value):
    return struct.pack(">Q", len(value)) + value

def text(value):
    return frame(value.encode())

def sha(value):
    return hashlib.sha256(value).digest()

def reference(kind, sequence):
    return text("action-test") + bytes([kind]) + struct.pack(">Q", sequence)

request = text("one-command")
request += b"".join(text(v) for v in ["site-a", "cmms", "work-order", "17"])
request += b"\0" + text("r1") + text("reschedule") + frame(b"{}")
request += text("requester") + struct.pack(">qqq", 100, 200, 101)
request += text("Reschedule disposable order") + bytes([1]) * 32
approved = reference(4, 1) + text("reviewer") + struct.pack(">q", 110)
approved += bytes([1]) * 32 + reference(1, 7)
rejected = reference(4, 1) + text("gateway") + struct.pack(">q", 110) + bytes([15])
snapshot = request.replace(b"\0" + text("r1"), b"\1" + sha(b"{}"), 1)
previous = sha(frame(b"\x73elvedge.genesis.v1") + text("action-test") + b"\4")
for sequence, event in enumerate([
    b"\1" + request, b"\2" + approved, b"\3" + rejected, b"\1" + snapshot
], 1):
    body = struct.pack(">Q", sequence) + previous + b"\x0e" + event
    digest = sha(frame(b"\x73elvedge.envelope.v1") + body)
    print(f"action_env{sequence}", digest.hex())
    print(f"action_stored{sequence}", (body + digest).hex())
    previous = digest
