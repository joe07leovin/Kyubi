"""Set up one smoke source in an installed Kyubi, the way the smoke run does (tools/smoke/run.py).

Every Kyubi command goes through `--kyubi` (split like a shell line), so the same steps serve an
installed service on a systemd machine and a running container:

    # On a machine with the .deb or .rpm, as root; commands run as the service's account:
    python3 configure_source.py --case native-http-in --endpoint 127.0.0.1:PORT \
        --kyubi "runuser -u kyubi -- /usr/bin/kyubi --config /etc/kyubi/kyubi.toml" \
        --owner kyubi --work /var/tmp/kyubi-check --state /var/lib/kyubi
    # Against a container whose entrypoint adds the settings, with the work folder mounted at
    # the same path inside it:
    python3 configure_source.py ... --kyubi "podman exec NAME /usr/lib/kyubi/entrypoint.sh" \
        --owner 10001 --work /some/shared/folder --state /var/lib/kyubi
"""

import argparse
import os
import shlex
import shutil
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SMOKE = __import__("runpy").run_path(str(ROOT / "tools/smoke/run.py"), run_name="kyubi_install_check")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--case", required=True)
    parser.add_argument("--endpoint", required=True)
    parser.add_argument("--kyubi", required=True, help="the command that runs kyubi with its settings")
    parser.add_argument("--owner", default="", help="the account (name or number) that writes the work "
                        "folder; on Windows the folder's own permissions apply")
    parser.add_argument("--work", required=True)
    parser.add_argument("--state", required=True, help="the installed data folder")
    parser.add_argument("--artifact", help="the package's program to install instead of the smoke "
                        "case's own build (one built for the machine's C library)")
    args = parser.parse_args()
    cases = tomllib.loads((ROOT / "connectors" / args.case / "smoke.toml").read_text())["case"]
    case = next(item for item in cases if item["id"] == args.case)
    if args.artifact:
        built = case["artifact"]
        case = {key: ([args.artifact if word == built else word for word in value]
                      if key.endswith("_command") and isinstance(value, list) else value)
                for key, value in case.items()}
        case["artifact"] = args.artifact
    work = Path(args.work)
    # Emptied, not replaced: the folder may be mounted into a container at the same path.
    work.mkdir(parents=True, exist_ok=True)
    for child in work.iterdir():
        shutil.rmtree(child) if child.is_dir() else child.unlink()
    # Candidate files are written by Kyubi's own account, as a person using it would.
    if args.owner:
        owner = int(args.owner) if args.owner.isdigit() else args.owner
        shutil.chown(work, owner, owner)
    kyubi = shlex.split(args.kyubi, posix=os.name != "nt")
    if os.name == "nt":
        kyubi = [word.strip('"') for word in kyubi]

    def cli(*words):
        return SMOKE["command"]([*kyubi, *map(str, words)], timeout=120)

    variables = dict(root=ROOT, python=shutil.which("python3") or sys.executable,
                     suffix=".exe" if os.name == "nt" else "", work=work,
                     state=args.state, endpoint=args.endpoint, port=args.endpoint.rsplit(":", 1)[1])
    SMOKE["install"](case, variables, cli)
    print(f"configured {args.case} listening on {args.endpoint}")


if __name__ == "__main__":
    main()
