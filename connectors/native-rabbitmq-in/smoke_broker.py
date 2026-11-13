"""Owned RabbitMQ broker with a continuous independent publisher, for the source smoke case.

The collector reaches the broker through a TCP relay owned by this process, so stopping
this process (the harness outage kills its process group) really breaks the collector's
connection: the broker requeues what was not acknowledged and redelivers it after the
restart. A restart with the same owner reuses the owned container and its durable queue,
then resumes publishing.
"""
from pathlib import Path
import json
import socket
import subprocess
import sys
import threading
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
POLICY = tomllib.loads((HERE / 'smoke-broker.toml').read_text())


def run(*args, timeout=None, check=True):
    result = subprocess.run(list(args), capture_output=True, text=True,
                            timeout=timeout or POLICY['command_seconds'])
    if check and result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result


if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker', 'image', 'inspect', POLICY['image']], capture_output=True)
    if inspected.returncode:
        print('Pulling broker image before readiness timing: ' + POLICY['image'], flush=True)
        raise SystemExit(subprocess.run(['docker', 'pull', POLICY['image']]).returncode)
    print('Broker image is available: ' + POLICY['image'], flush=True)
    raise SystemExit(0)

owner, port = sys.argv[1:]
config = (HERE / POLICY['config']).resolve()
inspected = run('docker', 'container', 'inspect', owner, check=False)
if inspected.returncode == 0:
    container = json.loads(inspected.stdout)[0]
    if container.get('Config', {}).get('Labels', {}).get('kyubi.smoke') != owner:
        raise RuntimeError('refusing to reuse a container without this fixture ownership label')
    print('Reusing owned broker ' + owner, flush=True)
    run('docker', 'start', owner)
else:
    print('Starting owned broker ' + owner, flush=True)
    run('docker', 'run', '--pull', 'never', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}',
        '--memory', POLICY['memory'], '--cpus', POLICY['cpus'],
        '-v', f'{config}:/etc/rabbitmq/conf.d/90-kyubi-smoke.conf:ro',
        '-p', f"127.0.0.1::{POLICY['internal_port']}", POLICY['image'])
mapped = int(run('docker', 'port', owner, f"{POLICY['internal_port']}/tcp").stdout.split()[0].rsplit(':', 1)[1])
deadline = time.monotonic() + POLICY['deadline_seconds']
while True:
    try:
        run('docker', 'exec', owner, 'rabbitmq-diagnostics', '-q', 'check_port_connectivity',
            timeout=POLICY['probe_seconds'])
        break
    except (RuntimeError, subprocess.TimeoutExpired):
        if time.monotonic() > deadline:
            print(run('docker', 'logs', owner, check=False).stdout, file=sys.stderr, flush=True)
            raise
        time.sleep(POLICY['poll_seconds'])


def pump(source, target):
    try:
        while data := source.recv(65536):
            target.sendall(data)
    except OSError:
        pass
    finally:
        for end in (source, target):
            try:
                end.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass


def relay(listener):
    while True:
        client, _ = listener.accept()
        try:
            upstream = socket.create_connection(('127.0.0.1', mapped), timeout=POLICY['probe_seconds'])
            upstream.settimeout(None)
        except OSError:
            client.close()
            continue
        threading.Thread(target=pump, args=(client, upstream), daemon=True).start()
        threading.Thread(target=pump, args=(upstream, client), daemon=True).start()


# Independent publisher straight to the broker (not through the relay): declares the
# durable queue, prints READY, then publishes a counter with message-id and timestamp.
publisher = ROOT / 'target/debug/examples' / ('rabbitmq_in_smoke_publisher.exe' if sys.platform == 'win32' else 'rabbitmq_in_smoke_publisher')
child = subprocess.Popen([str(publisher), f'127.0.0.1:{mapped}', POLICY['publisher_user'], POLICY['publisher_password'],
                          POLICY['queue'], str(POLICY['publish_period_ms'])], stdout=subprocess.PIPE, text=True)
if child.stdout.readline().strip() != 'READY':
    raise RuntimeError('independent publisher did not become ready')

listener = socket.socket()
listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
listener.bind(('127.0.0.1', int(port)))
listener.listen()
threading.Thread(target=relay, args=(listener,), daemon=True).start()
print('READY', flush=True)
child.wait()
raise RuntimeError('independent publisher ended')
