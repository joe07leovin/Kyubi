"""Disposable source-v4 conformance adapter; not a production HTTP/PLC driver."""
import json
import os
import sys
import time
import urllib.error

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
mode = sys.argv[1]
# Keep HTTP initialization out of unrelated identity/security startup tests.
assert mode == "network" or "urllib.request" not in sys.modules
requirements = [{"field": "token", "purpose": "token", "value_max_bytes": 512}]
settings = None
channels = []
token = None

def read_endpoint():
    if mode != "network":
        return 42
    import urllib.request
    # Loopback test server only; never use fixture credentials on an external host.
    endpoint = settings["values"]["endpoint"]
    if not endpoint.startswith("http://127.0.0.1:"):
        raise ValueError("not a loopback fixture")
    request = urllib.request.Request(endpoint, headers={"Authorization": "Bearer " + token})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=2) as reply:
        return int(reply.read(64))

for line in sys.stdin:
    request = json.loads(line)
    operation = request["operation"]
    kind = operation["kind"]
    assert request["version"] == 4
    # Host must keep its environment references out of the child environment.
    assert "KYUBI_CREDENTIAL_FIXTURE" not in os.environ
    if kind == "describe":
        result = {"kind": "described", "id": "credential-source-fixture", "version": "2.0.0",
                  "capabilities": ["read"], "protocols": [{"namespace": "fixture"}],
                  "credentials": requirements}
        if mode == "identity":
            result["id"] = "wrong-identity"
        if mode == "declarations":
            result["credentials"] = []
    elif kind == "open":
        if "KYUBI_TEST_OPEN_MARKER" in os.environ:
            with open(os.environ["KYUBI_TEST_OPEN_MARKER"], "x", encoding="utf-8") as output:
                output.write("open received")
        settings = operation["settings"]
        channels = operation["channels"]
        assert settings["values"]["token"] == "env:KYUBI_CREDENTIAL_FIXTURE"
        assert set(operation["credentials"]) == {"token"}
        token = operation["credentials"]["token"]
        if mode == "stall":
            time.sleep(60)
        if mode != "network" and token != "fixture-r4-token-value-for-conformance":
            result = {"kind": "failed", "reason": "authentication"}
        else:
            try:
                read_endpoint()
                result = {"kind": "opened", "link": "up"}
            except urllib.error.HTTPError:
                result = {"kind": "failed", "reason": "authentication"}
            except Exception:
                result = {"kind": "failed", "reason": "unreachable"}
    elif kind == "read":
        try:
            value = read_endpoint()
            result = {"kind": "read", "samples": [{"channel": channels[0],
                "payload": list(value.to_bytes(8, "big")), "source_time_ms": None,
                "quality": 1, "status": 0}]}
        except urllib.error.HTTPError:
            result = {"kind": "failed", "reason": "authentication"}
        except Exception:
            result = {"kind": "failed", "reason": "disconnected"}
    elif kind == "close":
        token = None
        result = {"kind": "closed"}
    else:
        result = {"kind": "failed", "reason": "unsupported"}
    print(json.dumps({"version": 4, "request_id": request["request_id"], "result": result}), flush=True)
    if kind == "close":
        break
