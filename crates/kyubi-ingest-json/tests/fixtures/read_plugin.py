"""Stdlib-only cross-language fixture; never polls, writes or owns an outbox."""
import json
import os
import sys
import time

request = json.load(sys.stdin)
mode = request["params"].get("mode", "normal")
if mode == "timeout":
    time.sleep(30)
if mode == "overflow":
    sys.stdout.write("x" * request["params"]["bytes"])
    sys.exit(0)
if mode == "fail":
    sys.stderr.write("fixture diagnostic must not appear in host errors")
    sys.exit(1)
if mode == "ambient":
    result = {"secret_present": "KYUBI_PLUGIN_HOST_TEST_SECRET" in os.environ}
elif request["operation"] == "describe":
    result = {"plugin_id": "fixture-vendor", "plugin_version": "1",
              "capabilities": ["plan_read", "decode_page"]}
else:
    result = request["params"]
print(json.dumps({"version": 1, "request_id": "wrong" if mode == "wrong_id" else request["request_id"],
                  "operation": request["operation"], "result": result}, ensure_ascii=False))
