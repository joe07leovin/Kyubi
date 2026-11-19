"""Probe the actual private source process plus concurrent HTTP senders. No WAL bypass."""
from concurrent.futures import ThreadPoolExecutor
import gzip
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import time
import tomllib
ROOT=Path(__file__).resolve().parents[3]
DEFAULTS=tomllib.loads((ROOT/'config/source-process-defaults.toml').read_text())

class Source:
    def __init__(self,binary,settings,channels,credentials,environment=None):
        self.child=subprocess.Popen([str(binary),'--request-bytes',str(DEFAULTS['request_bytes']),'--reply-bytes',str(DEFAULTS['response_bytes']),'--json-depth',str(DEFAULTS['json_depth'])],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=environment)
        self.serial=0;self.offer=None
        try:
            self.call(dict(kind='describe'))
            self.opened=self.call(dict(kind='open',connection='push-fixture',purpose='collect',settings=settings,channels=channels,credentials=credentials))
            assert self.opened['kind']=='opened','listener did not open: '+str(self.opened)
        except BaseException:
            self.stop();raise
    def call(self,operation):
        self.serial+=1
        self.child.stdin.write(json.dumps(dict(version=4,request_id=self.serial,operation=operation))+'\n');self.child.stdin.flush()
        line=self.child.stdout.readline();assert line,'native source exited without a response'
        result=json.loads(line);assert result['request_id']==self.serial
        return result['result']
    def stop(self):
        if self.child.poll() is None:self.child.kill()
        self.child.wait(timeout=DEFAULTS['close_timeout_ms']/1000)
        for stream in [self.child.stdin,self.child.stdout,self.child.stderr]:stream.close()


def probe(name,binary=None,profile=None,fixture_override=None):
    case=tomllib.loads((ROOT/'connectors'/name/'smoke.toml').read_text())['case'][0]
    fixture=tomllib.loads((ROOT/'connectors'/name/'fixture.toml').read_text())
    if fixture_override: fixture.update(json.loads(Path(fixture_override).read_text()))
    environment=dict(os.environ)
    if profile:
        import hashlib
        path=Path(profile).resolve(); content=path.read_bytes()
        environment['KYUBI_PACKAGE_DATA_V1']=json.dumps({'translation-profile.json':dict(path=str(path),sha256=hashlib.sha256(content).hexdigest(),bytes=len(content))})
    policy=tomllib.loads((ROOT/'connectors'/name/'policy.toml').read_text())
    binary=Path(binary or ROOT/'target/debug'/(name+('.exe' if os.name=='nt' else ''))).absolute()
    manifest=tomllib.loads(subprocess.check_output([str(binary),'--package-manifest',binary.name,'0'*64,str(binary.stat().st_size)],text=True,env=environment))
    with socket.socket() as listener:
        listener.bind(('127.0.0.1',0));port=listener.getsockname()[1]
    values={f['id']:f.get('default','') for f in manifest['setup']['fields']};values['listen']='127.0.0.1:'+str(port)
    settings=dict(adapter=manifest['id'],values=values);channels=case['channels']
    source=None
    def post(body,token='fixture-token',encoding=None,path=None):
        connection=HTTPConnection('127.0.0.1',port,timeout=fixture['producer_timeout_ms']/1000)
        headers={'Content-Type':fixture['content_type'],'Authorization':fixture['auth_scheme']+' '+token}
        if encoding:headers['Content-Encoding']=encoding
        try:
            connection.request('POST',path or fixture['path'],body,headers);response=connection.getresponse();return response.status,response.read(fixture['response_bytes'])
        except OSError:return 0,b''
        finally:connection.close()
    def open_source():return Source(binary,settings,channels,dict(token='fixture-token'),environment)
    def read(limit=1):
        response=source.call(dict(kind='read',limit=limit))
        if response['kind']=='positioned':
            assert source.offer is None,'a batch was offered while another awaits its seal'
            source.offer=response['token'];response=response['batch']
        return response
    def seal():
        token,source.offer=source.offer,None
        assert source.call(dict(kind='sealed_through',token=token))['kind']=='sealed_through'
    def take(count):
        accepted=[];until=time.monotonic()+policy['body_timeout_ms']/1000
        while len(accepted)<count:
            if source.offer is not None:seal()
            response=read();assert response['kind']=='events',str(response)
            accepted += [e['sample'] for e in response['events'] if e['kind']=='reading']
            assert time.monotonic()<until,'HTTP observations did not enter the bounded source queue'
            if not response['events']:time.sleep(policy['poll_ms']/1000)
        return accepted
    with ThreadPoolExecutor(max_workers=policy['connections']) as pool:
        try:
            source=open_source()
            assert source.call(dict(kind='browse',cursor=None,limit=policy['channels']))['channels']==channels
            assert post(fixture['valid_batch'].encode(),token='wrong')[0]==401
            pending=pool.submit(post,gzip.compress(fixture['valid_batch'].encode()),encoding='gzip')
            first=take(1);assert not pending.done(),'a queued/offered row must not produce HTTP success'
            assert source.call(dict(kind='read',limit=0))['kind']=='failed'
            assert not 200<=pending.result()[0]<300,'an invalid Read must fail closed without confirmation'
            source.stop();source=open_source()
            pending=pool.submit(post,gzip.compress(fixture['valid_batch'].encode()),encoding='gzip')
            repeated=take(1);assert repeated==first,'protocol refusal changed retry bytes'
            first=repeated
            second=take(fixture['accepted']-1);assert not pending.done(),'the last offer still needs its sealed-through receipt'
            seal();assert pending.result()[0]==204
            assert all(s['source_time_ms'] is not None for s in first+second)
            for sample in first+second:assert json.loads(bytes(sample['payload']))['identity']
            # A following Read is not a receipt: it is refused, and the sender is never told 2xx.
            pending=pool.submit(post,fixture['valid_batch'].encode());take(1)
            assert read()['kind']=='failed','a Read before the sealed-through receipt must be refused'
            assert not 200<=pending.result()[0]<300,'HTTP success was sent before Kyubi reported the readings sealed'
            source.stop();source=open_source()
            # A malformed sibling is refused by cause; its valid sibling is taken first.
            pending=pool.submit(post,fixture['partial_batch'].encode())
            take(fixture['partial_accepted']);assert not pending.done()
            seal();status,body=pending.result();assert status==400 and json.loads(body)['errors']
            assert post(b'x'*(policy['body_bytes']+1))[0]==413
            assert post(gzip.compress(b'x'*(policy['decoded_bytes']+1)),encoding='gzip')[0]==413
            if fixture.get('alternate_path'):
                pending=pool.submit(post,fixture['valid_batch'].encode(),path=fixture['alternate_path'])
                take(fixture['accepted']);seal();assert pending.result()[0]==204
            assert post(b'not gzip',encoding='gzip')[0]==400
            # Close with an offered batch is cancellation, never confirmation.
            pending=pool.submit(post,fixture['valid_batch'].encode());take(1)
            assert source.call(dict(kind='close'))['kind']=='closed'
            assert not 200<=pending.result()[0]<300
            source.stop();source=open_source()
            # Crash after an offered row: no HTTP 2xx, retry bytes are recognisable.
            pending=pool.submit(post,fixture['valid_batch'].encode());offered=take(1)[0]
            source.stop();source=None;assert not 200<=pending.result()[0]<300
            source=open_source();pending=pool.submit(post,fixture['valid_batch'].encode())
            repeated=take(1)[0];assert repeated==offered,'retry changed original bytes or source time'
            take(fixture['accepted']-1)
            assert source.call(dict(kind='stop_intake'))['kind']=='intake_stopped'
            assert post(fixture['valid_batch'].encode())[0]==503
            seal();drained=read();assert drained['finished']
            assert pending.result()[0]==204
            # Close is cancellation, never a delivery acknowledgement.
            assert source.call(dict(kind='close'))['kind']=='closed'
            source.stop()
            settings['values']['expected_interval_ms']='100'
            source=open_source()
            time.sleep(.15)
            assert not read()['events'], 'silence before first delivery is not loss'
            pending=pool.submit(post,fixture['valid_batch'].encode())
            take(fixture['accepted']);seal();assert pending.result()[0]==204
            time.sleep(.15)
            lost=read()
            assert [e['kind'] for e in lost['events']]==['loss'] and lost['link']=='down', lost
            seal();assert not read()['events'], 'silence must report once'
            pending=pool.submit(post,fixture['valid_batch'].encode())
            take(fixture['accepted']);seal();recovered=read();assert pending.result()[0]==204
            assert recovered['link']=='up', recovered
            source.stop()
            settings['values']['expected_interval_ms']='0'
            source=open_source()
            connection=HTTPConnection('127.0.0.1',port,timeout=3)
            connection.request('GET',policy['status_path'],headers={'Authorization':fixture['auth_scheme']+' fixture-token'})
            response=connection.getresponse()
            assert response.status==200 and json.loads(response.read())['silence_detection']=='disabled'
            connection.close()
            pending=pool.submit(post,fixture['valid_batch'].encode())
            take(fixture['accepted']);seal();assert pending.result()[0]==204
            time.sleep(.15)
            assert not read()['events']
            assert source.call(dict(kind='close'))['kind']=='closed'
            print('PASS: bounded/authenticated HTTP, partial refusal, sealed-through confirmation, exact crash replay and drain')
        finally:
            if source is not None:source.stop()

if __name__=='__main__':
    import argparse
    parser=argparse.ArgumentParser()
    parser.add_argument('name');parser.add_argument('binary',nargs='?')
    parser.add_argument('--profile');parser.add_argument('--fixture')
    args=parser.parse_args()
    probe(args.name,args.binary,args.profile,args.fixture)
