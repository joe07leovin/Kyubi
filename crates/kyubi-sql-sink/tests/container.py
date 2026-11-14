"""Owned pinned real-server fixture and independent receipt observer."""
import csv
import io
import os
import json
from pathlib import Path
import subprocess
import sys
import time
import tomllib
from urllib.request import Request,urlopen
from urllib.parse import urlencode
import base64


def query(policy, owner, port, key):
    """Execute a declared independent observation for fixtures and tutorials alike."""
    command = policy[key]
    if isinstance(command, list):
        result = subprocess.run([a.replace('{owner}', owner) for a in command], capture_output=True, text=True, timeout=policy['command_seconds'])
        if result.returncode:
            raise RuntimeError('fixture query failed: '+command[0])
        return result.stdout
    http_port = str(port)
    if policy['http_port'] != policy['port']:
        http_port = subprocess.check_output(['docker','port',owner,str(policy['http_port'])+'/tcp'], text=True, timeout=policy['command_seconds']).strip().rsplit(':',1)[1]
    options = dict(policy.get('http_parameters', {}))
    options[policy.get('query_parameter','query')] = command
    request = Request('http://127.0.0.1:'+http_port+policy['http_path']+'?'+urlencode(options))
    if policy.get('http_username'):
        value = base64.b64encode((policy['http_username']+':'+policy['http_password']).encode()).decode()
        request.add_header('Authorization','Basic '+value)
    with urlopen(request, timeout=policy['command_seconds']) as response:
        data = response.read(policy['response_bytes']+1)
        if len(data)>policy['response_bytes']:
            raise RuntimeError('fixture response budget')
    return data.decode()


def main(specification):
    policy = tomllib.loads(Path(specification).read_text())
    if os.environ.get('KYUBI_FIXTURE_QUERY'):
        policy.update(tomllib.loads(Path(os.environ['KYUBI_FIXTURE_QUERY']).read_text()))
    def run(argv):
        result = subprocess.run(argv, capture_output=True, text=True, timeout=policy['command_seconds'])
        if result.returncode:
            raise RuntimeError('fixture command failed: '+argv[0])
        return result.stdout
    if sys.argv[1:] == ['--prepare']:
        inspect = subprocess.run(['docker', 'image', 'inspect', policy['image']], capture_output=True)
        if inspect.returncode:
            subprocess.run(['docker', 'pull', policy['image']], check=True)
        return
    owner, port, receipts = sys.argv[1:]
    def expand(argv):
        return [value.replace('{owner}', owner) for value in argv]
    args = ['docker', 'run', '--pull', 'never', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}', '-p', f"127.0.0.1:{port}:{policy['port']}"]
    for key, value in policy['environment'].items():
        args += ['-e', f'{key}={value}']
    for entry in policy.get('mounts',[]):
        args += ['-v', str(Path(specification).parent/entry['file'])+':'+entry['target']+':ro']
    args += policy.get('docker_arguments',[])
    if policy.get('http_port') and policy['http_port']!=policy['port']:
        args += ['-p','127.0.0.1::'+str(policy['http_port'])]
    args += [policy['image']]
    args += policy.get('arguments',[])
    run(args)
    def execute(key):
        return query(policy, owner, port, key)
    until = time.monotonic()+policy['deadline_seconds']
    while True:
        try:
            execute('probe')
            if policy.get('ready_process') and run(['docker','exec',owner,'cat','/proc/1/comm']).strip()!=policy['ready_process']:
                raise RuntimeError('fixture is still initializing')
            break
        except (RuntimeError, subprocess.TimeoutExpired, OSError):
            if time.monotonic() >= until:
                raise
            time.sleep(policy['poll_seconds'])
    for argv in policy.get('initialize', []):
        run(expand(argv))
    print(f'READY 127.0.0.1:{port}', flush=True)
    seen = {}
    while True:
        try:
            raw = execute('observe')
            if policy['format']=='json-rows':
                value=json.loads(raw)
                for component in policy['rows_path'].strip('/').split('/'):
                    value=value[component]
                rows=[]
                for row in value:
                    rows.append([str(row[int(key)] if isinstance(row,list) else row[key]) for key in policy['row_fields']])
            elif policy['format'] == 'csv':
                lines = [line for line in raw.splitlines() if line and not line.startswith('#')]
                rows = [(r['log'], r['position'], r['_value']) for r in csv.DictReader(io.StringIO('\n'.join(lines)))]
            else:
                rows = [line.strip().split('|') for line in raw.splitlines() if line.count('|') == 2 and line.strip().split('|')[1].isdigit()]
            fresh = []
            for log, seq, evidence in sorted(rows, key=lambda r: int(r[1])):
                key = (log, int(seq))
                if key in seen:
                    if seen[key] != evidence:
                        raise ValueError('real server changed a previously confirmed row')
                else:
                    fresh.append(dict(log=log, sequence=int(seq), evidence=evidence))
                    seen[key] = evidence
            if fresh:
                with Path(receipts).open('a', encoding='utf-8') as output:
                    for row in fresh:
                        output.write(json.dumps(row)+'\n')
        except (RuntimeError, subprocess.TimeoutExpired, OSError):
            pass  # Table can be absent until the first approved connection opens.
        time.sleep(policy['poll_seconds'])

if __name__=='__main__':
    if sys.argv[1:2]!=['--spec'] or len(sys.argv)<3:
        raise SystemExit('Expected --spec server-data.toml followed by fixture arguments')
    specification=Path(sys.argv[2]);del sys.argv[1:3];main(specification)
