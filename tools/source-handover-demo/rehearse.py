"""Isolated two-device handover/rollback test; no Docker or plant writes.
Uses the existing batch simulator on two ephemeral loopback ports.
"""
import argparse
import importlib.util
import json
import hashlib
import os
from pathlib import Path
import signal
import socket
import subprocess
import time
ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('batch', ROOT/'tools/batch-demo/prepare.py')
batch = importlib.util.module_from_spec(spec)
spec.loader.exec_module(batch)
def port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]
def run(out, binary, python):
    out=out.resolve();out.mkdir(parents=True,exist_ok=False)
    old,new,dead=port(),port(),port()
    demo=batch.prepare(out/'demo',1,old,port())
    config=demo/'channels.toml';state=demo/'state';config_original=config.read_text()
    prefix=config_original.split('[[opcua.device]]')[0]
    # No collection overlay or broker is needed to verify source handover.
    def device(name,endpoint,nodes):
        text=f'\n[[opcua.device]]\nid="{name}"\nendpoint="opc.tcp://127.0.0.1:{endpoint}"\nsecurity={{mode="none",acknowledge_insecure=true}}\nidentity={{kind="anonymous"}}\ntimeouts={{connect_ms=1000,session_ms=2000,close_ms=100,session_close_ms=1000,dead_session_ms=15000}}\n'
        for node in nodes:
            text+=f'[[opcua.device.channel]]\nnode="nsu=urn:kyubi:demo:batch;s={node}"\nencoding="f64be"\n'
        return text
    first='U200.TK-201.feed_level';second='U200.TK-201.feed_temperature';other='U200.R-201.reactor_level'
    def publish(endpoint=old,extra=False,include=True):
        text=prefix+(device('a',endpoint,[first,second] if extra else [first]) if include else '')+device('b',old,[other])
        temporary=config.with_suffix('.new');temporary.write_text(text);temporary.replace(config)
    publish()
    env=dict(os.environ,NO_COLOR='1');processes=[];files=[]
    def start(name,args):
        f=(out/f'{name}.log').open('w');files.append(f)
        p=subprocess.Popen(args,stdout=f,stderr=subprocess.STDOUT,env=env);processes.append(p);return p
    def until(predicate,label,timeout=20):
        end=time.monotonic()+timeout
        while time.monotonic()<end:
            if any(p.poll() is not None for p in processes):raise RuntimeError(f'process exited: {label}; {out}')
            try:
                value=predicate()
                if value:return value
            except (FileNotFoundError,json.JSONDecodeError):pass
            time.sleep(.1)
        raise TimeoutError(f'{label}; {out}')
    def call(*args):
        result=subprocess.run([str(binary),'--config',str(config),*args],env=env,text=True,capture_output=True,timeout=15)
        if result.returncode:raise RuntimeError(result.stderr)
        return result.stdout
    def status():return json.loads((state/'runtime-status.json').read_text())
    def desired():
        h=hashlib.sha256(b'\x73elvedge-runtime-snapshot-v1\0')
        for part in [config.read_bytes(),None,None,None,None]:
            h.update(bytes([part is not None]));h.update(len(part or b'').to_bytes(8,'big'));h.update(part or b'')
        return h.hexdigest()
    def decision(outcome,after):
        expected=desired()
        def matches():
            s=status()
            return s if s['outcome']==outcome and s['rawRecord']!=after and s['candidateDigest']==expected else None
        return until(matches,outcome)
    def rows():return [json.loads(line) for line in call('read','--last','2000','--json').splitlines() if line.startswith('{')]
    def text():return call('read','--last','2000')
    try:
        for name,p in [('old',old),('new',new)]:
            start(name,[str(python),str(ROOT/'tools/batch-demo/simulator.py'),'--signals',str(demo/'signals.json'),'--port',str(p),'--phase-seconds','4'])
            until(lambda:'READY:' in (out/f'{name}.log').read_text(),name)
        collector=start('collector',[str(binary),'--config',str(config),'run','--handover-timeout-ms','2000'])
        until(lambda:(state/'raw/ACKED').exists(),'raw checkpoint')
        until(lambda:len([r for r in rows() if r.get('kind')=='reading'])>=2,'initial readings')
        initial=status();publish(extra=True)
        collection=decision('Activated',initial['rawRecord'])
        assert collector.poll() is None
        publish(new,extra=True);moved=decision('Activated',collection['rawRecord'])
        assert moved['activeDigest']!=collection['activeDigest']
        start_at=time.monotonic();publish(dead,extra=True)
        restored=decision('Restored',moved['rawRecord'])
        assert time.monotonic()-start_at<15,'rollback exceeded rehearsal budget'
        assert restored['activeDigest']==moved['activeDigest'] and 'ready' in restored['reason'],restored
        # A newer desired config supersedes an in-flight failed candidate.
        publish(dead,extra=False);prepared=decision('Prepared',restored['rawRecord'])
        obsolete=prepared['candidateDigest']
        publish(new,extra=False);latest=decision('Activated',prepared['rawRecord'])
        assert latest['activeDigest']!=obsolete
        # Remove/re-add a worker without touching b.
        publish(new,extra=True,include=False);removed=decision('Activated',latest['rawRecord'])
        publish(new,extra=True);decision('Activated',removed['rawRecord'])
        before=text();assert before.count('source b Opened')==1,before
        assert 'runtime Failed' in before and 'runtime Restored' in before,before
        assert 'reconfiguration' in before,before
        current_rows=rows();b_rows=[r for r in current_rows if r.get('kind')=='reading' and 'reactor_level' in r.get('plc_tag','')]
        assert len(b_rows)>=4,b_rows
        assert not [r for r in current_rows if r.get('kind')=='gap' and 'reactor_level' in r.get('name','')],current_rows
        # Verify process restart reconstructs the moved endpoint scope.
        collector.send_signal(signal.SIGINT);collector.wait(timeout=15);assert collector.returncode==0
        processes.remove(collector)
        collector=start('restarted',[str(binary),'--config',str(config),'run','--handover-timeout-ms','2000'])
        until(lambda:'Running;' in (out/'restarted.log').read_text(),'restarted collector')
        until(lambda:text().count('source a Opened')>before.count('source a Opened'),'restart epoch')
        collector.send_signal(signal.SIGINT);collector.wait(timeout=15);assert collector.returncode==0
        processes.remove(collector)
        (out/'audit.txt').write_text(text());(out/'rows.json').write_text(json.dumps(rows(),indent=2))
        (out/'verify.txt').write_text(call('verify'))
        print(f'PASS: collection replacement, endpoint move, failed endpoint rollback, removal/re-add, unaffected b, restart and WAL verification. Evidence: {out}')
    finally:
        for p in reversed(processes):
            if p.poll() is None:
                p.terminate()
                try:p.wait(timeout=10)
                except subprocess.TimeoutExpired:p.kill();p.wait()
        for f in files:f.close()
if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('out',type=Path);p.add_argument('--binary',type=Path,required=True);p.add_argument('--python',type=Path,default=Path(os.sys.executable));a=p.parse_args();run(a.out,a.binary.resolve(),a.python.absolute())
