"""Audit-first return-path rehearsal. Uses an existing OPC PLC on localhost:50000.
Creates its own broker/collector/gateway; never stops other services.
The simulator value is restored through a second audited, approved command.
"""
import argparse
import json
import os
from pathlib import Path
import queue
import signal
import socket
import subprocess
import threading
import time
from prepare import prepare, tool

def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]

def run(out, binary, gateway):
    broker_port = port()
    prepare(out, broker_port)
    users = json.loads((out / "credentials.json").read_text())
    env = dict(os.environ, KYUBI_MQTT_USERNAME="reader", KYUBI_GATEWAY_MQTT_USERNAME="gateway", KYUBI_MQTT_PASSWORD=users["reader"], KYUBI_GATEWAY_MQTT_PASSWORD=users["gateway"], NO_COLOR="1")
    processes, files, messages, seen = [], [], queue.Queue(), []
    def start(name, args):
        log = (out / f"{name}.log").open("w")
        files.append(log)
        p = subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT)
        processes.append(p)
        return p
    def until(predicate, description, timeout=20):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            value = predicate()
            if value:
                return value
            if any(p.poll() is not None for p in processes):
                raise RuntimeError(f"process exited while waiting for {description}; logs: {out}")
            time.sleep(.05)
        raise TimeoutError(f"{description}; logs: {out}")
    def connection(user):
        return ["-h", "127.0.0.1", "-p", str(broker_port), "-u", user, "-P", users[user]]
    def publish(user, action, body, retained=False):
        args = [tool("mosquitto_pub"), *connection(user), "-q", "1", "-t", f"kyubi-command/return-demo/{user}/{action}", "-m", json.dumps(body)]
        if retained:
            args.append("-r")
        subprocess.run(args, check=True, capture_output=True, timeout=5)
    def receive(predicate, description, timeout=20):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                topic, data = messages.get(timeout=min(.2, max(.01, deadline-time.monotonic())))
            except queue.Empty:
                continue
            seen.append((topic, data))
            if predicate(topic, data):
                return data
        raise TimeoutError(f"{description}; messages={seen[-8:]}; logs: {out}")
    changed, original, restored = False, None, False
    try:
        start("broker", [tool("mosquitto"), "-c", str(out/"mosquitto.conf"), "-v"])
        def broker_ready():
            try:
                with socket.create_connection(("127.0.0.1",broker_port), .1):
                    return True
            except OSError:
                return False
        until(broker_ready, "broker")
        sub = subprocess.Popen([tool("mosquitto_sub"), *connection("observer"), "-q", "1", "-t", "kyubi-result/#", "-t", "kokonoe/#", "-F", "%t %p"], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        processes.append(sub)
        def pump():
            for line in sub.stdout:
                try:
                    topic, body = line.rstrip().split(" ",1)
                    messages.put((topic,json.loads(body)))
                except (ValueError, json.JSONDecodeError):
                    pass
        threading.Thread(target=pump, daemon=True).start()
        start("collector", [str(binary), "--config", str(out/"channels.toml"), "run"])
        baseline = receive(lambda t,d: t.startswith("kokonoe/") and d.get("quality") == "good" and "value" in d, "first durable Source/Kokonoe value")
        original = int(baseline["value"])
        digest = json.loads(subprocess.check_output([str(gateway), "--config", str(out/"gateway.toml"), "--describe"],env=env,text=True))["policyDigest"]
        start("gateway", [str(gateway), "--config", str(out/"gateway.toml")])
        until(lambda: "READY gateway" in (out/"gateway.log").read_text(), "gateway")
        # Wait for its MQTT5 subscription acknowledgement, not an arbitrary sleep.
        until(lambda: "kyubi-command/return-demo/+/+" in (out/"broker.log").read_text(), "gateway command subscription")
        def request(identity, user, value):
            now = time.time_ns()//1_000_000
            body = dict(id=identity,target="setpoint",value=value,issued_at_ms=now,expires_at_ms=now+30000,policy_digest=digest,reason="isolated simulator rehearsal")
            publish(user,"request",body)
            receive(lambda t,d:d.get("id")==identity and d.get("state")=="Pending", f"{identity} durable pending")
            return body
        value = original+1 if original < 32767 else original-1
        competing = value+1 if value < 32767 else value-1
        first = request("roundtrip-1","consumer-a",value)
        request("competing-2","consumer-c",competing)
        approvals = "\n".join(json.dumps(dict(id=i,policy_digest=digest)) for i in ("roundtrip-1","competing-2"))+"\n"
        subprocess.run([tool("mosquitto_pub"), *connection("operator-b"), "-q", "1", "-t", "kyubi-command/return-demo/operator-b/approve", "-l"], input=approvals, text=True, capture_output=True, check=True, timeout=5)
        # Consume interleaved receipts without depending on scheduler ordering.
        got_busy, got_confirmed, got_kokonoe = False,False,False
        deadline = time.monotonic()+20
        while not (got_busy and got_confirmed and got_kokonoe):
            data = receive(lambda t,d: True, "confirmation and Busy", timeout=max(.1,deadline-time.monotonic()))
            got_busy |= data.get("id")=="competing-2" and data.get("state")=="Refused(TargetBusy)"
            got_confirmed |= data.get("id")=="roundtrip-1" and data.get("state")=="Confirmed"
            got_kokonoe |= str(data.get("value"))==str(value) and data.get("quality")=="good"
            if time.monotonic()>deadline:
                raise TimeoutError(f"roundtrip states {(got_busy,got_confirmed,got_kokonoe)}")
        changed = True
        publish("consumer-a","request",first)
        duplicate=receive(lambda t,d:d.get("id")=="roundtrip-1" and d.get("duplicate")==True, "idempotent duplicate")
        assert duplicate["state"]=="Confirmed", duplicate
        # Exercise retained protection even when published to a live subscription.
        publish("consumer-a","request",dict(first,id="retained-3"),retained=True)
        receive(lambda t,d: d.get("error")=="retained, oversized or rate-limited input", "retained refusal")
        request("restore-4","consumer-a",original)
        publish("operator-b","approve",dict(id="restore-4",policy_digest=digest))
        receive(lambda t,d:d.get("id")=="restore-4" and d.get("state")=="Confirmed", "audited restoration")
        restored=True
        # Stop only processes owned by this script; collector writes its normal gaps.
        for p in reversed(processes):
            if p.poll() is None:
                p.send_signal(signal.SIGINT)
                p.wait(timeout=15)
        write_read = subprocess.run([str(binary),"--config",str(out/"channels.toml"),"read","--log",str(out/"state/write"),"--last","100"],check=True,capture_output=True,text=True,timeout=10).stdout
        (out/"audit.txt").write_text(write_read)
        assert write_read.count("Attempt {")==2, write_read
        assert "TargetBusy" in write_read and "Confirmed" in write_read and "IngressRefused" in write_read, write_read
        for kind in ("raw","write"):
            check=subprocess.run([str(binary),"--config",str(out/"channels.toml"),"verify","--log",str(out/f"state/{kind}")],capture_output=True,text=True,timeout=10)
            (out/f"verify-{kind}.txt").write_text(check.stdout+check.stderr)
            check.check_returncode()
        (out/"messages.json").write_text(json.dumps(seen,indent=2))
        print(f"PASS: MQTT -> audited approval -> OPC UA -> raw WAL -> Kokonoe -> MQTT confirmation; competing user Busy; duplicate no rewrite; live retained refused; restored {original}; both logs verify. Evidence: {out}")
    finally:
        for p in reversed(processes):
            if p.poll() is None:
                p.terminate()
                try:
                    p.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    p.kill();p.wait()
        for f in files:
            f.close()
        if changed and not restored:
            print(f"Simulator may still hold the demo value; restore {original} through the gateway. Evidence: {out}")

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("out",type=Path)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--gateway",type=Path,required=True)
    a=p.parse_args()
    run(a.out.resolve(),a.binary.resolve(),a.gateway.resolve())
