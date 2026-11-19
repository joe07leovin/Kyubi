"""Prepare a folder where Kyubi reads the in-repo Mitsubishi memory simulator and the web front
door is on: the package installed, a few points connected, the pre-fill's guesses stored as
unsure tags. Reuses the smoke runner's install path; touches nothing outside the folder.

  python tools/first-slice/prepare.py <empty folder> --endpoint 127.0.0.1:<simulator port>
"""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
SMOKE = runpy.run_path(str(ROOT / "tools/smoke/run.py"))
SETTINGS = runpy.run_path(str(Path(__file__).with_name("settings.py")))["SETTINGS"]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--endpoint", required=True, help="host:port the simulator printed after READY")
    parser.add_argument("--no-build", action="store_true", help="use the binaries already built")
    args = parser.parse_args()
    folder = args.folder.resolve()
    if folder.exists() and any(folder.iterdir()):
        raise SystemExit(f"{folder} is not empty; give a new folder")
    folder.mkdir(parents=True, exist_ok=True)
    suffix = ".exe" if os.name == "nt" else ""
    binary = ROOT / "target/debug" / ("kyubi" + suffix)
    case = dict(SETTINGS["case"], artifact=str(ROOT / "target/debug" / ("native-melsec-mc" + suffix)))
    if not args.no_build:
        subprocess.run(["cargo", "build", "--locked", "-p", "kyubi-bin", "-p", "native-melsec-mc"], cwd=ROOT, check=True)
    state = folder / "state"
    config = folder / "channels.toml"
    text = SMOKE["CONFIG"](SETTINGS["edge"], state, schema=SETTINGS["schema"], naming=SETTINGS["naming"], defaults=SETTINGS["defaults"])
    text += "\n[dictionary]\ndirectory = " + json.dumps(str(ROOT / "context/dictionary")) + "\npacks = " + json.dumps(SETTINGS["dictionary"]) + "\n"
    config.write_text(text, encoding="utf-8")

    def cli(*argv):
        return SMOKE["command"]([str(binary), "--config", str(config), *map(str, argv)])

    variables = dict(root=ROOT, python=sys.executable, suffix=suffix, work=folder, state=state, endpoint=args.endpoint)
    SMOKE["install"](case, variables, cli)
    prefill = folder / "first-guesses.csv"
    cli("mapping", "export", "--device", case["id"], "--out", prefill)
    cli("mapping", "import", prefill, "--yes", "--by", SETTINGS["by"])
    door = (ROOT / "config/front-door.toml").read_text(encoding="utf-8").replace("enabled = false", "enabled = true", 1)
    (folder / "front-door.toml").write_text(door, encoding="utf-8")
    screens = (ROOT / "config/screens.toml").read_text(encoding="utf-8")
    screens += "\n[site]\n" + "".join(f"{key} = {json.dumps(value)}\n" for key, value in SETTINGS["site"].items())
    (folder / "screens.toml").write_text(screens, encoding="utf-8")
    print(f"Prepared {folder}")
    print(f"Start Kyubi: {binary} --config {config} run")


if __name__ == "__main__":
    main()
