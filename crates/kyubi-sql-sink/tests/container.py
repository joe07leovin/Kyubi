"""Owned pinned real-server fixture and independent receipt observer."""
import csv
import io
import json
from pathlib import Path
import subprocess
import sys
import time
import tomllib


def main(specification):
    policy = tomllib.loads(Path(specification).read_text())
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
    args += [policy['image']]
    run(args)
    until = time.monotonic()+policy['deadline_seconds']
    while True:
        try:
            run(expand(policy['probe']))
            break
        except (RuntimeError, subprocess.TimeoutExpired):
            if time.monotonic() >= until:
                raise
            time.sleep(policy['poll_seconds'])
    for argv in policy.get('initialize', []):
        run(expand(argv))
    print(f'READY 127.0.0.1:{port}', flush=True)
    seen = {}
    while True:
        try:
            raw = run(expand(policy['observe']))
            if policy['format'] == 'csv':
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
        except (RuntimeError, subprocess.TimeoutExpired):
            pass  # Table can be absent until the first approved connection opens.
        time.sleep(policy['poll_seconds'])
