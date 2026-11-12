"""Build a local package from exact jar bytes and its actual describe reply.

Never executes a jar, downloads dependencies, installs a runtime or edits a store.
"""
import argparse
import hashlib
import json
import runpy
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--describe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    reply = json.loads(args.describe.read_text(encoding="utf-8-sig"))
    result = reply["result"]
    if (reply["version"] != 3 or result["kind"] != "described"
            or result["id"] != "kyubi-plc4x-java" or result["version"] != "0.1.0"
            or result["capabilities"] != ["read", "setup"]):
        raise ValueError("Describe reply does not match this package")
    protocols = result["protocols"]
    if not protocols or any(set(p) != {"namespace"} for p in protocols):
        raise ValueError("Unexpected wire protocol representation")
    namespaces = sorted(p["namespace"] for p in protocols)
    if len(set(namespaces)) != len(namespaces):
        raise ValueError("Repeated driver namespace")
    artifact = args.jar.read_bytes()
    text = Path(__file__).with_name("adapter.template.toml").read_text(encoding="utf-8")
    text = (text.replace("@PROTOCOLS@", json.dumps(namespaces))
            .replace("@SHA256@", hashlib.sha256(artifact).hexdigest())
            .replace("@BYTES@", str(len(artifact))))
    value = runpy.run_path(str(Path(__file__).resolve().parents[2] / "tools/configuration.py"))["value"]
    compatibility = json.loads(Path(__file__).with_name("src").joinpath("main/resources/versions.json").read_text())
    text += "\n[compatibility]\nspeaks = " + value(compatibility["speaks"]) + "\n"
    args.out.mkdir(parents=False, exist_ok=False)
    (args.out / "bridge.jar").write_bytes(artifact)
    (args.out / "adapter.toml").write_text(text, encoding="utf-8")
    print("Created local package; review and explicit trust are still required:", args.out)


if __name__ == "__main__":
    main()
