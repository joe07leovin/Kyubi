"""Build, test or list kyubi install profiles (crates/kyubi-bin/profiles.toml).

A profile is a set of optional roles; each role is a cargo feature of kyubi-bin. This turns a
profile into that feature list, so the profile file is the one place profiles are named.

  python tools/profile.py list [--json]
  python tools/profile.py features edge
  python tools/profile.py build edge [-- extra cargo args]
  python tools/profile.py test edge  [-- extra cargo args]
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
PROFILES = ROOT / "crates" / "kyubi-bin" / "profiles.toml"


def load() -> dict:
    return tomllib.loads(PROFILES.read_text(encoding="utf-8"))


def features(name: str) -> list[str]:
    profiles = load().get("profiles", {})
    if name not in profiles:
        raise SystemExit(f"no profile {name!r}; profiles: {', '.join(profiles) or 'none'}")
    return list(profiles[name]["roles"])


def cargo(verb: str, name: str, extra: list[str]) -> int:
    cmd = ["cargo", verb, "--locked", "-p", "kyubi-bin", "--no-default-features"]
    roles = features(name)
    if roles:
        cmd += ["--features", ",".join(roles)]
    cmd += extra
    print("==", " ".join(cmd), flush=True)
    return subprocess.run(cmd, cwd=ROOT).returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("action", choices=["list", "features", "build", "test"])
    parser.add_argument("profile", nargs="?")
    parser.add_argument("--json", action="store_true", help="list: the profile names as JSON")
    parser.add_argument("extra", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    extra = args.extra[1:] if args.extra[:1] == ["--"] else args.extra
    if args.action == "list" and (args.json or extra == ["--json"]):
        print(json.dumps(list(load().get("profiles", {}))))
        return 0
    if args.action == "list":
        for key, profile in load().get("profiles", {}).items():
            print(f"{key}: {profile['title']} ({', '.join(profile['roles']) or 'base only'})")
        return 0
    if not args.profile:
        parser.error("name a profile")
    if args.action == "features":
        print(",".join(features(args.profile)))
        return 0
    return cargo(args.action, args.profile, extra)


if __name__ == "__main__":
    sys.exit(main())
