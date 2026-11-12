"""Owned disposable broker and independent observer for the shared smoke runner."""
from pathlib import Path
import socket
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
owner, port, receipts = sys.argv[1:]
def run(*args):
    return subprocess.run(list(args), check=True, capture_output=True, text=True, timeout=90).stdout

run('docker', 'run', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}', '-p', f'127.0.0.1:{port}:9092',
    'docker.redpanda.com/redpandadata/redpanda:v24.3.18', 'redpanda', 'start',
    '--overprovisioned', '--smp', '1', '--memory', '256M', '--reserve-memory', '0M',
    '--node-id', '0', '--check=false', '--kafka-addr', '0.0.0.0:9092',
    '--advertise-kafka-addr', f'127.0.0.1:{port}')
deadline = time.monotonic() + 90
while True:
    try:
        run('docker','exec',owner,'rpk','topic','create','evidence','--partitions','1','--brokers','127.0.0.1:9092')
        break
    except subprocess.CalledProcessError:
        if time.monotonic() > deadline:
            raise
        time.sleep(.2)
observer = ROOT / 'target/debug/examples' / ('kafka_smoke_consumer.exe' if sys.platform == 'win32' else 'kafka_smoke_consumer')
child = subprocess.Popen([str(observer), f'127.0.0.1:{port}', owner, receipts], stdout=subprocess.PIPE, text=True)
if child.stdout.readline().strip() != 'READY':
    raise RuntimeError('independent consumer did not become ready')
print('READY', flush=True)
child.wait()
raise RuntimeError('independent consumer ended')
