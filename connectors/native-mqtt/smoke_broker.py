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

config = Path(receipts).with_name('broker.conf')
config.write_text('listener 1883 0.0.0.0\nallow_anonymous true\npersistence false\n')
run('docker', 'run', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}', '-p', f'127.0.0.1:{port}:1883',
    '--mount', f'type=bind,source={config},target=/mosquitto/config/mosquitto.conf,readonly',
    'eclipse-mosquitto:2.0.22')
deadline = time.monotonic() + 90
while True:
    try:
        with socket.create_connection(('127.0.0.1', int(port)), timeout=1):
            break
    except OSError:
        if time.monotonic() > deadline:
            raise
        time.sleep(.2)
observer = ROOT / 'target/debug/examples' / ('mqtt_smoke_consumer.exe' if sys.platform == 'win32' else 'mqtt_smoke_consumer')
child = subprocess.Popen([str(observer), port, owner, receipts], stdout=subprocess.PIPE, text=True)
if child.stdout.readline().strip() != 'READY':
    raise RuntimeError('independent consumer did not become ready')
print('READY', flush=True)
child.wait()
raise RuntimeError('independent consumer ended')
