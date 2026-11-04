#!/usr/bin/env python3
"""Loopback business delivery/restart proof. Synthetic records, no real CMMS."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "connectors/python"))
from selvedge_connector.contract import submission
from selvedge_connector.ingress import IngressClient
from selvedge_connector.outbox import Outbox, OutboxError


def rehearse(binary, folder):
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=False)
    config, policy = folder / "channels.toml", folder / "ingress.json"
    config.write_text('[edge]\nid="business-demo"\nstate_dir=%s\nlog_dir=%s\n' %
                      (json.dumps(str(folder / "state")), json.dumps(str(folder / "state/raw"))))
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    policy.write_text(json.dumps(dict(bind="127.0.0.1:%d" % port, token_env="SELVEDGE_BUSINESS_TOKEN",
                                     sources=[dict(scope="demo-plant", instance="cmms-1")], capacity=2)))
    token = secrets.token_hex(24)
    environment = dict(os.environ, SELVEDGE_BUSINESS_TOKEN=token)
    client = IngressClient("http://127.0.0.1:%d" % port, token=token)
    child = None
    log = None

    def start():
        nonlocal child, log
        log = (folder / "run.log").open("ab")
        child = subprocess.Popen([str(binary), "--config", str(config), "run", "--business-ingress", str(policy)],
                                 stdout=log, stderr=subprocess.STDOUT, env=environment)
        until = time.monotonic() + 10
        while time.monotonic() < until:
            if child.poll() is not None:
                raise AssertionError("run exited before ingress became ready; see run.log")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=0.1):
                    return
            except OSError:
                time.sleep(0.02)
        raise AssertionError("ingress did not become ready")

    def stop(crash=False):
        nonlocal child, log
        if child is None:
            return
        if child.poll() is None:
            if crash or os.name == "nt":
                child.kill()
            else:
                child.send_signal(signal.SIGTERM)
            code = child.wait(timeout=15)
            if not crash and os.name != "nt":
                assert code == 0, "run did not stop cleanly; see run.log"
        log.close()
        child, log = None, None

    def value(revision, status):
        return submission(scope="demo-plant", instance="cmms-1", entity_kind="work_order", external_id="WO-1042",
                          revision=revision, config_digest="00" * 32, payload=json.dumps(dict(id="WO-1042", status=status)).encode())

    try:
        start()
        a, b = value("1", "Open"), value("2", "Completed")
        body = json.dumps(a).encode()
        with ThreadPoolExecutor(max_workers=2) as executor:
            receipts = list(executor.map(lambda _: client.send(body), range(2)))
        assert receipts[0] == receipts[1], "concurrent duplicate returned a different record"
        first = receipts[0]
        with Outbox(folder / "outbox.db", scope="demo-plant", instance="cmms-1") as outbox:
            outbox.stage([a, b], expected_checkpoint=None, next_token="after-2")
            outbox.acknowledge(first)
            second = client.send(outbox.next_pending()[2])
            # Emulate loss of this durable receipt before local acknowledgement.
            assert outbox.checkpoint is None
        stop(crash=True)
        start()
        with Outbox(folder / "outbox.db", scope="demo-plant", instance="cmms-1") as outbox:
            repeated = client.send(outbox.next_pending()[2])
            assert repeated == second, "WAL replay did not restore original receipt"
            outbox.deliver(client)
            assert outbox.checkpoint == "after-2" and not outbox.has_page
        assert client.send(body) == first
        # Sole writer ownership also fences a second full runtime process.
        second_owner = subprocess.run([str(binary), "--config", str(config), "run", "--business-ingress", str(policy)],
                                      env=environment, capture_output=True, timeout=10)
        assert second_owner.returncode != 0, "second runtime acquired the raw WAL"
        def raw_status(headers, content=b""):
            with socket.create_connection(("127.0.0.1", port), timeout=2) as connection:
                connection.sendall(headers + content)
                return int(connection.recv(1024).split(b" ")[1])
        prefix = ("POST /business/v1/observations HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer " + token + "\r\nContent-Type: application/json\r\n").encode()
        assert raw_status(prefix + b"Content-Length: 0\r\nContent-Length: 0\r\n\r\n") == 400
        assert raw_status(prefix + b"Transfer-Encoding: chunked\r\n\r\n") == 400
        assert raw_status(prefix + b"Content-Length: 9999999\r\n\r\n") == 413
        assert raw_status(prefix + b"Content-Length: 2\r\n\r\n", b"{}") == 422
        foreign = dict(a, instance="not-approved")
        foreign_body = json.dumps(foreign).encode()
        assert raw_status(prefix + ("Content-Length: %d\r\n\r\n" % len(foreign_body)).encode(), foreign_body) == 403
        for denied in (value("1", "Conflicting"), value("3", "New identity beyond capacity")):
            try:
                client.send(json.dumps(denied).encode())
            except OutboxError as error:
                assert "409" in str(error) or "507" in str(error), str(error)
            else:
                raise AssertionError("conflict/capacity admission unexpectedly succeeded")
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
        connection.request("POST", "/business/v1/observations", body=body, headers={"Content-Type": "application/json"})
        assert connection.getresponse().status == 401
        connection.close()
        slow = socket.create_connection(("127.0.0.1", port), timeout=2)
        slow.sendall(prefix + b"Content-Length: 1000\r\n\r\n{")
        began = time.monotonic()
        try:
            stop()
        finally:
            slow.close()
        assert time.monotonic() - began < 5, "incomplete HTTP body held shutdown"
        # Explicit capacity increase preserves retained identity history, and
        # the maximum submitted payload must fit the enabled writer's batch.
        changed_policy = json.loads(policy.read_text())
        changed_policy["capacity"] = 3
        policy.write_text(json.dumps(changed_policy))
        start()
        large = submission(scope="demo-plant", instance="cmms-1", entity_kind="document", external_id="large-record",
                           revision="1", config_digest="00"*32, payload_kind="bytes", payload=bytes(1_048_576))
        client.send(json.dumps(large).encode())
        stop()
        read = subprocess.run([str(binary), "--config", str(config), "read", "--log", str(folder / "state/raw"), "--last", "100"],
                              capture_output=True, text=True, timeout=10, check=True)
        lines = [line for line in read.stdout.splitlines() if "business demo-plant/cmms-1/WO-1042" in line]
        assert len(lines) == 2, "duplicates appended extra business records: " + read.stdout
        assert read.stdout.count("business demo-plant/cmms-1/large-record") == 1, "maximum payload was not sealed"
        subprocess.run([str(binary), "--config", str(config), "verify", "--log", str(folder / "state/raw")], check=True, timeout=10)
        print("PASS: concurrent duplicate, partial page, lost ACK, process crash/replay, checkpoint, conflict, capacity, auth, malformed requests, bounded stop, maximum payload, read and verify")
    finally:
        stop(crash=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--folder", type=Path)
    args = parser.parse_args()
    if args.folder:
        rehearse(args.binary.resolve(), args.folder.resolve())
    else:
        with tempfile.TemporaryDirectory(prefix="selvedge-business-") as temporary:
            rehearse(args.binary.resolve(), Path(temporary) / "demo")
