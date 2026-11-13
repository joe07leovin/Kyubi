"""Owned NATS JetStream server with the package's own fixture publisher, for the source smoke case.

The collector reaches the server through a relay owned by this process, so stopping this
process (the harness outage kills its process group) really breaks the collector's
connection; the detached container keeps running and keeps the stream. A restart with the
same owner reuses the owned container, so the collector resumes from its stored position.
Run: smoke_broker.py --prepare | OWNER PORT PACKAGE_BINARY
"""
from pathlib import Path
import json
import subprocess
import sys
import tomllib

import smoke_fixture

POLICY = tomllib.loads(Path(__file__).with_name('smoke-broker.toml').read_text())


def run(*args, check=True):
    return smoke_fixture.run(POLICY['command_seconds'], *args, check=check)


if sys.argv[1:] == ['--prepare']:
    smoke_fixture.prepare(POLICY['image'])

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



# The fixture publisher talks to the server directly; it retries until JetStream answers,
# creates the stream (an existing one is kept), prints READY and appends a counter.
child = subprocess.Popen([publisher, '--publish', f'127.0.0.1:{mapped}', str(POLICY['deadline_seconds'])],
                         stdout=subprocess.PIPE, text=True)
if child.stdout.readline().strip() != 'READY':
    print(run('docker', 'logs', owner, check=False).stderr, file=sys.stderr, flush=True)
    raise RuntimeError('fixture publisher did not become ready')
smoke_fixture.Relay(smoke_fixture.Relay.listen('127.0.0.1', port), ('127.0.0.1', mapped),
                    POLICY['command_seconds']).start()
print('READY', flush=True)
child.wait()
raise RuntimeError('fixture publisher ended')
