#!/usr/bin/env python3
"""Independent code 15 codec vectors (not a lifecycle transcript); stdout only."""
import hashlib
import struct

def frame(value):
    return struct.pack(">Q", len(value)) + value

def text(value):
    return frame(value.encode())

def sha(value):
    return hashlib.sha256(value).digest()

def ref(kind, seq):
    return text("execution-test") + bytes([kind]) + struct.pack(">Q", seq)

baseline = ref(1, 7) + struct.pack(">q", 100) + bytes([2]) * 32
baseline += b"\0" + text("r1") + bytes([3]) * 32
confirmation = ref(1, 8) + struct.pack(">q", 115) + bytes([2]) * 32
confirmation += b"\1" + bytes([4]) * 32 + bytes([5]) * 32
prefix = ref(4, 1) + text("gateway") + struct.pack(">q", 120)
events = [b"\1" + ref(4, 2) + baseline]
for outcome in [b"\1\0", b"\1\1" + text("receipt"), b"\2" + text("denied"),
                b"\3", b"\4", b"\5" + text("not-connected")]:
    events.append(b"\2" + ref(4, 3) + outcome)
events.append(b"\3" + ref(4, 4) + confirmation)
previous = sha(frame(b"\x73elvedge.genesis.v1") + text("execution-test") + b"\4")
for seq, event in enumerate(events, 1):
    body = struct.pack(">Q", seq) + previous + b"\x0f" + prefix + event
    digest = sha(frame(b"\x73elvedge.envelope.v1") + body)
    print(f"execution_env{seq}", digest.hex())
    print(f"execution_stored{seq}", (body + digest).hex())
    previous = digest
