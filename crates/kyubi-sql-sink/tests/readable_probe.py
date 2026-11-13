"""Exercise a pinned real destination, replay, then query one point over a time range."""
import argparse
from pathlib import Path
import runpy
import socket
import subprocess
import sys
import tempfile
import tomllib
import uuid
ROOT=Path(__file__).resolve().parents[3]
PROBE=runpy.run_path(str(Path(__file__).with_name('probe.py')))


def run(name):
    folder=ROOT/'connectors'/name
    cases=tomllib.loads((folder/'smoke.toml').read_text())['case']
    case=next(c for c in cases if c['id'].endswith('-server'))
    spec=tomllib.loads((folder/'smoke-server.toml').read_text())
    binary=ROOT/'target/debug'/name
    if sys.platform=='win32':
        binary=binary.with_suffix('.exe')
    owner='kyubi-readable-'+uuid.uuid4().hex
    subprocess.run([sys.executable,str(folder/'smoke_server.py'),'--prepare'],check=True)
    with tempfile.TemporaryDirectory(prefix='kyubi-readable-query-') as work:
        with socket.socket() as listener:
            listener.bind(('127.0.0.1',0));port=listener.getsockname()[1]
        receipts=Path(work)/'receipts.jsonl'
        subprocess.run(['cargo','run','--quiet','--locked','-p','kyubi-sql-sink','--example','readable-fixture','--',work],cwd=ROOT,check=True)
        fixture=subprocess.Popen([sys.executable,str(folder/'smoke_server.py'),owner,str(port),str(receipts)],stdout=subprocess.PIPE,text=True)
        before={key:PROBE['os'].environ.get(key) for key in case['environment']}
        try:
            PROBE['os'].environ.update(case['environment'])
            assert fixture.stdout.readline().startswith('READY '),'real server failed readiness'
            PROBE['probe'](binary,'127.0.0.1:'+str(port),receipts,evidence_directory=work)
            def command(key):
                return subprocess.check_output([a.replace('{owner}',owner) for a in spec[key]],text=True,timeout=spec['command_seconds'])
            result=command('readable_query')
            assert 'READABLE|' in result,'one-point time range query returned no typed readings'
            assert 'COUNT|3' in command('readable_count'),'replay changed companion row count'
            print('PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3 readable rows')
            print(result.strip())
        finally:
            fixture.terminate();fixture.wait(timeout=spec['command_seconds']);fixture.stdout.close()
            subprocess.run([sys.executable,str(ROOT/'tools/smoke/cleanup_container.py'),owner],check=True)
            for key,value in before.items():
                if value is None:PROBE['os'].environ.pop(key,None)
                else:PROBE['os'].environ[key]=value

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('adapter');args=parser.parse_args();run(args.adapter)
