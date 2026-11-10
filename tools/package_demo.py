"""Package-shaped disposable demo sources; never uses a user's installed workspace."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def value(item):
    """Encode the small TOML value subset used by the package contract."""
    if isinstance(item, str):
        return json.dumps(item)
    if isinstance(item, bool):
        return str(item).lower()
    if isinstance(item, dict):
        return "{ " + ", ".join(json.dumps(key) + " = " + value(val) for key, val in item.items()) + " }"
    if isinstance(item, list):
        return "[" + ", ".join(map(value, item)) + "]"
    return str(item)


def append(config, source_id, settings, channels=()):
    """Explicitly install the built demo adapter into this fresh demo's state.

    The caller owns endpoint/channel semantics. Manifest defaults, exact artifact
    hash and normal CLI review/install supply the source definition. Nothing is
    written to the collector log by preparing this configuration.
    """
    suffix = ".exe" if os.name == "nt" else ""
    binary = Path(os.environ.get("KYUBI_DEMO_BINARY", ROOT / "target/debug" / ("kyubi" + suffix)))
    executable = Path(os.environ.get("KYUBI_DEMO_ADAPTER", ROOT / "target/debug" / ("kyubi-opcua-adapter" + suffix)))
    if not binary.is_file() or not executable.is_file():
        raise RuntimeError("Build kyubi and its native package executable before preparing this demo")
    package = config.parent / "demo-adapter-package"
    package.mkdir()
    artifact = package / executable.name
    shutil.copyfile(executable, artifact)
    artifact.chmod(executable.stat().st_mode)
    contents = artifact.read_bytes()
    manifest_text = subprocess.check_output([str(executable), "--package-manifest", artifact.name,
        hashlib.sha256(contents).hexdigest(), str(len(contents))], text=True, encoding="utf-8")
    (package / "adapter.toml").write_text(manifest_text, encoding="utf-8")
    manifest = tomllib.loads(manifest_text)

    def cli(*args):
        return subprocess.check_output([str(binary), "--config", str(config), *map(str, args)], text=True, encoding="utf-8")

    reviewed = json.loads(cli("adapters", "review", package, "--json"))
    cli("adapters", "install", package, "--confirm", reviewed["review"], "--trust-code")
    defaults = {field["id"]: field.get("default", "") for field in manifest["setup"]["fields"]}
    defaults.update(settings)
    read_options = {field["id"]: field.get("default", "") for field in manifest["channel_setup"]["fields"]}
    selected = [dict(channel, settings=dict(read_options, **channel.get("settings", {}))) for channel in channels]
    source = dict(id=source_id, adapter=manifest["id"], version=manifest["version"],
        digest=reviewed["package"]["digest"], enabled=True,
        settings=dict(adapter=manifest["id"], values=defaults), channels=selected,
        policy=tomllib.loads((ROOT / "config/source-process-defaults.toml").read_text(encoding="utf-8")))
    with config.open("a", encoding="utf-8") as output:
        output.write("\n[[source]]\n" + "\n".join(key + " = " + value(val) for key, val in source.items()) + "\n")
