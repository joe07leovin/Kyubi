"""Package every shipped adapter into one release package repository (the folder holding
catalog.toml that `install_bundled` reads). What to package comes from the connector cards
(connectors/*/card.toml, data): each `[[packages]]` names the package, its crate, its binary and
the extra arguments of its manifest command; a vendor profile card (`[profile] of = ...`) ships
inside the generic package it names. There is no list here.

    python3 tools/package_adapters.py --plan                     # what would be made, no build
    python3 tools/package_adapters.py --out target/release/packages --built target/release
    python3 tools/package_adapters.py --out ... --built ... --build  # cargo build them first
    python3 tools/package_adapters.py --coverage                 # the must-ship reads missing
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import package_card  # noqa: E402

SUFFIX = ".exe" if os.name == "nt" else ""
# Files of a vendor profile folder that are not the profile (the folder's own docs and checks).
NOT_PROFILE = {"card.toml", "README.md", "smoke.toml"}


def plan(connectors=ROOT / "connectors"):
    """The packages the cards ask for, and each vendor profile with the package it ships in."""
    packages, profiles = [], []
    for card in sorted(Path(connectors).glob("*/card.toml")):
        data = tomllib.loads(card.read_text(encoding="utf-8"))
        folder = card.parent
        for entry in data.get("packages", []):
            packages.append(dict(entry, folder=folder, card=card, profiles=[]))
        if "profile" in data:
            profiles.append((folder, data["profile"]["of"]))
        if "packages" not in data and "profile" not in data:
            raise SystemExit(f"{card} says neither how it is packaged nor which package carries it")
    for p in packages:
        if not p.get("id"):
            raise SystemExit(f"{p['card']}: package {p['name']} has no id (its manifest's id)")
    ids = [p["id"] for p in packages]
    if len(ids) != len(set(ids)):
        raise SystemExit(f"two cards give the same package id: {sorted(ids)}")
    names = [p["name"] for p in packages]
    if len(names) != len(set(names)):
        raise SystemExit(f"two cards name the same package: {sorted(names)}")
    for folder, of in profiles:
        carrier = next((p for p in packages if p["name"] == of), None)
        if carrier is None:
            raise SystemExit(f"{folder.name} ships in {of}, which no card packages")
        carrier["profiles"].append(folder)
    return packages


def coverage(packages, must=ROOT / "packaging/must-ship.toml"):
    """The must-ship read protocols no planned package covers (packaging/must-ship.toml)."""
    names = {p["name"] for p in packages}
    wanted = tomllib.loads(Path(must).read_text(encoding="utf-8"))["read"]
    return [w["protocol"] for w in wanted if not names & set(w["packages"])]


def build(packages, target_dir):
    """cargo build every crate the cards name, once, release profile."""
    crates = sorted({p["crate"] for p in packages})
    command = ["cargo", "build", "--locked", "--release"]
    for crate in crates:
        command += ["-p", crate]
    env = dict(os.environ, CARGO_TARGET_DIR=str(target_dir)) if target_dir else None
    subprocess.run(command, cwd=ROOT, check=True, env=env)


def make(entry, built, out):
    """One package folder: the artifact, its manifest by its own command, the profiles it carries
    and its card. Returns the manifest digest the catalogue pins."""
    executable = Path(built) / (entry["binary"] + SUFFIX)
    if not executable.is_file():
        raise SystemExit(f"{executable} is not built")
    package = Path(out) / entry["name"]
    if package.exists():
        raise SystemExit(f"{package} already exists; packages are made into an empty folder")
    raw = executable.read_bytes()
    # A profile command (`--package {package}`) makes the package folder itself, artifact
    # included; otherwise the artifact is copied here and the binary prints its manifest.
    assembles = any("{package}" in a for a in entry.get("arguments", []))
    if not assembles:
        package.mkdir(parents=True)
        artifact = package / executable.name
        shutil.copyfile(executable, artifact)
        artifact.chmod(executable.stat().st_mode)
    arguments = [a.replace("{folder}", str(entry["folder"])).replace("{package}", str(package))
                 for a in entry.get("arguments", [])]
    if not assembles:
        arguments.append("--package-manifest")
    command = [str(executable), *arguments, executable.name, hashlib.sha256(raw).hexdigest(), str(len(raw))]
    printed = subprocess.run(command, check=True, capture_output=True, text=True, encoding="utf-8").stdout
    manifest = package / "adapter.toml"
    if not manifest.is_file():
        manifest.write_text(printed, encoding="utf-8")
    for folder in entry["profiles"]:
        for document in sorted(folder.glob("*.json")):
            if document.name in NOT_PROFILE:
                continue
            key = f"profile-{folder.name}-{document.stem}"
            package_card.add_document(package, key, f"profiles/{folder.name}/{document.name}", document.read_bytes())
    package_card.add(package, entry["card"])
    made = tomllib.loads(manifest.read_text(encoding="utf-8")).get("id")
    # One identity: the card's id is the package's own, the name installers and --set use.
    if made != entry["id"]:
        raise SystemExit(f"{entry['card']}: package {entry['name']} says id {entry['id']!r}, its manifest {made!r}")
    return hashlib.sha256(manifest.read_bytes()).hexdigest()


def catalogue(pins):
    lines = ["# Every shipped adapter package, made by tools/package_adapters.py from the cards.",
             "# id is the package's own (its manifest's): the one name installers and --set use.",
             "version = 1", ""]
    for name, package_id, digest in pins:
        lines += ["[[packages]]", f'directory = "{name}"', f'id = "{package_id}"', f'digest = "{digest}"', ""]
    return "\n".join(lines)


def only(packages, ids):
    """The packages whose ids are listed, in plan order; every package when no list is given."""
    if not ids:
        return packages
    wanted = [i.strip() for i in ids.split(",") if i.strip()]
    known = {p["id"] for p in packages}
    unknown = [i for i in wanted if i not in known]
    if unknown:
        raise SystemExit(f"not shipped package ids: {', '.join(unknown)}; valid: {', '.join(sorted(known))}")
    return [p for p in packages if p["id"] in wanted]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--plan", action="store_true", help="print what would be made, as JSON")
    parser.add_argument("--crates", action="store_true", help="print the cargo -p arguments of every crate the cards name")
    parser.add_argument("--out", type=Path, help="the package repository to make (empty or new)")
    parser.add_argument("--built", type=Path, help="the folder of built binaries")
    parser.add_argument("--build", action="store_true", help="cargo build the crates first")
    parser.add_argument("--target-dir", type=Path, help="CARGO_TARGET_DIR for --build")
    parser.add_argument("--only", help="comma-separated package ids: make only these (tests); unknown ids are refused")
    parser.add_argument("--coverage", action="store_true", help="say which must-ship read adapters are missing; exit 1 if any")
    args = parser.parse_args()
    if args.coverage:
        missing = coverage(plan())
        for protocol in missing:
            print(f"missing read adapter: {protocol}")
        print("every must-ship read adapter is in the bundle" if not missing else f"{len(missing)} must-ship read adapters missing")
        raise SystemExit(1 if missing else 0)
    packages = only(plan(), args.only)
    if args.crates:
        print(" ".join(f"-p {crate}" for crate in sorted({p["crate"] for p in packages})))
        return
    if args.plan:
        print(json.dumps([{"name": p["name"], "id": p["id"], "crate": p["crate"], "binary": p["binary"],
                           "card": p["card"].parent.name,
                           "profiles": [f.name for f in p["profiles"]]} for p in packages], indent=1))
        return
    if args.out is None or args.built is None:
        raise SystemExit("--out and --built are required (or --plan)")
    if args.out.exists() and any(args.out.iterdir()):
        raise SystemExit(f"{args.out} is not empty")
    if args.build:
        build(packages, args.target_dir)
    args.out.mkdir(parents=True, exist_ok=True)
    pins = [(p["name"], p["id"], make(p, args.built, args.out)) for p in packages]
    (args.out / "catalog.toml").write_text(catalogue(pins), encoding="utf-8")
    print(f"PACKAGED {len(pins)} packages into {args.out}")
    missing = coverage(packages)
    print("COVERAGE every must-ship read adapter is in the bundle" if not missing
          else "COVERAGE missing read adapters: " + "; ".join(missing))


if __name__ == "__main__":
    main()
