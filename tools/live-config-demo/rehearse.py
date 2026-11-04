"""Isolated live-mapping test: Python OPC UA -> unchanged collector -> new MQTT topics.
Requires asyncua (tools/batch-demo/requirements.txt) and local Mosquitto tools.
No Docker, plant writes, ignored tests or existing services are used.
"""
import argparse
import csv
import importlib.util
import io
import json
import os
from pathlib import Path
import queue
import signal
import socket
import subprocess
import threading
import time

ROOT=Path(__file__).resolve().parents[2]
def module(name,path):
    spec=importlib.util.spec_from_file_location(name,path)
    result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result
batch=module("batch_prepare",ROOT/"tools/batch-demo/prepare.py")
command=module("command_prepare",ROOT/"tools/command-demo/prepare.py")
def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1",0));return s.getsockname()[1]
def run(out,binary,python,check_operations=False):
    out=out.resolve();out.mkdir(parents=True,exist_ok=False)
    plc_port,broker_port=port(),port();demo=batch.prepare(out/"demo",1,plc_port,broker_port)
    config=demo/"channels.toml";text=config.read_text().replace("publish_unmapped = false","publish_unmapped = true")
    index=text.index("\n[weft]")
    text=text[:index]+'\n[[opcua.device.channel]]\nnode = "nsu=urn:selvedge:demo:batch;s=U200.TK-201.feed_level"\nencoding = "f64be"\n'+text[index:]
    if check_operations:
        index=text.index("\n[weft]")
        idle=f'''
[[opcua.device]]
id="idle-plc"
endpoint="opc.tcp://127.0.0.1:{plc_port}"
security={{mode="none",acknowledge_insecure=true}}
identity={{kind="anonymous"}}
publishing_interval_ms=100
timeouts={{connect_ms=1000,session_ms=2000,close_ms=100,session_close_ms=1000,dead_session_ms=15000}}
[[opcua.device.channel]]
node="nsu=urn:selvedge:demo:batch;s=U200.TK-201.feed_temperature"
encoding="f64be"
'''
        text=text[:index]+idle+text[index:]
    config.write_text(text)
    passwd=out/"passwd";subprocess.run([command.tool("mosquitto_passwd"),"-c","-b",str(passwd),"selvedge","isolated-live-demo"],check=True,capture_output=True)
    acl=out/"acl";acl.write_text("user selvedge\ntopic readwrite weft/#\ntopic readwrite weft-meta/#\ntopic readwrite spBv1.0/#\n")
    broker=out/"mosquitto.conf";broker.write_text(f"listener {broker_port} 127.0.0.1\nallow_anonymous false\npassword_file {passwd}\nacl_file {acl}\npersistence false\n")
    env=dict(os.environ,SELVEDGE_MQTT_PASSWORD="isolated-live-demo",NO_COLOR="1")
    processes=[];files=[];messages=queue.Queue();seen=[]
    def start(name,args):
        f=(out/f"{name}.log").open("w");files.append(f)
        p=subprocess.Popen(args,stdout=f,stderr=subprocess.STDOUT,env=env);processes.append(p);return p
    def until(predicate,description,timeout=20):
        deadline=time.monotonic()+timeout
        while time.monotonic()<deadline:
            result=predicate()
            if result:return result
            if any(p.poll() is not None for p in processes):raise RuntimeError(f"process stopped: {description}; {out}")
            time.sleep(.05)
        raise TimeoutError(f"{description}; {out}")
    def call(args):
        result=subprocess.run([str(binary),"--config",str(config),*args],env=env,capture_output=True,text=True,timeout=20)
        if result.returncode:raise RuntimeError(f"{args}: {result.stderr}")
        return result.stdout
    def receive(predicate,description,timeout=20):
        deadline=time.monotonic()+timeout
        while time.monotonic()<deadline:
            try:t,d=messages.get(timeout=.2)
            except queue.Empty:continue
            seen.append((t,d))
            if predicate(t,d):return t,d
        raise TimeoutError(f"{description}: last messages {seen[-5:]}; {out}")
    def edit_export(signal_name,path):
        call(["mapping","export","--device","batch-plc","--out",str(path)])
        rows=list(csv.reader(io.StringIO(path.read_text(encoding="utf-8-sig"))))
        header=rows[1]
        rows=rows[:2]+[r for r in rows[2:] if r[header.index("address")]=="nsu=urn:selvedge:demo:batch;s=U200.TK-201.feed_level"]
        assert len(rows)==3,rows
        for row in rows[2:]:
            for key,value in dict(site="pbg",area="mixing",unit="u200",equipment="tk-201",signal=signal_name,status="confirmed",equipment_class="tank",measures="level",eng_unit="m").items():
                if key in header:row[header.index(key)]=value
        with path.open("w",encoding="utf-8-sig",newline="") as stream:csv.writer(stream).writerows(rows)
        call(["mapping","import",str(path),"--yes","--by","live-demo-engineer"])
    try:
        start("simulator",[str(python),str(ROOT/"tools/batch-demo/simulator.py"),"--signals",str(demo/"signals.json"),"--port",str(plc_port)])
        until(lambda:"READY:" in (out/"simulator.log").read_text(),"simulator")
        start("broker",[command.tool("mosquitto"),"-c",str(broker),"-v"])
        until(lambda:"running" in (out/"broker.log").read_text(),"broker")
        sub=subprocess.Popen([command.tool("mosquitto_sub"),"-h","127.0.0.1","-p",str(broker_port),"-u","selvedge","-P","isolated-live-demo","-t","weft/#","-q","1","-F","%t %p"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True);processes.append(sub)
        def pump():
            for line in sub.stdout:
                try:
                    topic,payload=line.rstrip("\r\n").split(" ",1)
                    messages.put((topic,None if not payload else json.loads(payload)))
                except (ValueError,json.JSONDecodeError):pass
        threading.Thread(target=pump,daemon=True).start()
        collector=start("collector",[str(binary),"--config",str(config),"run"])
        receive(lambda t,d:isinstance(d,dict) and "value" in d,"initial telemetry")
        if check_operations:
            def status():return json.loads(call(["status","--json"]))
            def ready():
                try:
                    snapshot=status()
                    return snapshot if snapshot["freshness"]=="Fresh" and snapshot["append_us"] is not None and len(snapshot["faces"])==2 and all(f["puback_us"] is not None and f["backlog_records"] is not None for f in snapshot["faces"]) else None
                except RuntimeError:return None
            measured=until(ready,"measured operations status")
            assert measured["phase"]=="running" and measured["decision"]["outcome"]=="Started",measured
            assert all(f["broker"]["port"]==broker_port for f in measured["faces"]),measured
            idle=next(d for d in measured["sources"] if d["device"]=="idle-plc")
            assert idle["link"]["state"]=="up",idle
            def idle_health():
                sample=next(d for d in status()["sources"] if d["device"]=="idle-plc")
                return sample if sample["link"]["at_ms"]>idle["link"]["at_ms"] and sample["received_values"]==idle["received_values"] else None
            until(idle_health,"idle source remains healthy without value changes",timeout=15)
            (out/"operations-live.json").write_text(json.dumps(measured,indent=2))
        edit_export("level",out/"first.csv")
        old,_=receive(lambda t,d:t.endswith("/tk-201/level/state") and isinstance(d,dict),"first live mapping")
        first_status=json.loads((demo/"state/runtime-status.json").read_text())
        assert first_status["outcome"]=="Activated",first_status
        edit_export("feed-level",out/"second.csv")
        new,_=receive(lambda t,d:t.endswith("/tk-201/feed-level/state") and isinstance(d,dict),"renamed live mapping")
        # Clears may arrive before the new birth; include messages already consumed.
        until(lambda:any(t==old and d is None for t,d in seen),"old retained topic cleared")
        active=json.loads((demo/"state/runtime-status.json").read_text())
        assert active["outcome"]=="Activated" and active["importRef"],active
        # Fixed edge changes require restart; old source/map continue.
        config.write_text(text.replace('id = "batch-demo"','id = "different-edge"'))
        until(lambda:json.loads((demo/"state/runtime-status.json").read_text())["outcome"]=="Rejected","restart-required decision")
        rejected=json.loads((demo/"state/runtime-status.json").read_text())
        assert rejected["activeDigest"]==active["activeDigest"] and "fixed runtime settings" in rejected["reason"],rejected
        receive(lambda t,d:t==new and isinstance(d,dict),"telemetry after rejected change")
        assert collector.poll() is None
        collector.send_signal(signal.SIGINT);collector.wait(timeout=20)
        assert collector.returncode==0,(out/"collector.log").read_text()
        config.write_text(text)  # Restore the isolated fixture's original connection reference.
        rows=[json.loads(line) for line in call(["read","--last","500","--json"]).splitlines() if line.startswith("{")]
        values=[r for r in rows if r.get("kind")=="reading"]
        assert len(values)>=3,rows
        gaps=[r for r in rows if r.get("kind")=="gap"]
        assert len(gaps)==(2 if check_operations else 1),gaps  # Only normal shutdown; neither mapping change reconnected the source.
        if check_operations:
            processes.remove(collector)
            until(lambda:status()["freshness"]=="Stale","stopped process freshness",timeout=10)
            (out/"operations-stale.json").write_text(json.dumps(status(),indent=2))
            restarted=start("restarted",[str(binary),"--config",str(config),"run"])
            until(lambda:status()["instance"]!=measured["instance"],"new process instance")
            fresh=status();assert fresh["sealed_values"]<measured["sealed_values"]+10,fresh
            (out/"operations-restart.json").write_text(json.dumps(fresh,indent=2))
            restarted.send_signal(signal.SIGINT);restarted.wait(timeout=20);assert restarted.returncode==0
            processes.remove(restarted)
        audit=call(["read","--last","500"]);(out/"audit.txt").write_text(audit)
        assert audit.count("runtime Activated")>=2 and "runtime Rejected" in audit and "runtime Started" in audit,audit
        verified=call(["verify"]);(out/"verify.txt").write_text(verified)
        (out/"messages.json").write_text(json.dumps(seen,indent=2))
        print(f"PASS: same collector, live mapping + rename, old topic cleared, sealed activation/import refs, invalid fixed setting kept old runtime, no reconnect gaps; WAL verified. operations={check_operations}; Evidence: {out}")
    finally:
        for p in reversed(processes):
            if p.poll() is None:
                p.terminate()
                try:p.wait(timeout=10)
                except subprocess.TimeoutExpired:p.kill();p.wait()
        for f in files:f.close()
if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("out",type=Path);p.add_argument("--binary",type=Path,required=True);p.add_argument("--python",type=Path,default=Path(os.sys.executable));p.add_argument("--check-operations",action="store_true");a=p.parse_args();run(a.out,a.binary.resolve(),a.python.absolute(),a.check_operations)
