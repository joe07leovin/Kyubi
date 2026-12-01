"""Install disposable fake, Java and native reference packages, then run the
unchanged source-process capability/WAL suite. No Docker or user workspace.

Build the native executables, Java jar and Rust conformance test first; use the
temporary Python environment containing tools/batch-demo/requirements.txt.
"""
import argparse
import hashlib
import json
import runpy
import os
from pathlib import Path
import subprocess
import sys
import time
import tomllib


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--test", type=Path, help="Built Rust conformance test executable")
    parser.add_argument("--module", default="conformance", help="Module of the executable that holds the shared suite")
    parser.add_argument("--mixed-reload-only", action="store_true", help="Run the normal CLI mixed-collector flow instead of repeating package qualification")
    parser.add_argument("--console-runner", type=Path, help="Built disposable Windows console fixture for mixed reload")
    args = parser.parse_args()
    if not args.mixed_reload_only and args.test is None:
        parser.error("Provide --test for the shared qualification suite")
    root = Path(__file__).resolve().parents[2]
    with runpy.run_path(str(root / "tools/smoke/storage.py"))["temporary_evidence"]("kyubi-003-shared-contract-") as fixture:
        binary = root / "target/debug/kyubi.exe"
        env = os.environ.copy()
        env["XDG_CONFIG_HOME"] = str(fixture / "profile")
        cases = json.loads((root / "testdata/source-conformance.json").read_text())
        # Cold managed-runtime class loading precedes the warmed rate measurement.
        # Apply one explicit fixture exchange budget to every package, not a driver
        # special case or a changed production default.
        request_timeout_ms = cases.pop("request_timeout_ms")
        mixed_policy = cases.pop("mixed")
        cases["cases"] = []

        def execute(arguments, **kwargs):
            result = subprocess.run(list(map(str, arguments)), capture_output=True, env=env, timeout=60, **kwargs)
            if result.returncode:
                raise RuntimeError(f"Fixture command failed: {result.stderr.decode(errors='replace')}")
            return result.stdout.decode(errors="replace")

        def install(name, package, program=None):
            directory = fixture / name
            directory.mkdir()
            config = directory / "channels.toml"
            config.write_text('[edge]\nid="reference-fixture"\nstate_dir=' + json.dumps(str(directory / "state")) + '\nlog_dir=' + json.dumps(str(directory / "raw")) + '\n', encoding="utf-8")

            def cli(*tail):
                return execute([binary, "--config", config, *tail])

            review = json.loads(cli("adapters", "review", package, "--json"))
            manifest = review["package"]["manifest"]
            cli("adapters", "install", package, "--confirm", review["review"], "--trust-code")
            candidate = directory / "candidate.toml"
            arguments = ["connections", "template", candidate, "--adapter", manifest["id"], "--version", manifest["version"], "--id", name]
            if program:
                arguments.extend(["--program", program])
            cli(*arguments)
            data = tomllib.loads(candidate.read_text(encoding="utf-8"))
            definition = {"connection": data["source"][0], "runtime_profile": data["runtime"][0] if data["runtime"] else None,
                          "security": {"validity_days": 1, "certificate_bytes": 1048576}}
            definition["connection"]["policy"]["request_timeout_ms"] = request_timeout_ms
            cases["cases"].append({"state": str(directory / "state"), "edge": "reference-fixture", "definition": definition, "history": None})
            return definition, cases["cases"][-1]

        # The fixture is itself a real installed package; its rate is package data.
        package = fixture / "fake-package"
        package.mkdir()
        artifact = root / "crates/kyubi-source-process/tests/fixtures/source.py"
        raw = artifact.read_bytes()
        (package / "source.py").write_bytes(raw)
        rating = json.loads((root / "testdata/source-rating.json").read_text())
        performance = "\n[performance]\n" + "\n".join(key + "=" + json.dumps(value) for key, value in rating.items()) + "\n"
        text = '''format_version=1
id="source-fixture"
version="1.0.0"
publisher="Disposable conformance fixture; not a production driver"
contract="source-v3"
protocols=["fixture"]
platforms=["portable"]
resources="signals"
capabilities=["read","browse","history","setup"]
''' + performance + '''
[setup]
id="source-fixture"
label="Reference fixture"
description="Disposable reference only"
actions=[{id="prepare",label="Fixture preparation"}]
[[setup.fields]]
id="endpoint"
label="Endpoint"
help="Disposable fixture"
required=true
max_bytes=128
[setup.fields.kind]
type="text"
[entry]
kind="runtime"
runtime="fixture-python"
artifact="source.py"
arguments=["capabilities"]
[[files]]
path="source.py"
sha256="''' + hashlib.sha256(raw).hexdigest() + '''"
bytes=''' + str(len(raw)) + "\n"
        (package / "adapter.toml").write_text(text, encoding="utf-8")
        definition, case = install("fake-source", package, Path(sys.executable))
        definition["runtime_profile"]["arguments"] = ["-I", "{artifact}"]
        definition["connection"]["settings"]["values"]["endpoint"] = "fixture://local"
        definition["connection"]["channels"] = [{"protocol": {"namespace": "fixture"}, "address": "s=fixture:exact", "encoding": "u64be"}]
        definition["connection"]["policy"]["interval_ms"] = 10
        case["history"] = [100, 200]

        wire = "".join(json.dumps({"version": 3, "request_id": sequence, "operation": {"kind": kind}}) + "\n" for sequence, kind in [(1, "describe"), (2, "close")])
        described = execute([args.java, "-jar", args.jar, "--request-bytes", "262144", "--reply-bytes", "262144", "--json-depth", "32"], input=wire.encode())
        describe = fixture / "java-describe.json"
        describe.write_text(described.splitlines()[0], encoding="utf-8")
        package = fixture / "java-package"
        execute([sys.executable, root / "connectors/java-plc4x/package.py", "--jar", args.jar, "--describe", describe, "--out", package])
        definition, _ = install("driver-source", package, args.java)
        definition["runtime_profile"]["arguments"] = ["-jar", "{artifact}", "--request-bytes", "{request_bytes}", "--reply-bytes", "{response_bytes}", "--json-depth", "{json_depth}"]
        definition["connection"]["settings"]["values"]["endpoint"] = "simulated://localhost"
        definition["connection"]["channels"] = [{"protocol": {"namespace": "simulated"}, "address": "RANDOM/value:INT", "encoding": "i16be"}]
        definition["connection"]["policy"]["interval_ms"] = 100

        package = fixture / "native-package"
        execute(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", root / "connectors/native-opcua/package.ps1", "-Executable", root / "target/debug/kyubi-opcua-adapter.exe", "-Output", package])
        server_directory = fixture / "server"
        server_directory.mkdir()
        with (server_directory / "server.log").open("wb") as log:
            server = subprocess.Popen([sys.executable, str(root / "connectors/native-opcua/tests/rehearsal.py"), "--serve", str(server_directory)], stdout=log, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic() + 30
                while not (server_directory / "ready.json").exists():
                    if server.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError("Reference simulator did not become ready")
                    time.sleep(0.1)
                ready = json.loads((server_directory / "ready.json").read_text())
                definition, case = install("native-source", package)
                values = definition["connection"]["settings"]["values"]
                values.update(endpoint=ready["endpoint"], browse_root=ready["browse_root"], security_mode="none", acknowledge_insecure="true")
                definition["connection"]["channels"] = [{"protocol": {"namespace": "opcua"}, "address": ready["address"], "encoding": "u64be", "settings": {"sampling_interval_ms": "100", "queue_size": "200"}}]
                definition["connection"]["policy"]["interval_ms"] = 100
                end = time.time_ns() // 1000000
                case["history"] = [end - 2000, end]
                case_file = fixture / "cases.json"
                case_file.write_text(json.dumps(cases), encoding="utf-8")
                env["KYUBI_SOURCE_CONFORMANCE_CASES"] = str(case_file)
                if args.mixed_reload_only:
                    if not args.console_runner:
                        raise RuntimeError("Provide the explicit disposable console runner")
                    from mixed_reload import exercise
                    exercise(root, fixture, args.console_runner, env, cases["cases"][1]["definition"], cases["cases"][2]["definition"], mixed_policy, request_timeout_ms, cases["deadline_ms"])
                else:
                    result = subprocess.run([str(args.test), args.module + "::", "--include-ignored", "--nocapture"], env=env, capture_output=True, timeout=180)
                    (fixture / "conformance.log").write_bytes(result.stdout + result.stderr)
                    print((result.stdout + result.stderr).decode(errors="replace"))
                    assert result.returncode == 0, "See disposable conformance.log"
            finally:
                (server_directory / "stop").touch()
                try:
                    server.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    server.terminate()
                    server.wait(timeout=10)


if __name__ == "__main__":
    main()
