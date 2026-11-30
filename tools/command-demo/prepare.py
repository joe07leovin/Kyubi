"""Prepare a fresh, isolated, loopback-only OPC UA return-path demo."""
import argparse
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[2]
ADDRESS = "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16"

def tool(name):
    found = shutil.which(name)
    if not found:
        for prefix in ("/opt/homebrew/bin", "/opt/homebrew/sbin"):
            candidate = Path(prefix) / name
            if candidate.exists():
                return str(candidate)
        raise RuntimeError(f"missing {name}; install Mosquitto tools")
    return found

def prepare(out, broker_port=18840, plc_port=50000):
    out = out.resolve()
    if not 1 <= broker_port <= 65535 or not 1 <= plc_port <= 65535:
        raise ValueError("invalid port")
    out.mkdir(parents=True, exist_ok=False)
    q = json.dumps
    passwords = {u: secrets.token_hex(20) for u in ("gateway", "reader", "consumer-a", "consumer-c", "operator-b", "observer")}
    passwd = out / "passwd"
    for index, (user, password) in enumerate(passwords.items()):
        args = [tool("mosquitto_passwd")]
        if index == 0:
            args.append("-c")
        subprocess.run(args + ["-b", str(passwd), user, password], check=True, capture_output=True)
    passwd.chmod(0o600)
    (out / "credentials.json").write_text(json.dumps(passwords))
    (out / "credentials.json").chmod(0o600)
    (out / "env.sh").write_text(f"export KYUBI_MQTT_USERNAME=reader\nexport KYUBI_GATEWAY_MQTT_USERNAME=gateway\nexport KYUBI_MQTT_PASSWORD='{passwords['reader']}'\nexport KYUBI_GATEWAY_MQTT_PASSWORD='{passwords['gateway']}'\n")
    (out / "env.sh").chmod(0o600)
    (out / "kill-switch").write_text("off\n")
    acl = "user gateway\ntopic read kyubi-command/return-demo/+/+\ntopic write kyubi-result/return-demo/+\n\nuser reader\ntopic write kokonoe/#\ntopic write kokonoe-meta/#\ntopic write spBv1.0/#\ntopic read spBv1.0/plant/NCMD/return-demo\n"
    for user in ("consumer-a", "consumer-c"):
        acl += f"\nuser {user}\ntopic write kyubi-command/return-demo/{user}/request\ntopic read kyubi-result/return-demo/{user}\n"
    acl += "\nuser operator-b\ntopic write kyubi-command/return-demo/operator-b/approve\ntopic read kyubi-result/return-demo/#\n\nuser observer\ntopic read kyubi-result/return-demo/#\ntopic read kokonoe/#\ntopic read kokonoe-meta/#\n"
    (out / "acl").write_text(acl)
    (out / "mosquitto.conf").write_text(f"listener {broker_port} 127.0.0.1\nallow_anonymous false\npassword_file {out/'passwd'}\nacl_file {out/'acl'}\npersistence false\n")
    import runpy
    (out / "channels.toml").write_text(runpy.run_path(str(ROOT / "tools/configuration.py"))["document"](
        "return-demo", out / "state", schema=("isa95",), defaults={"enterprise": "gis", "site": "pbg"}), encoding="utf-8")
    import runpy
    runpy.run_path(str(ROOT / "tools/package_demo.py"))["append"](out / "channels.toml", "opc-plc", {
        "endpoint": f"opc.tcp://127.0.0.1:{plc_port}", "security_mode": "none", "acknowledge_insecure": "true",
    }, [{"protocol": {"namespace": "opcua"}, "address": ADDRESS, "encoding": "i16be"}])
    demo = runpy.run_path(str(ROOT / "tools/package_demo.py"))
    suffix = ".exe" if os.name == "nt" else ""
    pins = {}
    for role, crate in (("driver", "kyubi-opcua-write"), ("intake", "kyubi-command-mqtt")):
        manifest, digest = demo["install"](out / "channels.toml", ROOT / "target/debug" / (crate + suffix), f"{role}-package")
        pins[role] = dict(adapter=manifest["id"], version=manifest["version"], digest=digest)
    # Who may ask is the signed approval policy's: the two consumers ask without a key; nothing
    # here can approve (approvals are security-key signatures through the screens' inbox).
    subprocess.run([str(ROOT / "target/debug/examples" / ("demo_policy" + suffix)), str(out / "approval-policy.json"),
                    "localhost", "setpoint", "consumer-a,consumer-c"], check=True, capture_output=True)
    (out / "gateway.toml").write_text(f'''edge = "return-demo"
write_dir = {q(str(out/'state/write'))}
raw_dir = {q(str(out/'state/raw'))}
packages = {q(str(out/'state'))}
driver_dir = {q(str(out/'gateway-pki'))}
kill_switch = {q(str(out/'kill-switch'))}
acknowledge_insecure_simulator = true
gateway_user = "gateway"
username = "env:KYUBI_GATEWAY_MQTT_USERNAME"
password = "env:KYUBI_GATEWAY_MQTT_PASSWORD"
approval_policy = {q(str(out/'approval-policy.json'))}
[driver]
adapter = {q(pins['driver']['adapter'])}
version = {q(pins['driver']['version'])}
digest = {q(pins['driver']['digest'])}
[intake]
adapter = {q(pins['intake']['adapter'])}
version = {q(pins['intake']['version'])}
digest = {q(pins['intake']['digest'])}
[intake.settings]
broker_host = "127.0.0.1"
broker_port = {broker_port}
[[points]]
alias = "setpoint"
device = "opc-plc"
endpoint = "opc.tcp://127.0.0.1:{plc_port}"
address = {q(ADDRESS)}
minimum = -32768
maximum = 32767
max_step = 100
ttl_ms = 30000
observation_age_ms = 60000
write_timeout_ms = 5000
confirmation_timeout_ms = 5000
''')
    return out

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--mqtt-port", type=int, default=18840)
    parser.add_argument("--plc-port", type=int, default=50000)
    args = parser.parse_args()
    print(prepare(args.out, args.mqtt_port, args.plc_port))
