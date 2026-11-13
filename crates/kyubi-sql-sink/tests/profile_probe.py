"""Probe any declared SQL/HTTP profile over its unchanged generic executable."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import socket
import subprocess
import sys
import tempfile
import time
import tomllib
import uuid
ROOT=Path(__file__).resolve().parents[3]
QUERY=runpy.run_path(str(Path(__file__).with_name('container.py')))['query']
PROBE=runpy.run_path(str(Path(__file__).with_name('probe.py')))
EXPAND=runpy.run_path(str(ROOT/'tools/smoke/run.py'))['expand']


def pointer(value,path):
    for key in path.strip('/').split('/'):
        value=value[int(key)] if isinstance(value,list) else value[key]
    return value


def run(folder,real=False,layout=None,query=None,batch_records=None):
    folder=Path(folder).absolute()
    profile=tomllib.loads((folder/'profile.toml').read_text()) if (folder/'profile.toml').exists() else None
    cases=tomllib.loads((folder/'smoke.toml').read_text())['case'];case=cases[1 if real else 0]
    binary=ROOT/'target/debug'/((profile['base'] if profile else folder.name)+('.exe' if os.name=='nt' else ''))
    binary_arguments=['--profile',str(folder/'profile.toml')] if profile else []
    overrides={'layout':'layout.toml'} if layout else {}
    owner='kyubi-profile-'+uuid.uuid4().hex
    with tempfile.TemporaryDirectory(prefix='kyubi-profile-query-') as directory:
        with socket.socket() as listener:
            listener.bind(('127.0.0.1',0));port=listener.getsockname()[1]
        variables=dict(root=str(ROOT),python=sys.executable,owner=owner,port=str(port),receipts=str(Path(directory)/'receipts.jsonl'),work=directory)
        environment=dict(os.environ,**case['environment']);environment['KYUBI_FIXTURE_TOKEN']=environment.get('KYUBI_DATABASE_PASSWORD',environment.get('KYUBI_HTTP_TOKEN','fixture-secret'))
        if layout:
            path=Path(layout).absolute();raw=path.read_bytes()
            environment['KYUBI_FIXTURE_LAYOUT']=str(path)
            environment['KYUBI_PACKAGE_DATA_V1']=json.dumps({'layout.toml':dict(path=str(path),sha256=hashlib.sha256(raw).hexdigest(),bytes=len(raw))})
        if query:environment['KYUBI_FIXTURE_QUERY']=str(Path(query).absolute())
        if profile:
            package=Path(directory)/'package'
            raw=binary.read_bytes()
            subprocess.run([str(binary),*binary_arguments,'--package',str(package),binary.name,hashlib.sha256(raw).hexdigest(),str(len(raw))],check=True,env=environment)
            manifest=tomllib.loads((package/'adapter.toml').read_text())
            assert manifest['data']['profile.toml']=='profile.toml'
            pins=json.loads(environment.get('KYUBI_PACKAGE_DATA_V1','{}'))
            path=package/'profile.toml';raw=path.read_bytes()
            pins['profile.toml']=dict(path=str(path),sha256=hashlib.sha256(raw).hexdigest(),bytes=len(raw))
            environment['KYUBI_PACKAGE_DATA_V1']=json.dumps(pins)
            binary=package/binary.name;binary_arguments=manifest['entry']['arguments']
        before=os.environ.copy();os.environ.update(environment)
        producer=None
        try:
            subprocess.run(['cargo','run','--quiet','--locked','-p','kyubi-sql-sink','--example','readable-fixture','--',directory],cwd=ROOT,check=True)
            if batch_records is not None:
                # The host delivers audit/gap records too. Three readings alone
                # do not exercise asynchronous visibility or a complete batch.
                import contextlib, io
                with contextlib.redirect_stdout(io.StringIO()):
                    reference=runpy.run_path(str(ROOT/'tools/kat/kat.py'))
                previous=reference['g_raw']
                for number in range(1,batch_records+1):
                    body=reference['bodies'][(number-1)%len(reference['bodies'])]
                    digest=reference['envelope_hash'](number,previous,body)
                    (Path(directory)/f'sealed-{number}.bin').write_bytes(reference['stored'](number,previous,body,digest))
                    previous=digest
            for command in EXPAND(case.get('prepare_commands',[]),variables):subprocess.run(command,check=True)
            producer=subprocess.Popen(EXPAND(case['simulator_command'],variables),stdout=subprocess.PIPE,text=True,env=environment)
            ready=producer.stdout.readline();assert ready.startswith('READY '),'profile peer did not announce READY'
            endpoint=ready.strip().split(' ',1)[1]
            PROBE['probe'](binary,endpoint,variables['receipts'],evidence_directory=directory,binary_arguments=binary_arguments,settings_overrides=overrides,count=batch_records or 3)
            if batch_records is not None:
                print(f'PASS: {batch_records} mixed sealed records, exact independent receipt readback and replay')
                return
            if folder.name=='native-webhook':
                from urllib.request import urlopen
                from urllib.parse import urlencode
                selected=tomllib.loads(Path(layout or ROOT/'crates/kyubi-sql-sink/layouts/default.toml').read_text())
                def column(field):return next(c for c in selected['column'] if c['field']==field)
                def path(c):return '/'+('/'.join([c.get('json_scope',''),c['name']]).strip('/'))
                point=column('point');clock=column('source_time');value=next(c for c in selected['column'] if c['field'] in ('value','signed_value'))
                query_parameters=dict(point='temperature',start=1700000000000,end=1700000001000,point_path=path(point),time_path=path(clock))
                with urlopen('http://'+endpoint+'/readings?'+urlencode(query_parameters),timeout=30) as reply:returned=json.load(reply)
                assert len(returned)==3
                assert [pointer(row,path(value)) for row in returned]==[21,22,23]
                print('PASS: selected JSON point/time query returns 21,22,23 once each')
            if real:
                spec=tomllib.loads((folder/'smoke-server.toml').read_text())
                if query:spec.update(tomllib.loads(Path(query).read_text()))
                until=time.monotonic()+spec['deadline_seconds']
                while True:
                    result=QUERY(spec,owner,port,'readable_query');count=QUERY(spec,owner,port,'readable_count')
                    if spec['format']=='json-rows':
                        rows=pointer(json.loads(result),spec['rows_path']);total=pointer(json.loads(count),spec['count_path'])
                        correct=len(rows)==3 and int(total)==3
                    else:correct=result.count('READABLE|')==3 and 'COUNT|3' in count
                    if correct:
                        if spec['format']=='json-rows':
                            columns=spec.get('readable_columns',['point','source_time_ms','value_i64','quality','log_id','position'])
                            projected=[{key:row[key] for key in columns} if isinstance(row,dict) else dict(zip(columns,row)) for row in rows]
                            roles=spec.get('result_fields',dict(point='point',time='source_time_ms',value='value_i64',position='position'))
                            for index,row in enumerate(projected,1):
                                assert row[roles['point']]=='temperature' and int(row[roles['value']])==20+index and int(row[roles['position']])==index
                                clock=row[roles['time']]
                                if isinstance(clock,str) and '-' in clock:
                                    from datetime import datetime,timezone
                                    clock=int(datetime.fromisoformat(clock.replace('Z','+00:00')).replace(tzinfo=timezone.utc).timestamp()*1000)
                                assert int(clock)==1700000000000+index
                        else:
                            lines=[line for line in result.splitlines() if line.startswith('READABLE|')]
                            if spec['format']=='csv':
                                import csv,io
                                lines=[row['_value'] for row in csv.DictReader(io.StringIO('\n'.join(line for line in result.splitlines() if line and not line.startswith('#'))))]
                            assert sorted(lines)==['READABLE|temperature|i64be|'+str(n) for n in (21,22,23)]
                        break
                    assert time.monotonic()<until,'readable rows/count did not reach the confirmed state'
                    time.sleep(spec['poll_seconds'])
                if 'feature_query' in spec:
                    assert spec['feature_expect'] in QUERY(spec,owner,port,'feature_query')
                print('PASS: point/time query returns three typed readings; replay keeps three logical rows')
                print(result.strip())
            else:print('PASS: profile uses the existing generic transport; exact evidence survives replay')
        finally:
            if producer is not None:
                producer.terminate();producer.wait(timeout=120);producer.stdout.close()
            for command in EXPAND(case.get('cleanup_commands',[]),variables):subprocess.run(command,check=True)
            os.environ.clear();os.environ.update(before)

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('profile');parser.add_argument('--real',action='store_true');parser.add_argument('--layout');parser.add_argument('--query');parser.add_argument('--batch-records',type=int);args=parser.parse_args();parser.error('--batch-records must be positive') if args.batch_records is not None and args.batch_records<=0 else None;run(args.profile,args.real,args.layout,args.query,args.batch_records)
