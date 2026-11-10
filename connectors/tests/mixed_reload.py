"""Normal CLI mixed-package/reload acceptance, called by the fixture coordinator.
The coordinator owns the simulator; this module writes only its temporary state.
"""
import json
from pathlib import Path
import re
import subprocess
import time
import tomllib


def exercise(root, fixture, console, env, java, native, policy, exchange_ms, deadline_ms):
    directory = fixture / "mixed"
    directory.mkdir()
    config = directory / "channels.toml"
    binary = root / "target/debug/kyubi.exe"
    config.write_text('[edge]\nid="mixed-reference"\nstate_dir=' + json.dumps(str(directory / "state")) + '\nlog_dir=' + json.dumps(str(directory / "raw")) + '\n', encoding="utf-8")

    def cli(*tail):
        result = subprocess.run([str(binary), "--config", str(config), *map(str, tail)], capture_output=True, env=env, timeout=deadline_ms / 1000)
        if result.returncode:
            raise RuntimeError(f"{tail[0]} failed: {result.stderr.decode(errors='replace')}")
        return result.stdout.decode(errors="replace")

    def digest(output):
        return next(line.removeprefix("Review digest: ") for line in output.splitlines() if line.startswith("Review digest: "))

    for package in [fixture / "java-package", fixture / "native-package"]:
        reviewed = json.loads(cli("adapters", "review", package, "--json"))
        cli("adapters", "install", package, "--confirm", reviewed["review"], "--trust-code")
    # Review the fixture's cold-start readiness allowance through normal settings
    # actions, before collection starts. No database mutation or live fallback.
    settings = directory / "settings.toml"
    cli("settings", "export", settings)
    text = settings.read_text(encoding="utf-8")
    text = re.sub(r"(?m)^handover_timeout_ms = \d+$", "handover_timeout_ms = " + str(exchange_ms), text)
    settings.write_text(text, encoding="utf-8")
    cli("settings", "import", settings, "--review", digest(cli("settings", "review", settings)))

    for name, definition, package in [("collector-driver", java, fixture / "java-package"), ("collector-native", native, fixture / "native-package")]:
        candidate = directory / (name + ".toml")
        command = ["connections", "template", candidate, "--adapter", definition["connection"]["adapter"], "--version", definition["connection"]["version"], "--id", name]
        runtime = definition["runtime_profile"]
        if runtime:
            command.extend(["--program", runtime["executable"]])
        cli(*command)
        text = candidate.read_text(encoding="utf-8")
        if runtime:
            text = text.replace('arguments = ["{artifact}"]', "arguments = " + json.dumps(runtime["arguments"]))
        values = definition["connection"]["settings"]["values"]
        blocks = text.split("[[source]]")
        positions = [index for index in range(1, len(blocks)) if tomllib.loads("[[source]]" + blocks[index])["source"][0]["id"] == name]
        assert len(positions) == 1
        position = positions[0]
        source_text = blocks[position]
        if runtime:
            source_text = source_text.replace('endpoint = ""', "endpoint = " + json.dumps(values["endpoint"]))
            channels = '[{protocol={namespace="simulated"},address="RANDOM/value:INT",encoding="i16be"}]'
        else:
            for key in ["endpoint", "browse_root", "security_mode", "acknowledge_insecure"]:
                source_text = re.sub(r"(?m)^" + re.escape(key) + r' = ".*"$', key + " = " + json.dumps(values[key]), source_text)
            wire = definition["connection"]["channels"][0]
            channels = '[{protocol={namespace="opcua"},address=' + json.dumps(wire["address"]) + ',encoding="u64be",settings={sampling_interval_ms="100",queue_size="200"}}]'
        blocks[position] = source_text.replace("channels = []", "channels = " + channels)
        text = "[[source]]".join(blocks)
        # One explicit host exchange budget for both source types; other fields
        # remain the candidate generator's captured values.
        text = re.sub(r"(?m)^request_timeout_ms = \d+$", "request_timeout_ms = " + str(exchange_ms), text)
        candidate.write_text(text, encoding="utf-8")
        if not runtime:
            # Store an explicitly disabled secured source, then exercise the
            # ordinary identity CLI without connecting to or trusting a server.
            secured_blocks = text.split("[[source]]")
            secured_blocks[position] = secured_blocks[position].replace("enabled = true", "enabled = false", 1).replace('security_mode = "none"', 'security_mode = "sign_and_encrypt"').replace('acknowledge_insecure = "true"', 'acknowledge_insecure = "false"')
            candidate.write_text("[[source]]".join(secured_blocks), encoding="utf-8")
            cli("connections", "apply", candidate, "--confirm", digest(cli("connections", "review", candidate)), "--trust-runtime")
            exercise_identity(binary, config, directory, definition["connection"]["adapter"], name, cli, digest, env, deadline_ms)
            # Preparation through the generic action entry remains available.
            current = directory / "after-identity.toml"
            cli("connections", "export", current)
            cli("connections", "prepare", current, "--id", name, "--action", "client_identity")
            expected = tomllib.loads(current.read_text(encoding="utf-8"))["expected"]
            text = re.sub(r'(?m)^expected = ".*"$', "expected = " + json.dumps(expected), text)
            candidate.write_text(text, encoding="utf-8")
        cli("connections", "apply", candidate, "--confirm", digest(cli("connections", "review", candidate)), "--trust-runtime")

    browsed = cli("browse", "--device", "collector-native")
    assert native["connection"]["channels"][0]["address"] in browsed
    (directory / "browse.log").write_text(browsed, encoding="utf-8")
    exported_mapping = directory / "mapping-export.csv"
    cli("mapping", "export", "--device", "collector-native", "--out", exported_mapping)
    address = native["connection"]["channels"][0]["address"]
    expected_name = next(line.rsplit(" | ", 1)[-1] for line in browsed.splitlines() if address in line)
    exported = exported_mapping.read_text(encoding="utf-8-sig")
    assert address in exported and expected_name in exported
    # The ordinary re-export path keeps prior rows; it does not configure or collect.
    cli("mapping", "export", "--device", "collector-native", "--out", exported_mapping)
    marker = directory / "stop"
    prefix = directory / "run"
    startup = subprocess.STARTUPINFO()
    startup.dwFlags = subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = subprocess.SW_HIDE
    controller = subprocess.Popen([str(console), str(binary), str(config), str(prefix), "-", str(policy["maximum_run_ms"]), str(marker), str(policy["poll_ms"])], env=env, creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup)

    def records():
        return [json.loads(line) for line in cli("read", "--last", policy["window_records"], "--json").splitlines() if line.startswith("{")]

    def opened(rows, name):
        return sum(row.get("text", "").startswith("source " + name + " Opened;") for row in rows)

    def ready(rows, after=0):
        return all(any(row.get("kind") == "reading" and row.get("plc_tag", "").startswith(name + " ") and row["record"] > after for row in rows) for name in ["collector-driver", "collector-native"])

    def wait(condition):
        deadline = time.monotonic() + deadline_ms / 1000
        while not condition():
            if controller.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("Mixed fixture readiness/activation deadline exceeded")
            time.sleep(policy["poll_ms"] / 1000)

    try:
        wait(lambda: (directory / "state/runtime-status.json").exists())
        wait(lambda: ready(records()))
        before = records()
        assert opened(before, "collector-driver") == opened(before, "collector-native") == 1
        baseline = json.loads((directory / "state/runtime-status.json").read_text())
        candidate = directory / "reload.toml"
        cli("connections", "export", candidate)
        blocks = candidate.read_text(encoding="utf-8").split("[[source]]")
        changed = False
        for index in range(1, len(blocks)):
            entry = tomllib.loads("[[source]]" + blocks[index])["source"][0]
            if entry["id"] == "collector-native":
                replacement = native["connection"]["policy"]["interval_ms"]
                assert entry["policy"]["interval_ms"] != replacement, "Reference reload must actually change a setting"
                blocks[index] = re.sub(r"(?m)^interval_ms = \d+$", "interval_ms = " + str(replacement), blocks[index])
                changed = True
        assert changed
        candidate.write_text("[[source]]".join(blocks), encoding="utf-8")
        cli("connections", "apply", candidate, "--confirm", digest(cli("connections", "review", candidate)), "--trust-runtime")

        def activated():
            status = json.loads((directory / "state/runtime-status.json").read_text())
            return status["outcome"] == "Activated" and status["activeDigest"] != baseline["activeDigest"]

        wait(activated)
        selected = json.loads((directory / "state/runtime-status.json").read_text())
        boundary = int(selected["rawRecord"].rsplit("#", 1)[1])
        wait(lambda: ready(records(), boundary))
        after = records()
        assert opened(after, "collector-native") == 2
        assert opened(after, "collector-driver") == 1, "Unchanged source must retain its worker"
        assert not any(row.get("text", "").startswith("source collector-driver Closed") for row in after)
        (directory / "activation.json").write_text(json.dumps(selected), encoding="utf-8")
        (directory / "read.jsonl").write_text("\n".join(map(json.dumps, after)), encoding="utf-8")
    finally:
        marker.touch()
        controller.wait(timeout=30)
    assert controller.returncode == 0, prefix.with_suffix(".err").read_text()
    verification = cli("verify")
    assert "Hash chain: OK" in verification, verification
    (directory / "verify.log").write_text(verification, encoding="utf-8")
    print("PASS normal CLI mixed [[source]] collection, isolated native setting reload, unchanged driver worker, sealed activation boundary, fresh readings and independent WAL verification")


def exercise_identity(binary, config, directory, adapter, source, cli, digest, env, deadline_ms):
    import hashlib
    from datetime import datetime, timedelta, timezone
    from cryptography import x509

    pki = directory / "state" / "adapter-data" / adapter / source / "pki"
    def refused(*tail):
        result = subprocess.run([str(binary), "--config", str(config), *map(str, tail)], capture_output=True, env=env, timeout=deadline_ms / 1000)
        assert result.returncode != 0, "Identity operation unexpectedly succeeded"
        return result.stderr.decode(errors="replace")
    def snapshot():
        return {str(path.relative_to(pki)): hashlib.sha256(path.read_bytes()).hexdigest() for path in pki.rglob("*") if path.is_file()}

    assert not pki.exists()
    assert "positive" in refused("cert", "create", "--device", source, "--days", "0")
    assert not pki.exists()
    days = 14  # Disposable fixture; not a production default.
    command = ["cert", "create", "--device", source, "--days", str(days)]
    reviewed = digest(cli(*command))
    assert not pki.exists(), "Review must not create identity material"
    refused("cert", "create", "--device", source, "--days", str(days + 1), "--confirm", reviewed)
    assert not pki.exists()
    before = datetime.now(timezone.utc)
    cli(*command, "--confirm", reviewed)
    certificates = list(pki.rglob("*.der"))
    assert len(certificates) == 1
    certificate = certificates[0]
    info = x509.load_der_x509_certificate(certificate.read_bytes())
    assert before + timedelta(days=days, seconds=-1) <= info.not_valid_after_utc <= datetime.now(timezone.utc) + timedelta(days=days)
    original = snapshot()
    refused(*command)
    assert snapshot() == original, "Create must never implicitly replace"
    # A deliberately changed collector identity exercises explicit URI rotation;
    # the old public identity is bound by review, not mistaken for the new one.
    rotated_edge = "rotated-fixture"
    replacement = [*command, "--replace", "--edge", rotated_edge]
    reviewed = digest(cli(*replacement))
    assert snapshot() == original
    refused("cert", "create", "--device", source, "--replace", "--days", str(days + 1), "--confirm", reviewed)
    assert snapshot() == original
    cli(*replacement, "--confirm", reviewed)
    assert snapshot() != original
    rotated = x509.load_der_x509_certificate(certificate.read_bytes())
    assert rotated.not_valid_after_utc <= datetime.now(timezone.utc) + timedelta(days=days)
    assert any(rotated_edge in uri for uri in rotated.extensions.get_extension_for_class(x509.SubjectAlternativeName).value.get_values_for_type(x509.UniformResourceIdentifier))
    # Restore this fixture's configured collector identity through another
    # explicit review, so its subsequent ordinary preparation remains valid.
    restore = [*command, "--replace"]
    cli(*restore, "--confirm", digest(cli(*restore)))
    (directory / "identity.result").write_text("PASS review/create/refuse implicit replacement/stale lifetime/explicit URI rotation/restoration/public readback; no source trust granted\n", encoding="utf-8")
