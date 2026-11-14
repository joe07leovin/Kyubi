"""Run a declared real HTTP sender against the actual native listener and process exchange."""
import argparse
from pathlib import Path
import re
import runpy
import socket
import subprocess
import sys
import time
import tempfile
import tomllib
import uuid
ROOT=Path(__file__).resolve().parents[2]
SHARED=runpy.run_path(str(ROOT/'crates/kyubi-push-source/tests/probe.py'))
EXPAND=runpy.run_path(str(ROOT/'tools/smoke/run.py'))['expand']


def run(case_file,index,binary=None):
    case=tomllib.loads(Path(case_file).read_text())['case'][index]
    policy=tomllib.loads(Path(case_file).with_name('policy.toml').read_text())
    binary=Path(binary or EXPAND(case['artifact'],dict(root=str(ROOT),suffix='.exe' if sys.platform=='win32' else ''))).absolute()
    manifest=tomllib.loads(subprocess.check_output([str(binary),'--package-manifest',binary.name,'0'*64,str(binary.stat().st_size)],text=True))
    with socket.socket() as listener:
        listener.bind(('127.0.0.1',0));port=listener.getsockname()[1]
    work=tempfile.TemporaryDirectory(prefix='kyubi-live-sender-')
    variables=dict(work=work.name,root=str(ROOT),python=sys.executable,owner='kyubi-live-push-'+uuid.uuid4().hex,port=str(port))
    producer,source=None,None
    try:
        for command in EXPAND(case.get('prepare_commands',[]),variables):subprocess.run(command,check=True)
        producer=subprocess.Popen(EXPAND(case['simulator_command'],variables),stdout=subprocess.PIPE,text=True)
        line=producer.stdout.readline().strip();match=re.search(case['ready_line'],line);assert match,'real sender did not announce READY'
        variables.update(match.groupdict())
        values={f['id']:f.get('default','') for f in manifest['setup']['fields']};values.update(EXPAND(case['settings'],variables))
        source=SHARED['Source'](binary,dict(adapter=manifest['id'],values=values),case['channels'],{})
        rows=[];until=time.monotonic()+policy['ack_timeout_ms']/1000
        while len(rows)<3:
            result=source.call(dict(kind='read',limit=policy['samples']));assert result['kind']=='events',str(result)
            rows += [event['sample'] for event in result['events'] if event['kind']=='reading']
            assert time.monotonic()<until,'real sender did not produce readings'
            time.sleep(policy['poll_ms']/1000)
        source.call(dict(kind='read',limit=policy['samples']))
        import json
        for sample in rows:
            value=json.loads(bytes(sample['payload']));assert value['measurement']=='cpu' and value['tags']==dict(host='fixture') and value['field']=='temperature' and value['value']==21
            assert sample['source_time_ms']==1700000000001
        print('PASS: pinned Telegraf output posts real gzip HTTP; measurement, tags, field and source time survive')
    finally:
        if source is not None:source.stop()
        if producer is not None:
            producer.terminate();producer.wait(timeout=SHARED['DEFAULTS']['request_timeout_ms']/1000);producer.stdout.close()
        for command in EXPAND(case.get('cleanup_commands',[]),variables):subprocess.run(command,check=True)
        work.cleanup()

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('case_file');parser.add_argument('--case-index',type=int,default=1);parser.add_argument('--binary');args=parser.parse_args();run(args.case_file,args.case_index,args.binary)
