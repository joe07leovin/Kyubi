"""Disposable source-v3 fixture: no network/device writes; optional TEMP setup effect."""
import json
import os
import sys
import time

# source-v3 is UTF-8 even when the Windows console code page differs.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
mode = sys.argv[1]
channels = []
stopped = False
loss_reads = 0
purpose = "collect"
offered = None

# A package that cannot start: it says why on its error output and stops before answering.
if mode == "exit-early":
    sys.stderr.write("the CA file /missing/ca.pem cannot be read\n")
    sys.stderr.flush()
    sys.exit(3)

if delay := os.environ.get("KYUBI_TEST_STARTUP_DELAY_MS"):
    time.sleep(int(delay) / 1000)

if mode == "stops-before-describe":
    # A package that cannot start (a missing library, an unreadable file) says why on its
    # error output only, then stops before it answers.
    sys.stderr.write("cannot open C:\\certs\\ca.pem: access is denied\n")
    sys.stderr.flush()
    sys.exit(7)


def preparation_digest():
    if mode == "capabilities-setup-uncertain":
        import hashlib
        from pathlib import Path
        material = Path(os.environ["KYUBI_ADAPTER_DATA_DIRECTORY"]) / "fixture-preparation"
        if material.exists():
            return hashlib.sha256(material.read_bytes()).hexdigest()
    return "33" * 32

for line in sys.stdin:
    request = json.loads(line)
    operation = request["operation"]
    kind = operation["kind"]
    bad_protocol = False
    if "KYUBI_TEST_SECRET" in os.environ:
        raise RuntimeError("ambient environment was inherited")
    if kind == "describe":
        result = {"kind": "described", "id": "source-fixture", "version": "1.0.0",
                  "capabilities": ((["read", "browse", "history", "setup"] + (["subscribe"] if mode.startswith("capabilities-events") else [])) if mode.startswith("capabilities") else ["read", "browse"]),
                  "protocols": [{"namespace": "fixture"}]}
        if mode.startswith("position-") or mode == "capabilities-events-position":
            result["capabilities"].append("sealed_through")
    elif kind == "peer_versions":
        result = {"kind":"peer_versions", "versions":[{"label":"source-position", "version":"1"}]}
    elif kind == "sealed_through":
        if offered != operation["token"]:
            raise RuntimeError("unoffered position")
        offered = None
        result = {"kind":"sealed_through"}
    elif kind == "open":
        channels = operation["channels"]
        purpose = operation.get("purpose", "collect")
        result = {"kind": "opened", "link": "connecting" if mode == "capabilities-events-notices" else "up"}
    elif kind == "browse":
        found = (channels or [{"protocol": {"namespace": "fixture"}, "address": "s=fixture:exact", "encoding": "u64be"}]) if mode.startswith("capabilities") else channels
        if len(sys.argv) > 2 and sys.argv[2] == "channel-options":
            found = [dict(channel, settings={"read_option": ""}) if "settings" not in channel else channel for channel in found]
        result = {"kind": "browsed", "channels": found, "next": None, "complete": True}
        if mode == "capabilities-browse-limited":
            result["complete"] = False
        if mode == "capabilities-browse-contradictory":
            result["next"] = "unexpected-next"
        if mode.startswith("capabilities"):
            result["names"] = [{"channel": channel, "name": "adapter name", "display_name": "Human browse label", "path": ["source folder"], "properties": {"Source type": "fixture scalar"}} for channel in found]
        if mode.startswith("capabilities"):
            for named in result["names"]:
                named["hints"] = {"parent_type": "fixture-machine", "unit": "bar", "range": [-1.5, 100.0]}
        if mode == "capabilities-browse-issues":
            result["issues"] = [
                {"resource": "restricted resource", "address": "opaque:restricted", "reason": "Read access denied"},
                {"resource": "restricted folder", "address": None, "reason": "Discovery access denied"},
            ]
            result["complete"] = False
        if mode == "capabilities-browse-invalid-hints":
            result["names"][0]["hints"]["range"] = [10.0, -10.0]
        if mode == "capabilities-browse-issue-budget":
            result["issues"] = [{"resource": "restricted", "address": None, "reason": "Denied"}] * operation["limit"]
        if mode == "capabilities-invalid-name":
            result["names"][0]["channel"] = dict(found[0], address="unrequested")
    elif kind == "history":
        query = operation["query"]
        if mode == "capabilities-history-stall":
            time.sleep(60)
        channel = query["channel"]
        sample = {"channel": channel, "payload": [0] * 8, "source_time_ms": query["start_ms"], "quality": 1, "status": 0}
        if mode == "capabilities-history-invalid":
            sample["source_time_ms"] = query["end_ms"]
        result = {"kind": "history", "page": {"eligibility": "supported", "samples": [sample], "next": None, "complete": True}}
    elif kind == "validate":
        result = {"kind": "validated", "report": {"summary": "Fixture validation only", "details": [["Scope", "No device mutation"]]}}
    elif kind == "review_setup":
        result = {"kind": "setup_reviewed", "review": {"digest": preparation_digest(), "report": {"summary": "Fixture preparation review", "details": []}}}
    elif kind == "confirm_setup":
        approved = operation["digest"] == preparation_digest()
        if approved and mode == "capabilities-setup-uncertain":
            from pathlib import Path
            material = Path(os.environ["KYUBI_ADAPTER_DATA_DIRECTORY"]) / "fixture-preparation"
            with material.open("ab") as effect:
                effect.write(b"disposable local effect\n")
                effect.flush()
                os.fsync(effect.fileno())
            sys.exit(0)  # Local effect occurred, but its response was lost.
        result = ({"kind": "setup_confirmed", "report": {"summary": "Fixture preparation confirmed", "details": []}}
                  if approved else {"kind": "failed", "reason": "configuration"})
    elif kind == "stop_intake":
        stopped = True
        result = {"kind": "intake_stopped"}
    elif kind == "read" and mode.startswith("capabilities-events"):
        channel = dict(channels[0])
        if mode == "capabilities-events-read-delay" and not stopped:
            from pathlib import Path
            marker = os.environ.get("KYUBI_TEST_READ_STARTED")
            if marker:
                Path(marker).touch()
                release = Path(os.environ["KYUBI_TEST_READ_RELEASE"])
                # Parent owns the overall test deadline and kills this fixture on cancellation.
                while not release.exists():
                    time.sleep(0.001)
            else:
                time.sleep(0.1)
        sample = {"channel": channel, "payload": list((99 if stopped else 7).to_bytes(8, "big")), "source_time_ms": 123, "quality": 1, "status": 0}
        if mode == "capabilities-events-partial" and not stopped:
            loss_reads += 1
            lost = loss_reads in (1, 5)
            reply = {"version":3, "request_id":request["request_id"], "result": {
                "kind":"events", "events": ([{"kind":"loss","cause":1}] if lost else
                    [{"kind":"reading","selected":channel,"sample":sample}]),
                "link":"down" if lost else "up", "finished":False}}
            print(json.dumps(reply),flush=True)
            continue
        if mode == "capabilities-events-outage" and not stopped:
            loss_reads += 1
            if loss_reads <= 20:
                time.sleep(0.02)
                reply = {"version":3,"request_id":request["request_id"],"result":{"kind":"events","events":[{"kind":"loss","cause":2 if loss_reads==1 else 1}],"link":"down","finished":False}}
                print(json.dumps(reply),flush=True)
                continue
        if mode == "capabilities-events-type-change" and not stopped:
            sample["channel"] = dict(channel, encoding="f64be")
            import struct
            sample["payload"] = list(struct.pack(">d", 2.5))
        gap = {"kind": "gap", "channel": channel, "cause": 3, "last_seen_ms": 100, "detected_at_ms": 123}
        events = ([] if stopped else [gap]) + [{"kind": "reading", "selected": channel, "sample": sample}]
        if mode == "capabilities-events-notices" and not stopped:
            events = [
                {"kind": "notice", "notice": {"kind": "server_certificate_rejected", "thumbprint": "11" * 20, "file": "public-certificate.der"}},
                {"kind": "notice", "notice": {"kind": "connection_failure"}},
                {"kind": "notice", "notice": {"kind": "alarm_overflow", "count": 2}},
            ] + events
        if mode == "capabilities-events-foreign-selected":
            events[-1]["selected"] = dict(channel, address="foreign")
        if mode == "capabilities-events-invalid-gap":
            events[0]["cause"] = 255
        result = {"kind": "events", "events": events, "link": "up", "finished": stopped}
        if mode == "capabilities-events-position":
            offered = "drain" if stopped else "first"
            result = {"kind":"positioned", "batch":result, "token":offered}
    elif kind == "read" and mode in ("malformed-once", "wrong-protocol-once", "down-hundred", "crash-always"):
        if mode == "crash-always":
            sys.exit(0)
        marker = os.environ["KYUBI_TEST_DISCONNECT_MARKER"]
        if mode == "down-hundred":
            tries = int(open(marker, encoding="utf-8").read()) if os.path.exists(marker) else 0
            if tries < 100:
                with open(marker, "w", encoding="utf-8") as output:
                    output.write(str(tries + 1))
                result = {"kind":"failed", "reason":"unreachable"}
            else:
                result = {"kind":"read", "samples":[{"channel":channels[0], "payload":[255]*8}]}
        elif not os.path.exists(marker):
            with open(marker, "x", encoding="utf-8") as output:
                output.write("malformed once")
            if mode == "wrong-protocol-once":
                bad_protocol = True
                result = {"kind":"read", "samples":[{"channel":channels[0], "payload":[255]*8}]}
            else:
                result = {"kind":"failed", "reason":"malformed_document"}
        else:
            result = {"kind":"read", "samples":[{"channel":channels[0], "payload":[255]*8}]}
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
        if mode.startswith("position-"):
            result = {"kind":"positioned", "batch":result, "token": {"position-empty": "", "position-control": "bad\n", "position-oversized": "012345678"}[mode]}
        if mode == "repeat":
            result["samples"].append({"channel": channel, "payload": [0] * 8,
                                      "source_time_ms": 124, "quality": 1, "status": 0})
    elif kind == "close":
        result = ({"kind": "failed", "reason": "configuration"}
                  if mode.startswith("capabilities-events") and purpose == "collect" and not stopped
                  else {"kind": "closed"})
    else:
        raise RuntimeError("unexpected operation")
    reply = {"version": 3, "request_id": request["request_id"], "result": result}
    if (mode == "correlation" and kind == "read") or bad_protocol:
        reply["request_id"] += 1
    if mode == "version" and kind == "read":
        reply["version"] = 2
    print(json.dumps(reply, separators=(",", ":")), flush=True)
    if kind == "close":
        if mode == "exit":
            sys.exit(1)
        break
