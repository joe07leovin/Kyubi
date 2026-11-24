"""One CycloneDX SBOM for everything a release ships, and its verifier.

What ships is worked out, never listed: kyubi-bin with the install profile's features
(crates/kyubi-bin/profiles.toml), every package the connector cards name
(tools/package_adapters.py), each with the crates it links (normal dependencies on the target
platform, as `cargo metadata` resolves them; build scripts and proc-macros run at build time
and do not ship), and the web screens' npm packages that end up in the build (the lockfile's
non-development packages).

    python3 tools/sbom.py write --profile edge --out dist/kyubi-edge-linux.cdx.json
    python3 tools/sbom.py verify dist/kyubi-edge-linux.cdx.json --profile edge

`verify` recomputes the shipped set from the lockfiles and fails when the SBOM lacks one,
lists one that does not ship, or differs in a version, a hash or its own checksum file.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
import tomllib
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import package_adapters  # noqa: E402
import profile as profiles  # noqa: E402

SPEC = "1.5"


def host_triple() -> str:
    out = subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout
    return next(line.split(": ", 1)[1] for line in out.splitlines() if line.startswith("host: "))


def metadata(args: list[str], target: str) -> dict:
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target, *args]
    return json.loads(subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=True).stdout)


def checksums() -> dict[tuple[str, str], str]:
    """The registry checksum (SHA-256 of the published crate) of every locked crate."""
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    return {(p["name"], p["version"]): p["checksum"] for p in lock.get("package", []) if "checksum" in p}


def shipped_crates(meta: dict, roots: list[str]) -> set[str]:
    """Package ids reachable from `roots` by normal dependencies, proc-macros left out."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    packages = {p["id"]: p for p in meta["packages"]}
    macro = {pid for pid, p in packages.items()
             if any("proc-macro" in t.get("kind", []) for t in p.get("targets", []))}
    seen, stack = set(), list(roots)
    while stack:
        pid = stack.pop()
        if pid in seen or pid in macro:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k.get("kind") is None for k in dep.get("dep_kinds", [])):
                stack.append(dep["pkg"])
    return seen


def rust_components(profile: str, target: str) -> list[dict]:
    features = profiles.features(profile)
    args = ["--manifest-path", str(ROOT / "crates/kyubi-bin/Cargo.toml"), "--no-default-features"]
    if features:
        args += ["--features", ",".join(features)]
    bin_meta = metadata(args, target)
    ids = shipped_crates(bin_meta, [p["id"] for p in bin_meta["packages"] if p["name"] == "kyubi-bin"])
    packaged = sorted({p["crate"] for p in package_adapters.plan()})
    pkg_meta = metadata([], target)
    roots = [p["id"] for p in pkg_meta["packages"] if p["name"] in packaged]
    missing = set(packaged) - {p["name"] for p in pkg_meta["packages"]}
    if missing:
        raise SystemExit(f"cards name crates the workspace does not have: {sorted(missing)}")
    by_id = {p["id"]: p for p in [*bin_meta["packages"], *pkg_meta["packages"]]}
    ids |= shipped_crates(pkg_meta, roots)
    sums = checksums()
    components = {}
    for pid in ids:
        p = by_id[pid]
        local = p.get("source") is None
        component = {
            "type": "application" if local and p["name"] in {"kyubi-bin", *packaged} else "library",
            "name": p["name"],
            "version": p["version"],
            "purl": f"pkg:cargo/{p['name']}@{p['version']}",
            "licenses": [{"expression": p["license"]}] if p.get("license") else [],
        }
        if local:
            # First-party and unpublished: no licence is claimed for it here.
            component["purl"] += "?repository_url=workspace"
            component["supplier"] = {"name": "Kyubi (this workspace)"}
        else:
            component["hashes"] = [{"alg": "SHA-256", "content": sums[(p["name"], p["version"])]}]
        components[component["purl"]] = component
    return list(components.values())


def npm_components(lock_path: Path = ROOT / "web/package-lock.json") -> list[dict]:
    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    components = {}
    for path, entry in lock.get("packages", {}).items():
        if not path or entry.get("dev") or entry.get("link"):
            continue
        name = entry.get("name") or path.rsplit("node_modules/", 1)[-1]
        version = entry["version"]
        component = {
            "type": "library",
            "name": name,
            "version": version,
            "purl": f"pkg:npm/{name.replace('@', '%40', 1) if name.startswith('@') else name}@{version}",
            "licenses": [{"expression": entry["license"]}] if entry.get("license") else [],
        }
        integrity = entry.get("integrity", "")
        if integrity.startswith("sha512-"):
            import base64
            component["hashes"] = [{"alg": "SHA-512", "content": base64.b64decode(integrity[7:]).hex()}]
        components[component["purl"]] = component
    return list(components.values())


#: The crate that embeds the built web screens; their npm parts ship only with it.
WEB_CARRIER = "kyubi-front-door"


def bom(profile: str, target: str) -> dict:
    rust = rust_components(profile, target)
    web = npm_components() if any(c["name"] == WEB_CARRIER for c in rust) else []
    components = sorted(rust + web, key=lambda c: c["purl"])
    digest = hashlib.sha256(json.dumps(components, sort_keys=True).encode()).hexdigest()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    return {
        "bomFormat": "CycloneDX",
        "specVersion": SPEC,
        # The same shipped set always gets the same serial number.
        "serialNumber": f"urn:uuid:{uuid.UUID(digest[:32])}",
        "version": 1,
        "metadata": {
            "component": {"type": "application", "name": "kyubi", "version": version,
                          "properties": [{"name": "kyubi:profile", "value": profile},
                                         {"name": "kyubi:target", "value": target}]},
        },
        "components": components,
    }


def write(profile: str, target: str, out: Path) -> Path:
    document = json.dumps(bom(profile, target), indent=1, sort_keys=True) + "\n"
    encoded = document.encode("utf-8")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(encoded)
    checksum = out.with_name(out.name + ".sha256")
    checksum.write_text(f"{hashlib.sha256(encoded).hexdigest()}  {out.name}\n",
                        encoding="ascii", newline="\n")
    return out


def problems(path: Path, profile: str, target: str) -> list[str]:
    """Why this SBOM does not stand for what this checkout ships; empty when it does."""
    found: list[str] = []
    text = path.read_bytes()
    checksum = path.with_name(path.name + ".sha256")
    if not checksum.exists():
        found.append(f"no checksum file {checksum.name}")
    elif checksum.read_text(encoding="ascii").split()[0] != hashlib.sha256(text).hexdigest():
        found.append("the checksum file does not match the SBOM")
    try:
        document = json.loads(text)
    except ValueError:
        return [*found, "not JSON"]
    if document.get("bomFormat") != "CycloneDX" or document.get("specVersion") != SPEC:
        found.append(f"not a CycloneDX {SPEC} document")
    listed = {c.get("purl"): c for c in document.get("components", [])}
    expected = {c["purl"]: c for c in bom(profile, target)["components"]}
    for purl in sorted(set(expected) - set(listed)):
        found.append(f"ships but is not listed: {purl}")
    for purl in sorted(set(listed) - set(expected)):
        found.append(f"listed but does not ship: {purl}")
    for purl in sorted(set(expected) & set(listed)):
        if listed[purl].get("hashes") != expected[purl].get("hashes"):
            found.append(f"hash differs: {purl}")
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("write", "verify"):
        command = sub.add_parser(name)
        command.add_argument("--profile", required=True)
        command.add_argument("--target", default=None, help="target triple (default: this host)")
        if name == "write":
            command.add_argument("--out", type=Path, required=True)
        else:
            command.add_argument("sbom", type=Path)
    args = parser.parse_args()
    target = args.target or host_triple()
    if args.command == "write":
        out = write(args.profile, target, args.out)
        print(f"SBOM {out} ({len(json.loads(out.read_text())['components'])} components)")
        return 0
    found = problems(args.sbom, args.profile, target)
    for line in found:
        print(f"SBOM: {line}", file=sys.stderr)
    print(f"SBOM {args.sbom}: {'verified' if not found else f'{len(found)} problems'}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
