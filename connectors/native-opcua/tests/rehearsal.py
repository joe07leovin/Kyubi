"""Explicit disposable native-package rehearsal; never uses checkout data or user PKI.

Run with a temporary environment containing tools/batch-demo/requirements.txt.
The simulator is read-only to the client; only its own update loop changes values.
"""
import argparse
import asyncio
import json
import runpy
import os
from pathlib import Path
import queue
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib


def independent_history(package, directory, definition):
    """Exercise the real packaged historical cursor with small bounded pages.

    This adapter-specific fixture supplements, rather than replaces, normal CLI
    collection and the shared package contract suite.
    """
    env = {key: os.environ[key] for key in ["SystemRoot"] if key in os.environ}
    temporary = directory / "capability-temporary"
    temporary.mkdir()
    env.update({key: str(temporary) for key in ["TMPDIR", "TMP", "TEMP"]})
    env.update(KYUBI_COLLECTOR_ID="native-package-fixture", KYUBI_SOURCE_ID=definition["id"],
               KYUBI_ADAPTER_DATA_DIRECTORY=str(directory / "capability-state"),
               KYUBI_ADAPTER_SECURITY_POLICY=json.dumps({"validity_days": 1, "certificate_bytes": 1048576}),
               KYUBI_ADAPTER_MANIFEST_BYTES="1048576")
    replies = queue.Queue()
    process = subprocess.Popen([str(package / "source-adapter.exe"), "--request-bytes", "262144", "--reply-bytes", "262144", "--json-depth", "32"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)

    def read():
        for line in process.stdout:
            replies.put(json.loads(line))
        replies.put(None)

    threading.Thread(target=read, daemon=True).start()
    sequence = 0

    def call(operation):
        nonlocal sequence
        sequence += 1
        process.stdin.write((json.dumps({"version": 3, "request_id": sequence, "operation": operation}) + "\n").encode())
        process.stdin.flush()
        reply = replies.get(timeout=15)
        assert reply and reply["request_id"] == sequence and reply["version"] == 3, reply
        assert reply["result"]["kind"] != "failed", reply
        return reply["result"]

    try:
        call({"kind": "describe"})
        call({"kind": "open", "purpose": "history", "connection": definition["id"], "settings": definition["settings"], "channels": definition["channels"]})
        end = time.time_ns() // 1000000
        query = {"channel": definition["channels"][0], "start_ms": end - 5000, "end_ms": end, "cursor": None}
        samples, pages = [], 0
        cursors = set()
        while True:
            page = call({"kind": "history", "query": query, "limit": 2})["page"]
            assert page["eligibility"] == "supported", page
            assert len(page["samples"]) <= 2, page
            samples.extend(page["samples"])
            pages += 1
            if page["next"] is None:
                assert page["complete"], page
                break
            assert not page["complete"] and page["next"] not in cursors, page
            cursors.add(page["next"])
            query["cursor"] = page["next"]
            assert pages < 100, "Disposable history did not finish within its fixture budget"
        assert samples and pages > 1, (len(samples), pages)
        assert all(query["start_ms"] <= sample["source_time_ms"] < end and len(sample["payload"]) == 8 for sample in samples)
        call({"kind": "close"})
        assert process.wait(timeout=15) == 0
        print(f"PASS independent packaged history: {len(samples)} samples over {pages} bounded pages")
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
        process.stdin.close()
        process.stdout.close()


async def serve(directory, port=0, stress=None):
    from asyncua import Server, ua
    from asyncua.server.history import HistoryDict

    class PagedFixtureHistory(HistoryDict):
        async def read_node_history(self, node_id, start, end, nb_values):
            # asyncua 2.1.0's minimal dictionary truncates NumValuesPerNode
            # before computing its continuation, which drops the remaining
            # values. Supply a correct, bounded fixture history implementation;
            # never add a host workaround for that server defect.
            values, _ = await super().read_node_history(node_id, start, end, 0)
            limit = nb_values or len(values)
            continuation = values[limit].SourceTimestamp if len(values) > limit else None
            return values[:limit], continuation

    server = Server()
    await server.init()
    server.iserver.history_manager.set_storage(PagedFixtureHistory())
    directory.mkdir(parents=True, exist_ok=True)
    if not port:
        with socket.socket() as candidate:
            candidate.bind(("127.0.0.1", 0))
            port = candidate.getsockname()[1]
    endpoint = f"opc.tcp://127.0.0.1:{port}"
    server.set_endpoint(endpoint)
    server.set_security_policy([ua.SecurityPolicyType.NoSecurity])
    namespace = "urn:kyubi:disposable-native-fixture"
    index = await server.register_namespace(namespace)
    equipment = await server.nodes.objects.add_object(ua.NodeId("Fixture", index), "Fixture")
    nodes = []
    created_at = time.monotonic()
    points = stress["points"] if stress else 1
    for ordinal in range(points):
        if stress and stress.get("nodes_per_group") and ordinal % stress["nodes_per_group"] == 0:
            group = stress["group_prefix"] + str(ordinal // stress["nodes_per_group"])
            parent = await equipment.add_object(ua.NodeId(group, index), group)
            print(f"Fixture creation: {ordinal}/{points} points in {time.monotonic()-created_at:.3f}s", flush=True)
        elif not stress or not stress.get("nodes_per_group"):
            parent = equipment
        name = stress["point_prefix"] + str(ordinal) if stress else "Counter"
        node = await parent.add_variable(ua.NodeId(name, index), name, ua.Variant(0, ua.VariantType.UInt64))
        nodes.append((node, f"nsu={namespace};s={name}"))
    if stress:
        print(f"Fixture created {points} points in {time.monotonic()-created_at:.3f}s", flush=True)
        inventory = [{"protocol": {"namespace": "opcua"}, "address": address, "encoding": "u64be",
                      "settings": stress["channel_settings"]} for _, address in nodes]
        Path(stress["inventory"]).write_text(json.dumps(inventory), encoding="utf-8")
    ledger = runpy.run_path(str(Path(__file__).with_name("sent_witness.py")))["SentWitness"](server, stress, nodes) if stress else None
    async with server:
        if not stress:
            await server.historize_node_data_change(nodes[0][0], count=1000)
        (directory / "ready.json").write_text(json.dumps({"endpoint": endpoint, "address": f"nsu={namespace};s=Counter", "browse_root": f"nsu={namespace};s=Fixture"}), encoding="utf-8")
        print(f"READY endpoint={endpoint} address={nodes[0][1]} browse_root=nsu={namespace};s=Fixture", flush=True)
        value = 0
        while not (directory / "stop").exists():
            if stress and Path(stress["stop"]).exists():
                break
            value += 1
            for node, address in nodes:
                await node.write_value(ua.Variant(value, ua.VariantType.UInt64))
            await asyncio.sleep(stress["period_seconds"] if stress else 0.1)
        if ledger:
            ledger.checkpoint()
            Path(stress["finished"]).touch()
            # Keep the same server alive with static final values until owned cleanup;
            # pending Publish responses are still real sends after generation ends.
            while not (directory / "stop").exists():
                await asyncio.sleep(stress["control_poll_seconds"])
            ledger.close()


def rehearse(root):
    with runpy.run_path(str(root / "tools/smoke/storage.py"))["temporary_evidence"]("kyubi-003-native-cli-") as directory:
        env = os.environ.copy()
        env["XDG_CONFIG_HOME"] = str(directory / "profile")
        binary = root / "target/debug/kyubi.exe"
        config = directory / "channels.toml"
        config.write_text('[edge]\nid="native-package-fixture"\nstate_dir=' + json.dumps(str(directory / "state")) + '\nlog_dir=' + json.dumps(str(directory / "raw")) + '\n', encoding="utf-8")
        package = directory / "package"
        packaged = subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(root / "connectors/native-opcua/package.ps1"), "-Executable", str(root / "target/debug/kyubi-opcua-adapter.exe"), "-Output", str(package)], capture_output=True, timeout=30)
        if packaged.returncode:
            raise RuntimeError("Packaging failed: " + packaged.stderr.decode(errors="replace"))

        def cli(*arguments):
            result = subprocess.run([str(binary), "--config", str(config), *map(str, arguments)], capture_output=True, env=env, timeout=60)
            if result.returncode:
                raise RuntimeError(f"{arguments[0]} failed: {result.stderr.decode(errors='replace')}")
            return result.stdout.decode(errors="replace")

        with (directory / "server.log").open("wb") as output:
            server = subprocess.Popen([sys.executable, __file__, "--serve", str(directory)], stdout=output, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic() + 30
                while not (directory / "ready.json").exists():
                    if server.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError("Disposable simulator failed; see " + str(directory / "server.log"))
                    time.sleep(0.1)
                ready = json.loads((directory / "ready.json").read_text())
                review = json.loads(cli("adapters", "review", package, "--json"))
                cli("adapters", "install", package, "--confirm", review["review"], "--trust-code")
                candidate = directory / "source.toml"
                cli("connections", "template", candidate, "--adapter", "kyubi-opcua-native", "--version", "0.1.0", "--id", "native-plc")
                text = candidate.read_text(encoding="utf-8")
                text = text.replace('endpoint = ""', 'endpoint = ' + json.dumps(ready["endpoint"]))
                text = text.replace('browse_root = "i=85"', 'browse_root = ' + json.dumps(ready["browse_root"]))
                text = text.replace('security_mode = "sign_and_encrypt"', 'security_mode = "none"').replace('acknowledge_insecure = "false"', 'acknowledge_insecure = "true"')
                channel = '{protocol={namespace="opcua"},address=' + json.dumps(ready["address"]) + ',encoding="u64be",settings={sampling_interval_ms="",queue_size=""}}'
                text = text.replace("channels = []", "channels = [" + channel + "]")
                candidate.write_text(text, encoding="utf-8")
                discovery = cli("connections", "discover", candidate, "--id", "native-plc")
                (directory / "discovery.log").write_text(discovery, encoding="utf-8")
                assert ready["address"] in discovery, discovery
                assert "incomplete snapshot" not in discovery, discovery
                cli("connections", "test", candidate)
                review = cli("connections", "review", candidate)
                digest = next(line.removeprefix("Review digest: ") for line in review.splitlines() if line.startswith("Review digest: "))
                cli("connections", "apply", candidate, "--confirm", digest)
                startup = subprocess.STARTUPINFO()
                startup.dwFlags = subprocess.STARTF_USESHOWWINDOW
                startup.wShowWindow = subprocess.SW_HIDE
                prefix = directory / "run"
                result = subprocess.run([str(Path(tempfile.gettempdir()) / "kyubi-003-console.exe"), str(binary), str(config), str(prefix), "-", "15000"], env=env, creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup, timeout=45)
                assert result.returncode == 0, prefix.with_suffix(".err").read_text()
                records = cli("read", "--last", "100", "--json")
                readings = [json.loads(line) for line in records.splitlines() if line.startswith("{") and json.loads(line).get("kind") == "reading"]
                assert readings, records
                assert all(row["plc_tag"].startswith("native-plc ") for row in readings), readings
                verified = cli("verify")
                assert "Hash chain: OK" in verified, verified
                (directory / "verify.log").write_text(verified, encoding="utf-8")
                (directory / "read.jsonl").write_text(records, encoding="utf-8")
                independent_history(package, directory, tomllib.loads(text)["source"][0])
                print(f"PASS native executable package install/discover/test/apply/run; {len(readings)} sealed readings; independent WAL verification")
            finally:
                (directory / "stop").touch()
                try:
                    server.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    server.terminate()  # Only this disposable simulator child.
                    server.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serve", type=Path)
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--stress", type=Path, help="Owned measurement profile; reuses this simulator's counter loop")
    arguments = parser.parse_args()
    if arguments.serve:
        asyncio.run(serve(arguments.serve, arguments.port,
                          json.loads(arguments.stress.read_text(encoding="utf-8")) if arguments.stress else None))
    else:
        rehearse(Path(__file__).resolve().parents[3])
