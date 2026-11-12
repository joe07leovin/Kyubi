"""Explicit disposable CLI/WAL rehearsal. No production driver/TLS qualification."""
from pathlib import Path
import argparse
import hashlib
import http.server
import json
import os
import signal
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid

parser = argparse.ArgumentParser()
parser.add_argument("--binary", type=Path, required=True)
parser.add_argument("--python", type=Path, required=True)
parser.add_argument("--console-runner", type=Path)
args = parser.parse_args()
root = Path(__file__).resolve().parents[4]
fixture = Path(tempfile.mkdtemp(prefix="kyubi-credential-workflow-"))
config = fixture / "channels.toml"
config.write_text(f"[edge]\nid='credential-r4'\nstate_dir={json.dumps(str(fixture/'state'))}\nlog_dir={json.dumps(str(fixture/'raw'))}\n", encoding="utf-8")
base_env = os.environ.copy()
base_env.pop("KYUBI_CREDENTIAL_FIXTURE", None)
base_env["XDG_CONFIG_HOME"] = str(fixture / "isolated-profile")
first = "r4-canary-" + uuid.uuid4().hex
rotated = "r4-canary-" + uuid.uuid4().hex

def invoke(*tail, secret=None, success=True):
    env = base_env.copy()
    if secret is not None:
        env["KYUBI_CREDENTIAL_FIXTURE"] = secret
    result = subprocess.run([str(args.binary), "--config", str(config), *map(str, tail)],
                            env=env, capture_output=True, timeout=30)
    combined = result.stdout + result.stderr
    assert first.encode() not in combined and rotated.encode() not in combined
    assert (result.returncode == 0) == success, combined.decode(errors="replace")
    return result.stdout.decode() if success else result.stderr.decode()

class Endpoint(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass
    def do_GET(self):
        if self.server.outage:
            self.close_connection = True
            return
        accepted = self.headers.get("Authorization") == "Bearer " + self.server.expected
        if not accepted:
            self.server.refused += 1
        else:
            self.server.accepted += 1
        body = str(self.server.value).encode() if accepted else b""
        self.send_response(200 if accepted else 401)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Endpoint)
server.daemon_threads = True
server.expected = first
server.outage = False
server.value = 42
server.accepted = server.refused = 0
thread = threading.Thread(target=server.serve_forever, daemon=True)
thread.start()
endpoint = f"http://127.0.0.1:{server.server_port}/value"
active = None

def wait_until(condition, timeout=25):
    deadline = time.monotonic() + timeout
    while not condition():
        if time.monotonic() >= deadline:
            raise RuntimeError("Disposable fixture readiness deadline exceeded")
        time.sleep(.05)

def post(port, token, payload):
    request = urllib.request.Request(f"http://127.0.0.1:{port}/business/v1/observations",
        data=payload, headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"}, method="POST")
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=3) as reply:
            return reply.status
    except urllib.error.HTTPError as error:
        return error.code

def launch(prefix, secret, profile, duration):
    env = base_env.copy()
    env["KYUBI_CREDENTIAL_FIXTURE"] = secret
    if os.name == "nt":
        assert args.console_runner, "Windows rehearsal needs the explicit compiled console fixture"
        info = subprocess.STARTUPINFO()
        info.dwFlags = subprocess.STARTF_USESHOWWINDOW
        info.wShowWindow = subprocess.SW_HIDE
        return subprocess.Popen([str(args.console_runner), str(args.binary), str(config), str(prefix), str(profile), str(duration)],
            env=env, creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=info)
    output = open(str(prefix) + ".out", "wb")
    errors = open(str(prefix) + ".err", "wb")
    child = subprocess.Popen([str(args.binary), "--config", str(config), "run", "--business-ingress", str(profile)],
        env=env, stdout=output, stderr=errors, start_new_session=True)
    def stop():
        time.sleep(duration / 1000)
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
    threading.Thread(target=stop, daemon=True).start()
    return child

passed = False
try:
    package = fixture / "package"
    package.mkdir()
    artifact = package / "credential_source.py"
    artifact.write_bytes((root / "crates/kyubi-source-process/tests/fixtures/credential_source.py").read_bytes())
    raw = artifact.read_bytes()
    (package / "adapter.toml").write_text(f'''format_version=2
id="credential-source-fixture"
version="2.0.0"
publisher="Kyubi disposable credential fixture; not a production driver"
contract="source-v4"
protocols=["fixture"]
platforms=["portable"]
resources="signals"
capabilities=["read"]
[performance]
values_per_second=5
warmup_ms=1000
measurement_ms=3000
conditions="Disposable local HTTP fixture; one scalar; host polling interval 10 ms; local WAL. Not device qualification."
[[credentials]]
field="token"
purpose="token"
value_max_bytes=512
[setup]
id="credential-source-fixture"
label="Credential conformance fixture"
description="Local disposable endpoint only"
actions=[]
[[setup.fields]]
id="endpoint"
label="Endpoint"
help="Disposable loopback endpoint"
required=true
max_bytes=256
[setup.fields.kind]
type="text"
[[setup.fields]]
id="token"
label="Token reference"
help="Explicit environment reference; never a value"
required=true
max_bytes=128
[setup.fields.kind]
type="reference"
[entry]
kind="runtime"
runtime="fixture-python"
artifact="credential_source.py"
arguments=["network"]
[[files]]
path="credential_source.py"
sha256="{hashlib.sha256(raw).hexdigest()}"
bytes={len(raw)}
''', encoding="utf-8")
    review = json.loads(invoke("adapters", "review", package, "--json"))
    invoke("adapters", "install", package, "--confirm", review["review"], "--trust-code")
    candidate = fixture / "sources.toml"
    invoke("connections", "template", candidate, "--adapter", "credential-source-fixture", "--version", "2.0.0",
           "--id", "credential-device", "--program", args.python)
    text = candidate.read_text(encoding="utf-8")
    text = text.replace('arguments = ["{artifact}"]', 'arguments = ["-I", "{artifact}"]')
    text = text.replace('endpoint = ""', 'endpoint = ' + json.dumps(endpoint))
    text = text.replace('token = ""', 'token = "env:KYUBI_CREDENTIAL_FIXTURE"')
    text = text.replace('channels = []', 'channels = [{ protocol = { namespace = "fixture" }, address = "value", encoding = "u64be" }]')
    text = text.replace('interval_ms = 1000', 'interval_ms = 251').replace('request_bytes = 262144', 'request_bytes = 8192')
    candidate.write_text(text, encoding="utf-8")
    review = invoke("connections", "review", candidate)
    assert "env:KYUBI_CREDENTIAL_FIXTURE" in review and "value hidden" in review
    (fixture / "review.log").write_text(review, encoding="utf-8")
    digest = next(line[len("Review digest: "):] for line in review.splitlines() if line.startswith("Review digest: "))
    for secret in [None, "", "x" * 513, "wrong-disposable-token"]:
        invoke("connections", "apply", candidate, "--confirm", digest, "--trust-runtime", secret=secret, success=False)
    invoke("connections", "test", candidate, "--trust-runtime", secret=first)
    invoke("connections", "apply", candidate, "--confirm", digest, "--trust-runtime", "--by", "r4-fixture-operator", secret=first)
    invoke("connections", "apply", candidate, "--confirm", digest, "--trust-runtime", secret=first, success=False)
    exported = fixture / "reopened.toml"
    invoke("connections", "export", exported)
    assert 'interval_ms = 251' in exported.read_text() and 'env:KYUBI_CREDENTIAL_FIXTURE' in exported.read_text()
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        ingress_port = reserved.getsockname()[1]
    submission = (root / "fixtures/business/submission-v1.json").read_bytes()
    packet = json.loads(submission)
    profile = fixture / "ingress.json"
    profile.write_text(json.dumps({"bind": f"127.0.0.1:{ingress_port}", "token": "env:KYUBI_CREDENTIAL_FIXTURE",
        "sources": [{"scope": packet["scope"], "instance": packet["instance"]}], "capacity": 16}), encoding="utf-8")
    before = server.accepted
    active = launch(fixture / "first", first, profile, 10000)
    wait_until(lambda: server.accepted >= before + 2)
    # Authorization-only probes have no unread body when the existing listener closes early.
    assert post(ingress_port, "wrong", b"") == 401
    assert post(ingress_port, first, submission) == 201
    server.outage = True
    time.sleep(1)
    server.expected = rotated
    server.outage = False
    wait_until(lambda: server.refused > 1)
    assert active.wait(timeout=30) == 1, "Rotated endpoint must reject the captured old credential visibly"
    assert "Authentication" in (fixture / "first.err").read_text()
    active = None
    server.value = 43
    before_restart = server.accepted
    active = launch(fixture / "second", rotated, profile, 6000)
    wait_until(lambda: server.accepted >= before_restart + 2)
    assert post(ingress_port, first, b"") == 401
    assert post(ingress_port, rotated, submission) == 200
    assert active.wait(timeout=25) == 0
    active = None
    reading_text = invoke("read", "--last", "100", "--json")
    records = [json.loads(line) for line in reading_text.splitlines() if line.startswith("{")]
    values = {row["value"] for row in records if row.get("kind") == "reading"}
    assert {42, 43} <= values
    assert any(row.get("kind") == "gap" for row in records)
    verified = invoke("verify")
    assert "Hash chain: OK" in verified
    (fixture / "read.jsonl").write_text(reading_text, encoding="utf-8")
    (fixture / "verify.log").write_text(verified, encoding="utf-8")
    for path in fixture.rglob("*"):
        if path.is_file():
            data = path.read_bytes()
            assert first.encode() not in data and rotated.encode() not in data, "Credential canary leaked into fixture evidence"
    print("PASS credential-aware CLI apply/reopen/run/reconnect/rotation/restart, native ingress authorization/durable duplicate receipt, WAL verification and canary scan")
    passed = True
finally:
    if active is not None and active.poll() is None:
        if os.name == "nt":
            subprocess.run([str(Path(os.environ["SystemRoot"]) / "System32/taskkill.exe"), "/PID", str(active.pid), "/T", "/F"], capture_output=True)
        else:
            os.killpg(active.pid, signal.SIGTERM)
        active.wait(timeout=10)
    server.shutdown()
    server.server_close()
    thread.join(timeout=5)
    if passed:
        shutil.rmtree(fixture)
    else:
        print("Failed credential workflow evidence:", fixture)
