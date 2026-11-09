"""Disposable source-v1 fixture: no network, device writes or host persistence."""
import json
import os
import sys
import time

# source-v1 is UTF-8 even when the Windows console code page differs.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
mode = sys.argv[1]
channels = []
for line in sys.stdin:
    request = json.loads(line)
    operation = request["operation"]
    kind = operation["kind"]
    if "KYUBI_TEST_SECRET" in os.environ:
        raise RuntimeError("ambient environment was inherited")
    if kind == "describe":
        result = {"kind": "described", "id": "source-fixture", "version": "1.0.0",
                  "capabilities": ["read", "browse"],
                  "protocols": [{"namespace": "fixture", "code": 4}]}
    elif kind == "open":
        channels = operation["channels"]
        result = {"kind": "opened"}
    elif kind == "browse":
        result = {"kind": "browsed", "channels": channels, "next": None}
    elif kind == "read":
        if mode == "disconnect-once":
            marker = os.environ["KYUBI_TEST_DISCONNECT_MARKER"]
            if not os.path.exists(marker):
                with open(marker, "x", encoding="utf-8") as output:
                    output.write("disposable disconnect")
                sys.exit(0)
        if mode == "stall":
            time.sleep(60)
        channel = dict(channels[0])
        if mode == "unselected":
            channel["address"] = "not-selected"
        if mode == "encoding":
            channel["encoding"] = "i64be"
        payload = [255] * (100000 if mode == "oversize" else 8)
        if mode == "payload":
            payload = [1, 2, 3]
        result = {"kind": "read", "samples": [{"channel": channel, "payload": payload,
                  "source_time_ms": 123, "quality": 1, "status": 0}]}
        if mode == "repeat":
            result["samples"].append({"channel": channel, "payload": [0] * 8,
                                      "source_time_ms": 124, "quality": 1, "status": 0})
    elif kind == "close":
        result = {"kind": "closed"}
    else:
        raise RuntimeError("unexpected operation")
    reply = {"version": 1, "request_id": request["request_id"], "result": result}
    if mode == "correlation" and kind == "read":
        reply["request_id"] += 1
    if mode == "version" and kind == "read":
        reply["version"] = 2
    print(json.dumps(reply, separators=(",", ":")), flush=True)
    if kind == "close":
        if mode == "exit":
            sys.exit(1)
        break
