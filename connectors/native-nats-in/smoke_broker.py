"""Owned NATS JetStream server with the package's own fixture publisher, for the source smoke case.

The collector reaches the server through a relay owned by this process, so stopping this
process (the harness outage kills its process group) really breaks the collector's
connection; the detached container keeps running and keeps the stream. A restart with the
same owner reuses the owned container, so the collector resumes from its stored position.
Run: smoke_broker.py --prepare | OWNER PORT PACKAGE_BINARY
"""
from pathlib import Path
import json
import socket
import subprocess
import sys
import threading
import time
import tomllib

POLICY = tomllib.loads(Path(__file__).with_name('smoke-broker.toml').read_text())


def run(*args, check=True):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=POLICY['command_seconds'])
    if check and result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result


if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker', 'image', 'inspect', POLICY['image']], capture_output=True)
    if inspected.returncode:
        print('Pulling server image before readiness timing: ' + POLICY['image'], flush=True)
        raise SystemExit(subprocess.run(['docker', 'pull', POLICY['image']]).returncode)
    print('Server image is available: ' + POLICY['image'], flush=True)
    raise SystemExit(0)

owner, port, publisher = sys.argv[1:]
inspected = run('docker', 'container', 'inspect', owner, check=False)
if inspected.returncode == 0:
    container = json.loads(inspected.stdout)[0]
    if container.get('Config', {}).get('Labels', {}).get('kyubi.smoke') != owner:
        raise RuntimeError('refusing to reuse a container without this fixture ownership label')
    print('Reusing owned NATS server ' + owner, flush=True)
    run('docker', 'start', owner)
else:
    print('Starting owned NATS server ' + owner, flush=True)
    run('docker', 'run', '--pull', 'never', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}',
        '-p', f"127.0.0.1::{POLICY['container_port']}", POLICY['image'], '-js')
mapped = int(run('docker', 'port', owner, f"{POLICY['container_port']}/tcp").stdout.split()[0].rsplit(':', 1)[1])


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
            upstream = socket.create_connection(('127.0.0.1', mapped), timeout=POLICY['command_seconds'])
            upstream.settimeout(None)
        except OSError:
            client.close()
            continue
        threading.Thread(target=pump, args=(client, upstream), daemon=True).start()
        threading.Thread(target=pump, args=(upstream, client), daemon=True).start()


# The fixture publisher talks to the server directly; it retries until JetStream answers,
# creates the stream (an existing one is kept), prints READY and appends a counter.
child = subprocess.Popen([publisher, '--publish', f'127.0.0.1:{mapped}', str(POLICY['deadline_seconds'])],
                         stdout=subprocess.PIPE, text=True)
if child.stdout.readline().strip() != 'READY':
    print(run('docker', 'logs', owner, check=False).stderr, file=sys.stderr, flush=True)
    raise RuntimeError('fixture publisher did not become ready')
listener = socket.socket()
listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
listener.bind(('127.0.0.1', int(port)))
listener.listen()
threading.Thread(target=relay, args=(listener,), daemon=True).start()
print('READY', flush=True)
child.wait()
raise RuntimeError('fixture publisher ended')
