"""Generate a fresh isolated demo. Shared signal definitions drive server and config."""
import argparse
import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

def prepare(out, lines=2, port=50020, mqtt_port=None):
    if not 1 <= lines <= 1000:
        raise ValueError("lines must be 1..1000")
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=False)  # Never reset someone else's demo/state.
    first = json.loads(Path(__file__).with_name("signals.json").read_text())[:15]
    signals = []
    for index in range(lines):
        unit, number = f"U{200 + index * 100}", 201 + index * 100
        for original in first:
            item = copy.deepcopy(original)
            item["unit"] = unit
            item["equipment"] = item["equipment"].replace("201", str(number))
            item["name"] = item["name"].replace("202", str(number + 1)).replace("201", str(number))
            item["address"] = f"{unit}.{item['equipment']}.{item['key']}"
            signals.append(item)
    (out / "signals.json").write_text(json.dumps(signals, indent=2) + "\n")
    quote = json.dumps
    config = f'''[edge]
id = "batch-demo"
enterprise = "gis"
site = "pbg"
ontology = {quote(str(ROOT / 'ontology/ont-001.json'))}
standards = ["isa95", "isa88"]
state_dir = {quote(str(out / 'state'))}
log_dir = {quote(str(out / 'state/raw'))}
[[opcua.device]]
id = "batch-plc"
endpoint = "opc.tcp://127.0.0.1:{port}"
security = {{ mode = "none", acknowledge_insecure = true }}
identity = {{ kind = "anonymous" }}
publishing_interval_ms = 1000
browse = {{ root = "nsu=urn:kyubi:demo:batch;s=Plant", max_depth = 10, max_nodes = {max(200, lines * 50)} }}
timeouts = {{ connect_ms = 10000, session_ms = 30000, close_ms = 1000, session_close_ms = 5000, dead_session_ms = 15000 }}
'''
    # Intentionally NO channel list: the workspace must choose collection.
    if mqtt_port is not None:
        (out / "user").write_text("kyubi\n")
        config += f'''\n[kokonoe]
enabled = true
publish_unmapped = false
sparkplug_group = "plant"
sparkplug_edge_node = "batch-demo"
shutdown_timeout_ms = 3000
[[kokonoe.broker]]
host = "127.0.0.1"
port = {mqtt_port}
[kokonoe.credentials]
username_file = {quote(str(out / 'user'))}
password_env = "KYUBI_MQTT_PASSWORD"
'''
    (out / "channels.toml").write_text(config)
    return out

if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument("--lines", type=int, default=2)
    p.add_argument("--port", type=int, default=50020)
    p.add_argument("--mqtt-port", type=int)
    a = p.parse_args()
    print(prepare(a.out, a.lines, a.port, a.mqtt_port))
