"""Owned broker and independent observer; image preparation has its own deadline."""
from pathlib import Path
import subprocess
import sys
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
POLICY = tomllib.loads(Path(__file__).with_name('smoke-broker.toml').read_text())
# The context stream is a topic of its own; a broker without auto-creation needs it made too.
CONTEXT = tomllib.loads((ROOT/'config/publication-layout.toml').read_text())['context']['stream']

def run(*args, timeout=None):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=timeout or POLICY['command_seconds'])
    if result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result.stdout

if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker','image','inspect',POLICY['image']], capture_output=True)
    if inspected.returncode:
        print('Pulling simulator image before readiness timing: ' + POLICY['image'], flush=True)
        result = subprocess.run(['docker','pull',POLICY['image']])
        raise SystemExit(result.returncode)
    print('Simulator image is available: ' + POLICY['image'], flush=True)
    raise SystemExit(0)

# Optional fourth argument: the observer's build profile ("debug" by default); capacity
# cases use "release" so the observer is never slower than the product it measures.
owner, port, receipts, *profile = sys.argv[1:]
print('Starting owned broker ' + owner, flush=True)
run('docker','run','--pull','never','-d','--name',owner,'--label',f'kyubi.smoke={owner}',
    '-p',f"127.0.0.1:{port}:{POLICY['external_port']}",POLICY['image'],'redpanda','start',
    '--overprovisioned','--smp',POLICY['cpus'],'--memory',POLICY['memory'],'--reserve-memory','0M',
    '--node-id','0','--check=false','--kafka-addr',
    f"internal://0.0.0.0:{POLICY['internal_port']},external://0.0.0.0:{POLICY['external_port']}",
    '--advertise-kafka-addr',f"internal://127.0.0.1:{POLICY['internal_port']},external://127.0.0.1:{port}", '--set','redpanda.auto_create_topics_enabled=false')
deadline = time.monotonic() + POLICY['deadline_seconds']
while True:
    try:
        run('docker','exec',owner,'rpk','topic','create','evidence','--partitions','1','--brokers',f"127.0.0.1:{POLICY['internal_port']}",timeout=POLICY['probe_seconds'])
        break
    except (RuntimeError,subprocess.TimeoutExpired):
        if time.monotonic() > deadline:
            print(run('docker','logs',owner), file=sys.stderr, flush=True)
            raise
        time.sleep(POLICY['poll_seconds'])
run('docker','exec',owner,'rpk','topic','create',CONTEXT,'--partitions','1','--brokers',f"127.0.0.1:{POLICY['internal_port']}",timeout=POLICY['probe_seconds'])
print('Topics ready; starting independent consumer', flush=True)
observer = ROOT / 'target' / (profile[0] if profile else 'debug') / 'examples' /('kafka_smoke_consumer.exe' if sys.platform == 'win32' else 'kafka_smoke_consumer')
child = subprocess.Popen([str(observer),f'127.0.0.1:{port}',owner,receipts],stdout=subprocess.PIPE,text=True)
if child.stdout.readline().strip() != 'READY':
    raise RuntimeError('independent consumer did not become ready')
print('READY',flush=True)
child.wait()
raise RuntimeError('independent consumer ended')
