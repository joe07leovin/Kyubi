"""Owned Mosquitto broker plus a package's own fixture publisher.

Used by the MQTT and Sparkplug B subscribe-in smoke cases. The broker stops itself
once the publisher has been silent for idle_seconds, so stopping this script (the
outage step) really disconnects the package instead of leaving a quiet broker.
Run: smoke_broker.py --prepare | OWNER PORT PUBLISHER HEARTBEAT_TOPIC
"""
from pathlib import Path
import socket
import subprocess
import sys
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
POLICY = tomllib.loads(Path(__file__).with_name('smoke-broker.toml').read_text())


def run(*args):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=POLICY['command_seconds'])
    if result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result.stdout


if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker', 'image', 'inspect', POLICY['image']], capture_output=True)
    if inspected.returncode:
        print('Pulling simulator image before readiness timing: ' + POLICY['image'], flush=True)
        raise SystemExit(subprocess.run(['docker', 'pull', POLICY['image']]).returncode)
    print('Simulator image is available: ' + POLICY['image'], flush=True)
    raise SystemExit(0)

owner, port, publisher, topic = sys.argv[1:]
# A resumed outage reuses the owner name; remove only our own labelled container.
run(sys.executable, str(ROOT / 'tools/smoke/cleanup_container.py'), owner)
watchdog = ('printf "listener 1883 0.0.0.0\\nallow_anonymous true\\npersistence false\\n" > /tmp/broker.conf; '
            'mosquitto -c /tmp/broker.conf & broker=$!; sleep 1; '
            'while mosquitto_sub -h 127.0.0.1 -t "$TOPIC" -C 1 -W "$IDLE" > /dev/null; do :; done; '
            'kill $broker')
print('Starting owned broker ' + owner, flush=True)
run('docker', 'run', '--pull', 'never', '-d', '--rm', '--name', owner, '--label', f'kyubi.smoke={owner}',
    '-e', f'TOPIC={topic}', '-e', f"IDLE={POLICY['idle_seconds']}",
    '-p', f'127.0.0.1:{port}:1883', POLICY['image'], 'sh', '-c', watchdog)
deadline = time.monotonic() + POLICY['deadline_seconds']
while True:
    try:
        with socket.create_connection(('127.0.0.1', int(port)), timeout=1):
            break
    except OSError:
        if time.monotonic() > deadline:
            print(run('docker', 'logs', owner), file=sys.stderr, flush=True)
            raise
        time.sleep(POLICY['poll_seconds'])
child = subprocess.Popen([publisher, '--publish', f'127.0.0.1:{port}'], stdout=subprocess.PIPE, text=True)
if not child.stdout.readline().startswith('READY'):
    raise RuntimeError('fixture publisher did not start')
print('READY', flush=True)
child.wait()
raise RuntimeError('fixture publisher ended')
