"""Owned MongoDB server and independent reader; image preparation has its own deadline."""
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
POLICY = tomllib.loads(Path(__file__).with_name('smoke-broker.toml').read_text())

def run(*args, timeout=None):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=timeout or POLICY['command_seconds'])
    if result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result.stdout

if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker','image','inspect',POLICY['image']], capture_output=True)
    if inspected.returncode:
        print('Pulling server image before readiness timing: ' + POLICY['image'], flush=True)
        result = subprocess.run(['docker','pull',POLICY['image']])
        raise SystemExit(result.returncode)
    print('Server image is available: ' + POLICY['image'], flush=True)
    raise SystemExit(0)

owner, port, receipts = sys.argv[1:]
print('Starting owned MongoDB server ' + owner, flush=True)
# A standalone mongod without access control; the image binds all interfaces.
run('docker','run','--pull','never','-d','--name',owner,'--label',f'kyubi.smoke={owner}',
    '-p',f"127.0.0.1:{port}:{POLICY['container_port']}",POLICY['image'])
# The reader retries until the server answers, then prints READY and polls the collection.
observer = ROOT / 'target/debug/examples' / ('mongodb_smoke_consumer.exe' if sys.platform == 'win32' else 'mongodb_smoke_consumer')
child = subprocess.Popen([str(observer),f'127.0.0.1:{port}',receipts,str(POLICY['deadline_seconds']),
                          POLICY['database'],POLICY['collection']],stdout=subprocess.PIPE,text=True)
if child.stdout.readline().strip() != 'READY':
    print(run('docker','logs',owner), file=sys.stderr, flush=True)
    raise RuntimeError('independent reader did not become ready')
print('Server ready; independent reader running', flush=True)
print('READY',flush=True)
child.wait()
raise RuntimeError('independent reader ended')
