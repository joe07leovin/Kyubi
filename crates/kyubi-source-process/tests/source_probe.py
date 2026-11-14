"""Exercise actual source binaries through the existing private protocol and owned simulators."""
import argparse
import hashlib
import json
import os
import re
import socket
import uuid
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[3]
POLICY = tomllib.loads((ROOT/'config/source-process-defaults.toml').read_text())


def expand(value, variables):
    # The standard smoke runner owns placeholder semantics; do not fork them here.
    import runpy
    return runpy.run_path(str(ROOT/'tools/smoke/run.py'))['expand'](value, variables)


class Session:
    def __init__(self, binary, manifest, settings, channels, directory, fixture_environment, resume=None):
        self.id = 0
        self.token = None
        self.version = 4 if manifest['contract'] == 'source-v4' else 3
        environment = dict(fixture_environment, KYUBI_ADAPTER_DATA_DIRECTORY=str(directory))
        arguments=expand(manifest['entry']['arguments'],dict(request_bytes=str(POLICY['request_bytes']),response_bytes=str(POLICY['response_bytes']),json_depth=str(POLICY['json_depth'])))
        self.child = subprocess.Popen([str(binary), *arguments], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=environment)
        self.exchange(dict(kind='describe'))
        private = {}
        if self.version == 4:
            for field in manifest.get('credentials', []):
                reference = settings['values'].get(field['field'], '')
                if reference:
                    _, name = reference.split(':', 1)
                    private[field['field']] = fixture_environment[name]
        operation = dict(kind='open', connection='probe-source', purpose='collect', settings=settings, channels=channels, resume=resume)
        if self.version == 4:
            operation['credentials'] = private
        result = self.exchange(operation)
        if result['kind'] != 'opened':
            self.crash()
            raise AssertionError('source open failed: '+result['kind']+': '+result.get('reason', ''))

    def exchange(self, operation):
        self.id += 1
        self.child.stdin.write(json.dumps(dict(version=self.version, request_id=self.id, operation=operation))+'\n')
        self.child.stdin.flush()
        line = self.child.stdout.readline()
        if not line:
            raise AssertionError('source ended without a reply')
        reply = json.loads(line)
        assert reply['request_id'] == self.id
        return reply['result']

    def read(self, limit=1):
        result = self.exchange(dict(kind='read', limit=limit))
        if result['kind'] == 'positioned':
            self.token = result['token']
            result = result['batch']
        if result['kind'] != 'read':
            raise AssertionError('source read failed: '+result['kind']+': '+result.get('reason', ''))
        return result['samples']

    def crash(self):
        self.child.kill()
        self.child.wait(timeout=POLICY['close_timeout_ms']/1000)
        for stream in [self.child.stdin, self.child.stdout, self.child.stderr]:
            stream.close()


def run(case_file, case_id=None, binary=None, endpoint=None):
    document = tomllib.loads(Path(case_file).read_text())
    case = next(c for c in document['case'] if not case_id or c['id'] == case_id)
    with tempfile.TemporaryDirectory(prefix='kyubi-source-probe-') as directory:
        work = Path(directory)
        variables = dict(root=str(ROOT), work=str(work), port='0', receipts=str(work/'receipts.jsonl'), python=sys.executable, suffix='.exe' if os.name == 'nt' else '')
        fixture_environment=dict(os.environ, **case.get('environment', {}))
        variables['owner']='kyubi-source-probe-'+uuid.uuid4().hex
        if 'docker' in case.get('requires_commands',[]):
            with socket.socket() as listener:
                listener.bind(('127.0.0.1',0));variables['port']=str(listener.getsockname()[1])
        child = None
        session = None
        try:
            if endpoint is None:
                for command in expand(case.get('prepare_commands',[]),variables):
                    subprocess.run(command,check=True,env=fixture_environment)
                child = subprocess.Popen(expand(case['simulator_command'], variables), stdout=subprocess.PIPE, text=True,env=fixture_environment)
                ready = child.stdout.readline().strip()
                if not ready.startswith('READY '):
                    raise AssertionError('simulator did not become ready')
                match=re.search(case['ready_line'],ready)
                assert match and match['endpoint']==ready.split(' ',1)[1], 'readiness pattern truncated a path or endpoint'
                endpoint = match['endpoint']
            variables['endpoint'] = endpoint
            if 'port' in case.get('settings', {}):
                variables['port'] = endpoint.rsplit(':', 1)[1]
            binary = Path(binary or expand(case['artifact'], variables)).resolve()
            artifact=binary.read_bytes()
            variables.update(artifact_name=binary.name,artifact_hash=hashlib.sha256(artifact).hexdigest(),artifact_bytes=str(len(artifact)),package=str(work/'package'))
            if 'package_command' in case:
                subprocess.run(expand(case['package_command'],variables),check=True,env=fixture_environment)
                package=Path(variables['package'])
                manifest=tomllib.loads((package/'adapter.toml').read_text())
                binary=package/binary.name
                pins={}
                for key,path in manifest.get('data',{}).items():
                    source=package/path;data=source.read_bytes()
                    pins[key]=dict(path=str(source),sha256=hashlib.sha256(data).hexdigest(),bytes=len(data))
                fixture_environment['KYUBI_PACKAGE_DATA_V1']=json.dumps(pins)
            else:
                invocation=expand(case.get('manifest_command',[str(binary),'--package-manifest',binary.name,variables['artifact_hash'],variables['artifact_bytes']]),variables)
                manifest=tomllib.loads(subprocess.run(invocation,capture_output=True,text=True,check=True,env=fixture_environment).stdout)
            values = {f['id']: f.get('default', '') for f in manifest['setup']['fields']}
            values.update(expand(case['settings'], variables))
            settings = dict(adapter=manifest['setup']['id'], values=values)
            channels = expand(case['channels'], variables)
            state = work/'private'
            session = Session(binary, manifest, settings, channels, state, fixture_environment)
            first = session.read()
            assert first, 'a real observation must be returned'
            assert first[0]['source_time_ms'] is not None
            session.crash()
            if case.get('delivery_semantics'):
                session = Session(binary, manifest, settings, channels, state, fixture_environment)
                repeated = session.read()
                assert repeated == first, 'restart must replay exact row bytes and source time'
                token = session.token
                assert session.exchange(dict(kind='sealed_through', token='wrong'))['kind'] == 'failed'
                session.crash()
                session = Session(binary, manifest, settings, channels, state, fixture_environment)
                assert session.read() == first, 'a rejected receipt must not advance progress'
                token = session.token
                assert session.exchange(dict(kind='sealed_through', token=token))['kind'] == 'sealed_through'
                second = session.read()
                assert second and second != first, 'only a sealed receipt may advance the position'
                session.crash()
                session = Session(binary, manifest, settings, channels, state, fixture_environment)
                assert session.read() == first, 'a local cache must not override absent WAL resume'
                session.crash()
                session = Session(binary, manifest, settings, channels, state, fixture_environment, resume=token)
                assert session.read() == second, 'WAL resume must replay the last unsealed row'
                session.crash()
                print('PASS: sealed-through receipt gates progress; exact replay identity and source time')
            else:
                print('PASS: GET-only JSON source returned a declared value and source time')
        finally:
            if session is not None and session.child.poll() is None:
                session.crash()
            if child is not None:
                child.kill()
                child.wait(timeout=POLICY['close_timeout_ms']/1000)
                child.stdout.close()
                for command in expand(case.get('cleanup_commands',[]),variables):
                    subprocess.run(command,check=True,env=fixture_environment)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('case_file')
    parser.add_argument('--case')
    parser.add_argument('--binary')
    parser.add_argument('--endpoint', help='Use an already owned fixture instead of starting one')
    args = parser.parse_args()
    run(args.case_file, args.case, args.binary, args.endpoint)
