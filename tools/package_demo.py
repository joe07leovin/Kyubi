"""Package-shaped disposable demo sources; never uses a user's installed workspace."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]


import runpy
import sys
sys.path.insert(0, str(ROOT / "tools"))
import package_card  # noqa: E402
value = runpy.run_path(str(ROOT / "tools/configuration.py"))["value"]


def install(config, executable, name="demo-adapter-package", card=None):
    """Review and install one built package executable into the demo's state with the
    normal CLI; returns its manifest and reviewed digest. Never starts the package."""
    suffix = ".exe" if os.name == "nt" else ""
    binary = Path(os.environ.get("KYUBI_DEMO_BINARY", ROOT / "target/debug" / ("kyubi" + suffix)))
    executable = Path(executable)
    if not binary.is_file() or not executable.is_file():
        raise RuntimeError("Build kyubi and its native package executable before preparing this demo")
    package = config.parent / name
    package.mkdir()
    artifact = package / executable.name
    shutil.copyfile(executable, artifact)
    artifact.chmod(executable.stat().st_mode)
    contents = artifact.read_bytes()
    manifest_text = subprocess.check_output([str(executable), "--package-manifest", artifact.name,
        hashlib.sha256(contents).hexdigest(), str(len(contents))], text=True, encoding="utf-8")
    (package / "adapter.toml").write_text(manifest_text, encoding="utf-8")
    if card is not None:
        package_card.add(package, card)
        manifest_text = (package / "adapter.toml").read_text(encoding="utf-8")

    def cli(*args):
        return subprocess.check_output([str(binary), "--config", str(config), *map(str, args)], text=True, encoding="utf-8")

    reviewed = json.loads(cli("adapters", "review", package, "--json"))
    cli("adapters", "install", package, "--confirm", reviewed["review"], "--trust-code")
    return tomllib.loads(manifest_text), reviewed["package"]["digest"]


def append(config, source_id, settings, channels=()):
    """Explicitly install the built demo adapter into this fresh demo's state.

    The caller owns endpoint/channel semantics. Manifest defaults, exact artifact
    hash and normal CLI review/install supply the source definition. Nothing is
    written to the collector log by preparing this configuration.
    """
    suffix = ".exe" if os.name == "nt" else ""
    executable = Path(os.environ.get("KYUBI_DEMO_ADAPTER", ROOT / "target/debug" / ("kyubi-opcua-adapter" + suffix)))
    manifest, digest = install(config, executable, card=ROOT / "connectors/native-opcua/card.toml")
    defaults = {field["id"]: field.get("default", "") for field in manifest["setup"]["fields"]}
    defaults.update(settings)
    read_options = {field["id"]: field.get("default", "") for field in manifest["channel_setup"]["fields"]}
    selected = [dict(channel, settings=dict(read_options, **channel.get("settings", {}))) for channel in channels]
    source = dict(id=source_id, adapter=manifest["id"], version=manifest["version"],
        digest=digest, enabled=True,
        settings=dict(adapter=manifest["id"], values=defaults), channels=selected,
        policy=tomllib.loads((ROOT / "config/source-process-defaults.toml").read_text(encoding="utf-8")))
    with config.open("a", encoding="utf-8") as output:
        output.write("\n[[source]]\n" + "\n".join(key + " = " + value(val) for key, val in source.items()) + "\n")


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description="Review and install one built package executable "
        "into a disposable collector's state (the normal adapters review/install CLI); prints its pin.")
    parser.add_argument("--config", type=Path, required=True, help="the disposable collector configuration")
    parser.add_argument("--executable", type=Path, required=True, help="the built package executable")
    parser.add_argument("--name", required=True, help="folder for the reviewed package, beside the configuration")
    arguments = parser.parse_args()
    installed, pin = install(arguments.config.resolve(), arguments.executable.resolve(), arguments.name)
    print(f"INSTALLED adapter={installed['id']} version={installed['version']} digest={pin}")
