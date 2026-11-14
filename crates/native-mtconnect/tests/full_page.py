"""A real native poll must progress past a full sample page containing a hole."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import threading
import tomllib
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[3]
Source = runpy.run_path(str(ROOT / "crates/kyubi-plant-source/tests/probe.py"))["Source"]
simulator = ROOT / "connectors/native-mtconnect/simulate.py"
with patch.object(sys, "argv", [str(simulator)]):
    agent = runpy.run_path(str(simulator))


class FullPage(agent["Agent"]):
    requests = []

    def do_GET(self):
        url = urlsplit(self.path)
        if url.path != "/sample":
            return super().do_GET()
        query = parse_qs(url.query)
        start, count = int(query["from"][0]), int(query["count"][0])
        self.requests.append((start, count))
        first = start + (1 if len(self.requests) == 1 else 0)
        end = first + count
        samples = "".join(f'<Temperature dataItemId="temp" sequence="{seq}" '
                          f'timestamp="2026-01-01T00:00:00Z">{seq}</Temperature>'
                          for seq in range(first, end))
        body = (f'<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2">'
                f'<Header instanceId="7" firstSequence="1" nextSequence="{end}"/>'
                f'<Samples>{samples}</Samples></MTConnectStreams>').encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main(binary, data_env):
    # A smaller reviewed policy reaches the same full-page boundary without
    # exceeding the independent HTTP response byte budget.
    with tempfile.TemporaryDirectory() as directory:
        policy = (ROOT / "connectors/native-mtconnect/policy.toml").read_text()
        policy = policy.replace("pending = 1024", "pending = 8").encode()
        path = Path(directory) / "policy.toml"
        path.write_bytes(policy)
        os.environ[data_env] = json.dumps({"policy.toml": dict(
            path=str(path), sha256=hashlib.sha256(policy).hexdigest(), bytes=len(policy))})
        binary = Path(binary).resolve()
        manifest = tomllib.loads(subprocess.check_output(
            [str(binary), "--package-manifest", binary.name, "0" * 64, str(binary.stat().st_size)],
            text=True))
        server = agent["ThreadingHTTPServer"](("127.0.0.1", 0), FullPage)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        source = None
        try:
            values = {field["id"]: field.get("default", "") for field in manifest["setup"]["fields"]}
            values["endpoint"] = f"http://127.0.0.1:{server.server_port}/"
            channels = tomllib.loads((ROOT / "connectors/native-mtconnect/smoke.toml").read_text())["case"][0]["channels"]
            source = Source(binary, manifest, dict(adapter=manifest["id"], values=values), channels, {})
            initial = source.call(dict(kind="read", limit=8))
            assert initial["kind"] == "events", initial
            full = source.call(dict(kind="read", limit=8))
            assert full["kind"] == "events", full
            assert len(full["events"]) == 8, full
            assert sum(event["kind"] == "loss" for event in full["events"]) == 1, full
            following = source.call(dict(kind="read", limit=8))
            assert following["kind"] == "events", following
            assert FullPage.requests == [(2, 7), (10, 7)], FullPage.requests
            assert all(event["kind"] == "reading" for event in following["events"]), following
        finally:
            if source is not None:
                source.stop()
            server.shutdown()
            thread.join(timeout=5)
            server.server_close()


if __name__ == "__main__":
    main(*sys.argv[1:])
