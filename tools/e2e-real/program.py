"""Make the program folder the real-engine walk runs: kyubi and the two adapter packages it uses
(MQTT and Sparkplug B in; MQTT JSON and Webhook out), packaged as the release packages them.

  python tools/e2e-real/program.py <empty folder> [--target-dir <cargo target>] [--no-build]

Then: KYUBI_E2E_PROGRAM=<folder> npm --prefix web run e2e:real   (or e2e:real:playwright)
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ADAPTERS = "native-mqtt-in,kyubi-mqtt-json,native-webhook"
SUFFIX = ".exe" if os.name == "nt" else ""


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--target-dir", type=Path, default=Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")))
    parser.add_argument("--no-build", action="store_true", help="use the binaries already built")
    args = parser.parse_args()
    folder = args.folder.resolve()
    if folder.exists() and any(folder.iterdir()):
        raise SystemExit(f"{folder} is not empty; give a new folder")
    if not args.no_build:
        # The screens are embedded: build them first, so the walk tests the current web.
        npm = "npm.cmd" if os.name == "nt" else "npm"
        subprocess.run([npm, "--prefix", str(ROOT / "web"), "run", "build"], check=True)
        subprocess.run(["cargo", "build", "--locked", "-p", "kyubi-bin", "-p", "native-mqtt-in", "-p", "kyubi-mqtt", "-p", "native-webhook"],
                       cwd=ROOT, check=True, env=dict(os.environ, CARGO_TARGET_DIR=str(args.target_dir)))
    built = args.target_dir / "debug"
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copy2(built / ("kyubi" + SUFFIX), folder / ("kyubi" + SUFFIX))
    subprocess.run([sys.executable, str(ROOT / "tools/package_adapters.py"), "--only", ADAPTERS,
                    "--built", str(built), "--out", str(folder / "adapters")], check=True)
    print(f"PROGRAM {folder}")


if __name__ == "__main__":
    main()
