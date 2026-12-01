"""Explicit isolated gateway-settings failure rehearsal; never connects to a PLC.
Requires Docker, a locally available Mosquitto image and previously built native Kyubi.
Retains disposable reviewed settings/WAL evidence and removes only its own broker.
"""
import argparse
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import uuid

ROOT = Path(__file__).resolve().parents[2]


def run(args):
    result = subprocess.run(args, capture_output=True, text=True, encoding="utf-8")
    if result.returncode:
        # Never print command arguments: password-generation/publication uses fixtures.
        raise RuntimeError("Fixture command failed; command arguments are not logged")
    return result.stdout.strip()


def check(out, image, binary):
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    broker = out / "broker"
    broker.mkdir()
    image_id = run(["docker", "image", "inspect", "--format", "{{.Id}}", image])
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", image_id):
        raise RuntimeError("Expected a locally available immutable Docker image identity")
    users = {name: secrets.token_hex(20) for name in ("gateway", "requester", "approver")}
    credentials = out / "credentials.json"
    credentials.write_text(json.dumps(users), encoding="utf-8")
    credentials.chmod(0o600)
    mount = "type=bind,source=" + str(broker) + ",target=/fixture"
    for index, (user, password) in enumerate(users.items()):
        args = ["docker", "run", "--rm", "--mount", mount,
                "--entrypoint", "mosquitto_passwd", image_id, "-b"]
        if index == 0:
            args.append("-c")
        run(args + ["/fixture/passwd", user, password])
    edge = "write-owner-runtime-check"
    acl = (f"user gateway\ntopic read kyubi-command/{edge}/+/+\n"
           f"topic write kyubi-result/{edge}/+\n\n"
           f"user requester\ntopic write kyubi-command/{edge}/requester/request\n"
           f"topic read kyubi-result/{edge}/requester\n\n"
           f"user approver\ntopic write kyubi-command/{edge}/approver/approve\n"
           f"topic read kyubi-result/{edge}/+\n")
    (broker / "acl").write_text(acl, encoding="utf-8")
    (broker / "mosquitto.conf").write_text(
        "listener 1883\nallow_anonymous false\n"
        "password_file /tmp/kyubi-settings-broker/passwd\nacl_file /tmp/kyubi-settings-broker/acl\n"
        "persistence false\nlog_dest stdout\nlog_type all\n", encoding="utf-8")
    container = None
    try:
        container = run(["docker", "run", "-d", "--name", "kyubi-write-settings-" + uuid.uuid4().hex,
                         "--publish", "127.0.0.1::1883", "--mount",
                         "type=bind,source=" + str(broker) + ",target=/fixture,readonly",
                         "--user", "0:0", "--entrypoint", "sh", image_id, "-ec",
                         "mkdir -p /tmp/kyubi-settings-broker; "
                         "cp /fixture/passwd /fixture/acl /fixture/mosquitto.conf /tmp/kyubi-settings-broker/; "
                         "chown -R mosquitto:mosquitto /tmp/kyubi-settings-broker; "
                         "exec mosquitto -c /tmp/kyubi-settings-broker/mosquitto.conf"])
        if not re.fullmatch(r"[0-9a-f]{64}", container):
            raise RuntimeError("Expected the owned broker container identity")
        address = run(["docker", "port", container, "1883/tcp"])
        if not address.startswith("127.0.0.1:"):
            raise RuntimeError("Broker must be loopback-only")
        version = re.search(r'channel\s*=\s*"([0-9.]+)"',
                            (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")).group(1)
        env = dict(os.environ, CARGO_INCREMENTAL="0", CARGO_BUILD_JOBS="2", KYUBI_SKIP_DOCKER_TESTS="1",
                   KYUBI_TEST_WRITE_OWNER_BROKER=container,
                   KYUBI_TEST_WRITE_OWNER_OUT=str(out / "runtime"),
                   KYUBI_TEST_WRITE_OWNER_CREDENTIALS=str(credentials),
                   KYUBI_TEST_WRITE_OWNER_BROKER_PORT=address.rsplit(":", 1)[1],
                   KYUBI_TEST_KYUBI_BINARY=str(binary.resolve()))
        with (out / "rehearsal.log").open("w", encoding="utf-8") as log:
            result = subprocess.run(["cargo", "+" + version, "test", "--locked", "-p", "kyubi-gateway",
                                     "--test", "main", "--test", "fixture_package", "configuration_input::configured_broker_dispatch_uses_reviewed_settings",
                                     "--", "--nocapture"], cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT)
        if result.returncode:
            raise RuntimeError("Rehearsal failed; inspect " + str(out / "rehearsal.log"))
        (out / "fixture-image.txt").write_text(image_id + "\n", encoding="utf-8")
        print("PASS: reviewed gateway settings reached normal dispatch; retained evidence: " + str(out))
    finally:
        if container and re.fullmatch(r"[0-9a-f]{64}", container):
            logs = subprocess.run(["docker", "logs", container], capture_output=True, check=False)
            (out / "broker.log").write_bytes(logs.stdout + logs.stderr)
            subprocess.run(["docker", "rm", "-f", "-v", container], capture_output=True, check=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="new disposable evidence directory")
    parser.add_argument("--image", required=True, help="locally available Mosquitto image; resolved to an immutable ID")
    parser.add_argument("--binary", type=Path, required=True, help="built native Kyubi executable")
    args = parser.parse_args()
    check(args.out, args.image, args.binary)
