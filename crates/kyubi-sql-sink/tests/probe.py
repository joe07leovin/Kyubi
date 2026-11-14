"""Run the native contract against a loopback/real peer and independently read receipts."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time
import tempfile
import sys
import tomllib


def probe(binary, endpoint, receipts, timeout=60, evidence_directory=None, binary_arguments=(), settings_overrides=None, count=3):
    binary = Path(binary).resolve()
    if not binary.exists() and os.name == "nt":
        binary = binary.with_suffix(".exe")
    root = Path(__file__).resolve().parents[3]
    data = tomllib.loads(subprocess.run([str(binary), *binary_arguments, '--package-manifest', binary.name, '0'*64, str(binary.stat().st_size)], capture_output=True, text=True, check=True).stdout)
    values = {field['id']: field.get('default', '') for field in data['setup']['fields']}
    if 'host' in values:
        host, port = endpoint.rsplit(':', 1)
        values.update(host=host, port=port, tls='disabled')
    else:
        from urllib.parse import urlsplit
        values['endpoint'] = 'http://'+endpoint+urlsplit(values['endpoint']).path
    values.update(settings_overrides or {})
    secrets = {}
    for field in data['credentials']:
        reference = values[field['field']]
        scheme, name = reference.split(':', 1)
        if scheme != 'env':
            raise ValueError('fixture expects explicit environment references')
        secrets[field['field']] = os.environ[name]
    evidence = [(Path(evidence_directory or root/'testdata/context-010')/f'sealed-{i}.bin').read_bytes() for i in range(1, count+1)]
    settings = dict(adapter=data['setup']['id'], values=values)
    messages = [dict(op='open', log='pbg-salts-edge01/raw', settings=settings, mappings=[], credentials=secrets), dict(op='deliver', envelopes=[list(b) for b in evidence]), dict(op='close')]
    for _ in range(2):
        encoded = ''.join(json.dumps(dict(version=1, request_id=i, operation=message))+'\n' for i, message in enumerate(messages, 1))
        response = subprocess.run([str(binary),*binary_arguments], input=encoded, capture_output=True, text=True, timeout=timeout)
        replies = [json.loads(line)['outcome'] for line in response.stdout.splitlines()]
        if response.returncode or replies != [dict(result='opened'), dict(result='delivered', through=count), dict(result='closed')]:
            raise RuntimeError('destination refused open/delivery/close: '+repr(replies))
    until = time.monotonic()+timeout
    while True:
        rows = [json.loads(line) for line in Path(receipts).read_text().splitlines()] if Path(receipts).exists() else []
        if len(rows) == count:
            for i, row in enumerate(rows):
                assert row['sequence'] == i+1
                assert row['evidence'] == evidence[i].hex()
            print(f'PASS: {count} exact remote rows after reconnect/replay')
            return
        if time.monotonic() >= until:
            raise AssertionError(f'independent observer saw {len(rows)} rows instead of {count}')
        time.sleep(0.1)


def loopback(binary, simulator, readable=False):
    """Own a synthetic peer and its test-only credentials; remove successful evidence."""
    binary = Path(binary).resolve()
    if not binary.exists() and os.name == 'nt':
        binary = binary.with_suffix('.exe')
    manifest = tomllib.loads(subprocess.run([str(binary), '--package-manifest', binary.name, '0'*64, str(binary.stat().st_size)], check=True, capture_output=True, text=True).stdout)
    values = {f['id']: f.get('default', '') for f in manifest['setup']['fields']}
    before = {}
    for field in manifest['credentials']:
        name = values[field['field']].split(':', 1)[1]
        before[name] = os.environ.get(name)
        os.environ[name] = 'fixture' if field['field'] == 'username' else 'fixture-secret'
    with tempfile.TemporaryDirectory(prefix='kyubi-database-try-') as directory:
        receipts = Path(directory)/'receipts.jsonl'
        if readable:
            subprocess.run(['cargo','run','--quiet','--locked','-p','kyubi-sql-sink','--example','readable-fixture','--',directory],cwd=Path(__file__).resolve().parents[3],check=True)
        child = subprocess.Popen([sys.executable, simulator, '0', str(receipts)], stdout=subprocess.PIPE, text=True)
        try:
            ready = child.stdout.readline().strip()
            if not ready.startswith('READY '):
                raise RuntimeError('loopback peer did not become ready')
            print(ready)
            probe(binary, ready.split(' ', 1)[1], receipts,evidence_directory=directory if readable else None)
            if readable:
                from urllib.request import urlopen
                with urlopen('http://'+ready.split(' ',1)[1]+'/readings?point=temperature&start=1700000000000&end=1700000001000') as response:
                    rows=json.load(response)
                assert [r['readable']['value_i64'] for r in rows]==[21,22,23]
                print('PASS: JSON point/time query returns 21, 22, 23 once each')
        finally:
            child.kill()
            child.wait()
            child.stdout.close()
            for name, value in before.items():
                if value is None:
                    os.environ.pop(name, None)
                else:
                    os.environ[name] = value


if __name__ == '__main__':
    if sys.argv[1:2] in (['--loopback'],['--readable-webhook']):
        if len(sys.argv) != 4:
            raise SystemExit('Expected --loopback binary simulator')
        loopback(sys.argv[2], sys.argv[3],sys.argv[1]=='--readable-webhook')
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument('binary')
        parser.add_argument('endpoint')
        parser.add_argument('receipts')
        args = parser.parse_args()
        probe(args.binary, args.endpoint, args.receipts)
