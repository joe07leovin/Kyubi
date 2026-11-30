"""Demo MQTT client. Requests and independent approvals are separate commands."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import time
import tomllib
import uuid
from prepare import tool, ROOT

if __name__ == "__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("demo",type=Path)
    p.add_argument("action",choices=("request","approve","watch"))
    p.add_argument("--as",dest="actor",required=True,choices=("consumer-a","consumer-c","operator-b","observer"))
    p.add_argument("--value",type=int)
    p.add_argument("--id")
    p.add_argument("--target",default="setpoint")
    p.add_argument("--reason",default="local simulator demo")
    p.add_argument("--gateway",type=Path,default=ROOT/"target/debug/kyubi-gateway")
    a=p.parse_args();demo=a.demo.resolve()
    config=tomllib.loads((demo/"gateway.toml").read_text())
    passwords=json.loads((demo/"credentials.json").read_text())
    connection=["-h",config["intake"]["settings"]["broker_host"],"-p",str(config["intake"]["settings"]["broker_port"]),"-u",a.actor,"-P",passwords[a.actor]]
    if a.action=="watch":
        args=[tool("mosquitto_sub"),*connection,"-v","-t",f"kyubi-result/{config['edge']}/#"]
        if a.actor=="observer":
            args += ["-t","kokonoe/#"]
        subprocess.run(args,check=True)
    else:
        identity=a.id or str(uuid.uuid4())
        if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}",identity):
            p.error("id must contain 1..64 letters, digits, underscores or hyphens")
        digest=json.loads(subprocess.check_output([str(a.gateway),"--config",str(demo/"gateway.toml"),"--describe"],text=True))["policyDigest"]
        if a.action=="request":
            # The programs the signed approval policy lets ask without a key (prepare.py).
            if a.actor not in ("consumer-a","consumer-c") or a.value is None:
                p.error("request requires consumer-a or consumer-c and --value")
            now=time.time_ns()//1_000_000
            body=dict(id=identity,target=a.target,value=a.value,issued_at_ms=now,expires_at_ms=now+30000,policy_digest=digest,reason=a.reason)
            requests=demo/"requests";requests.mkdir(exist_ok=True)
            path=requests/f"{identity}.json"
            if path.exists():
                old=json.loads(path.read_text())
                if any(old[k]!=body[k] for k in ("target","value","policy_digest","reason")):
                    p.error("id already belongs to different intent")
                body=old  # Preserve issue/expiry timestamps for an identical retry.
            else:
                with path.open("x") as f:
                    json.dump(body,f)
        else:
            # An approval is a security key's signature, made in the browser and carried by the
            # screens' inbox; a broker message can only ask. Sent anyway, the gateway refuses it.
            print("Note: approvals need a security key through the screens (Site, Writes); over MQTT the gateway refuses this approval.")
            if a.id is None:
                p.error("approve needs --id")
            body=dict(id=identity,policy_digest=digest)
        subprocess.run([tool("mosquitto_pub"),*connection,"-q","1","-t",f"kyubi-command/{config['edge']}/{a.actor}/{a.action}","-m",json.dumps(body)],check=True)
        print(f"Sent {a.action} {identity}; check the application receipt in watch (MQTT PUBACK is not durable acceptance).")
