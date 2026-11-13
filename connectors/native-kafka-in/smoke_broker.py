"""Owned Redpanda broker with a continuous independent producer, for the source smoke case.

The collector reaches the broker through a relay owned by this process, so stopping this
process (the harness outage) really breaks the collector's connections. A restart with the
same owner reuses the owned container and its topic, then resumes producing.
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
inspected = run('docker', 'container', 'inspect', owner, check=False)
if inspected.returncode == 0:
    container = json.loads(inspected.stdout)[0]
    if container.get('Config', {}).get('Labels', {}).get('kyubi.smoke') != owner:
        raise RuntimeError('refusing to reuse a container without this fixture ownership label')
    print('Reusing owned broker ' + owner, flush=True)
    run('docker', 'start', owner)
else:
    with socket.socket() as probe:
        probe.bind(('127.0.0.1', 0))
        mapped = probe.getsockname()[1]
    print('Starting owned broker ' + owner, flush=True)
    run('docker', 'run', '--pull', 'never', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}',
        '-p', f"127.0.0.1:{mapped}:{POLICY['external_port']}", POLICY['image'], 'redpanda', 'start',
        '--overprovisioned', '--smp', POLICY['cpus'], '--memory', POLICY['memory'], '--reserve-memory', '0M',
        '--node-id', '0', '--check=false', '--kafka-addr',
        f"internal://0.0.0.0:{POLICY['internal_port']},external://0.0.0.0:{POLICY['external_port']}",
        '--advertise-kafka-addr', f"internal://127.0.0.1:{POLICY['internal_port']},external://127.0.0.1:{port}",
        '--set', 'redpanda.auto_create_topics_enabled=false')
mapped = int(run('docker', 'port', owner, f"{POLICY['external_port']}/tcp").stdout.split()[0].rsplit(':', 1)[1])
internal = f"127.0.0.1:{POLICY['internal_port']}"
deadline = time.monotonic() + POLICY['deadline_seconds']
while True:
    try:
        described = run('docker', 'exec', owner, 'rpk', 'topic', 'describe', POLICY['topic'],
                        '--brokers', internal, timeout=POLICY['probe_seconds'], check=False)
        if described.returncode == 0:
            break
        run('docker', 'exec', owner, 'rpk', 'topic', 'create', POLICY['topic'], '--partitions', '1',
            '--brokers', internal, timeout=POLICY['probe_seconds'])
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


listener = socket.socket()
listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
listener.bind(('127.0.0.1', int(port)))
listener.listen()
threading.Thread(target=relay, args=(listener,), daemon=True).start()

# Independent producer: the broker's own client, uncompressed so every record is readable.
producer = subprocess.Popen(['docker', 'exec', '-i', owner, 'rpk', 'topic', 'produce', POLICY['topic'],
                             '--compression', 'none', '--brokers', internal],
                            stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
print('READY', flush=True)
value = 0
while producer.poll() is None:
    value += 1
    try:
        producer.stdin.write(f'{value}\n')
        producer.stdin.flush()
    except OSError:
        break
    time.sleep(POLICY['produce_period_seconds'])
raise RuntimeError('independent producer ended')
