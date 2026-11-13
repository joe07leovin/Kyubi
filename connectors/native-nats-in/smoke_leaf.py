"""Owned hub and leaf NATS servers for the leaf node smoke cases of both NATS packages.

Two containers on an owned docker network, each with JetStream in its own domain (hub,
leaf), joined by a leaf node connection that the leaf dials outward, as a plant server
joins a central one. The leaf reaches the hub only through a relay owned by this process,
so the link cut is real: in the source case the harness outage kills this process group
(the relay dies, the leaf loses the hub, the containers keep running); in the destination
case this process cuts the relay itself once records reach the hub and restores it after
a few seconds. A restart with the same owner reuses the owned containers and the relay
port, so the leaf rejoins and the collector resumes from its stored position.

Kyubi connects to the leaf only. Destination case (`out`): the package publishes at the
leaf; the hub stream `evidence` stores and acknowledges it; the independent reader counts
it at the hub. Source case (`in`): the package's fixture publisher fills the stream `plant`
at the hub; the package reads it at the leaf through the hub's domain prefix.

Accounts follow the NATS documentation for JetStream on leaf nodes: one account with
JetStream enabled on both servers and a system account; clients without credentials are
that account's user (`no_auth_user`). The fixture user and password are not secrets.
Run: smoke_leaf.py --prepare | --cleanup OWNER | out OWNER PORT RECEIPTS | in OWNER PORT PACKAGE_BINARY
"""
from pathlib import Path
import json
import socket
import subprocess
import sys
import tempfile
import time
import tomllib

import smoke_fixture

ROOT = Path(__file__).resolve().parents[2]
POLICY = tomllib.loads(Path(__file__).with_name('smoke-leaf.toml').read_text())
LABEL = 'kyubi.smoke'
RELAY_LABEL = 'kyubi.smoke.relay'


def run(*args, check=True):
    return smoke_fixture.run(POLICY['command_seconds'], *args, check=check)


def config(name, domain, joined):
    """Server configuration; `joined` is the leaf remote URL for the leaf, None for the hub."""
    if joined:
        link = f"""leafnodes {{
    remotes = [
        {{
            urls: ["{joined}"]
            account: "ACC"
        }}
    ]
}}"""
    else:
        link = f"""leafnodes {{
    port: {POLICY['leaf_port']}
}}"""
    return f"""server_name: "{name}"
port: {POLICY['client_port']}
jetstream {{
    store_dir: "/data/jetstream"
    domain: "{domain}"
}}
{link}
accounts {{
    SYS: {{
        users: [{{user: "sys", password: "fixture-sys"}}]
    }}
    ACC: {{
        users: [{{user: "acc", password: "fixture-acc"}}]
        jetstream: enabled
    }}
}}
system_account: SYS
no_auth_user: "acc"
"""


def owned(name, kind='container'):
    """Inspected object if it exists and carries this fixture's label; None if missing."""
    inspected = run('docker', kind, 'inspect', name, check=False)
    if inspected.returncode:
        return None
    found = json.loads(inspected.stdout)[0]
    labels = (found.get('Config') or {}).get('Labels') if kind == 'container' else found.get('Labels')
    if (labels or {}).get(LABEL) != name:
        raise RuntimeError(f'refusing to reuse {kind} {name} without this fixture ownership label')
    return found


def start(name, network, conf, ports, labels=(), hosts=()):
    """Create a container running `conf`, copy the file in (no bind mount), start it."""
    arguments = ['docker', 'create', '--pull', 'never', '--name', name, '--label', f'{LABEL}={name}',
                 '--network', network]
    for label in labels:
        arguments += ['--label', label]
    for host in hosts:
        arguments += ['--add-host', host]
    for port in ports:
        arguments += ['-p', port]
    run(*arguments, POLICY['image'], '--config', '/kyubi.conf')
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / 'kyubi.conf'
        path.write_text(conf, encoding='utf-8')
        run('docker', 'cp', str(path), f'{name}:/kyubi.conf')
    run('docker', 'start', name)


def mapped(name, port):
    return int(run('docker', 'port', name, f'{port}/tcp').stdout.split()[0].rsplit(':', 1)[1])


def answers(port, subject):
    """True when a JetStream API request on `subject` at 127.0.0.1:port gets a JSON answer
    without an error (a 503 status means nobody answers: the leaf link is down)."""
    try:
        with socket.create_connection(('127.0.0.1', port), timeout=2) as connection:
            reader = connection.makefile('rb')
            if not reader.readline().startswith(b'INFO '):
                return False
            connection.sendall(
                b'CONNECT {"verbose":false,"pedantic":false,"headers":true,"no_responders":true,'
                b'"protocol":1,"name":"kyubi-smoke-leaf-check"}\r\nSUB _INBOX.kyubi-leaf.* 1\r\n'
                + b'PUB ' + subject.encode() + b' _INBOX.kyubi-leaf.1 0\r\n\r\nPING\r\n')
            while line := reader.readline():
                words = line.split()
                if words and words[0] == b'PING':
                    connection.sendall(b'PONG\r\n')
                elif words and words[0] in (b'MSG', b'HMSG'):
                    body = reader.read(int(words[-1]) + 2)[:-2]
                    if words[0] == b'HMSG':
                        return False
                    return 'error' not in json.loads(body)
            return False
    except (OSError, ValueError):
        return False


def wait_link(leaf_port, deadline):
    subject = f"$JS.{POLICY['hub_domain']}.API.INFO"
    while not answers(leaf_port, subject):
        if time.monotonic() > deadline:
            raise RuntimeError('the hub JetStream never answered through the leaf')
        time.sleep(POLICY['poll_seconds'])


def relay_address(network):
    """Where the leaf container can reach a listener of this process, and its URL host.

    Linux engine: the owned network's gateway is an address of this host, so the relay
    listens there only. Docker Desktop: the gateway lives in its VM; the relay listens on
    loopback and the leaf uses host.docker.internal.
    """
    found = owned(network, 'network') or {}
    gateway = next((entry.get('Gateway') for entry in (found.get('IPAM') or {}).get('Config') or []
                    if entry.get('Gateway')), None)
    if gateway:
        try:
            return smoke_fixture.Relay.listen(gateway, 0), gateway
        except OSError:
            pass
    return smoke_fixture.Relay.listen('127.0.0.1', 0), 'host.docker.internal'


def fixture(owner, port):
    """Start or reuse the pair; return (relay, hub client port)."""
    network, hub, leaf = owner, owner + '-hub', owner + '-leaf'
    if owned(leaf):
        print('Reusing owned NATS hub and leaf ' + owner, flush=True)
        relay = owned(leaf)['Config']['Labels'][RELAY_LABEL]
        bind, relay_port = relay.rsplit(':', 1)
        run('docker', 'start', hub)
        run('docker', 'start', leaf)
        listener = smoke_fixture.Relay.listen(bind, relay_port)
    else:
        print('Starting owned NATS hub and leaf ' + owner, flush=True)
        if not owned(network, 'network'):
            run('docker', 'network', 'create', '--label', f'{LABEL}={network}', network)
        start(hub, network, config('hub', POLICY['hub_domain'], None),
              [f"127.0.0.1::{POLICY['client_port']}", f"127.0.0.1::{POLICY['leaf_port']}"])
        listener, host = relay_address(network)
        bind, relay_port = listener.getsockname()[:2]
        url = f'nats://acc:fixture-acc@{host}:{relay_port}'
        start(leaf, network, config('leaf', POLICY['leaf_domain'], url),
              [f"127.0.0.1:{port}:{POLICY['client_port']}"], labels=[f'{RELAY_LABEL}={bind}:{relay_port}'],
              hosts=['host.docker.internal:host-gateway'])
    relay = smoke_fixture.Relay(listener, ('127.0.0.1', mapped(hub, POLICY['leaf_port'])),
                                POLICY['command_seconds']).start()
    return relay, mapped(hub, POLICY['client_port'])


def receipts_count(path):
    try:
        return sum(1 for line in Path(path).read_text(encoding='utf-8').splitlines() if line.endswith('}'))
    except OSError:
        return 0


def ready(child, owner, what):
    if child.stdout.readline().strip() != 'READY':
        for name in (owner + '-hub', owner + '-leaf'):
            print(run('docker', 'logs', name, check=False).stderr, file=sys.stderr, flush=True)
        raise RuntimeError(what + ' did not become ready')


if sys.argv[1:] == ['--prepare']:
    smoke_fixture.prepare(POLICY['image'])

if sys.argv[1:2] == ['--cleanup']:
    owner = sys.argv[2]
    errors = []
    for name in (owner + '-leaf', owner + '-hub'):
        result = run(sys.executable, str(ROOT / 'tools/smoke/cleanup_container.py'), name, check=False)
        if result.returncode:
            errors.append(name)
    if not errors and owned(owner, 'network'):
        run('docker', 'network', 'rm', owner)
    if errors:
        raise RuntimeError('cleanup refused or failed for ' + ', '.join(errors))
    raise SystemExit(0)

mode, owner, port, target = sys.argv[1:]
if mode not in ('out', 'in'):
    raise RuntimeError('mode must be out or in')
deadline = time.monotonic() + POLICY['deadline_seconds']
relay, hub_port = fixture(owner, port)
if mode == 'out':
    # The independent reader works at the hub: it creates the stream there (through the
    # hub's domain prefix) and writes one receipt per stored envelope.
    observer = ROOT / 'target/debug/examples' / ('nats_smoke_consumer.exe' if sys.platform == 'win32'
                                                 else 'nats_smoke_consumer')
    child = subprocess.Popen([str(observer), f'127.0.0.1:{hub_port}', target, str(POLICY['deadline_seconds']),
                              POLICY['hub_domain']], stdout=subprocess.PIPE, text=True)
    ready(child, owner, 'independent reader at the hub')
else:
    # The package's fixture publisher fills the stream at the hub (an existing one is kept).
    child = subprocess.Popen([target, '--publish', f'127.0.0.1:{hub_port}', str(POLICY['deadline_seconds'])],
                             stdout=subprocess.PIPE, text=True)
    ready(child, owner, 'fixture publisher at the hub')
wait_link(int(port), deadline)
print('Hub JetStream answers through the leaf', flush=True)
print('READY', flush=True)
if mode == 'out':
    while receipts_count(target) < POLICY['cut_after_receipts']:
        if child.poll() is not None:
            raise RuntimeError('independent reader ended')
        time.sleep(POLICY['poll_seconds'])
    relay.cut()
    print(f"Leaf link cut after {receipts_count(target)} records at the hub", flush=True)
    time.sleep(POLICY['cut_seconds'])
    relay.restore()
    wait_link(int(port), time.monotonic() + POLICY['deadline_seconds'])
    print(f"Leaf link restored with {receipts_count(target)} records at the hub", flush=True)
child.wait()
raise RuntimeError('fixture child ended')
