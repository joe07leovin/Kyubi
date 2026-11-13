"""Two owned RabbitMQ brokers joined by a dynamic shovel; one copy shared by the RabbitMQ out and
RabbitMQ in shovel smoke cases.

    smoke_shovel.py --prepare
    smoke_shovel.py --cleanup <owner>
    smoke_shovel.py out <owner> <port> <receipts>
    smoke_shovel.py in <owner> <port> <work>

The plant broker (container <owner>) runs the Shovel plugin. A dynamic shovel (ack-mode
on-confirm, forward and timestamp headers on) moves one queue from the plant to the hub broker
(<owner>-hub) over a private Docker network (<owner>-link). The package reaches a broker through
a TCP relay owned by this process on <port>, so stopping this process really breaks that
connection:
- out: the package publishes at the plant; the independent consumer counts the records at the
  hub (receipts). Once a few records were counted, the link is cut while records flow.
- in: the independent publisher fills the plant queue; the package reads the hub queue the
  shovel fills. Every start cuts the link once while messages flow, before READY.

A cut is real: the hub leaves the link network, the shovel notices by missed heartbeats and
gives up its link, and whatever it had published without a confirm is requeued at the plant and
published again once the link is back. The hub then holds a repeat it cannot tell from a new
message (not flagged redelivered). Evidence of each cut goes to shovel-evidence.json in the
case's work folder. A restart with the same owner reuses the brokers, network and shovel.
Shovel parameters follow the RabbitMQ dynamic shovel reference (src-uri, src-queue, dest-uri,
dest-queue, ack-mode, dest-add-forward-headers, dest-add-timestamp-header, reconnect-delay).
"""
from pathlib import Path
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
POLICY = tomllib.loads((HERE / 'smoke-shovel.toml').read_text(encoding='utf-8'))
PORT = POLICY['internal_port']


def run(*args, timeout=None, check=True):
    result = subprocess.run(list(args), capture_output=True, text=True,
                            timeout=timeout or POLICY['command_seconds'])
    if check and result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result


def say(text):
    print(text, flush=True)


def names(owner):
    """Plant broker, hub broker and the network between them, all labelled with the owner."""
    return owner, owner + '-hub', owner + '-link'


def label(kind, name):
    """The ownership label of an existing container or network; None when there is none."""
    inspected = run('docker', kind, 'inspect', name, check=False)
    if inspected.returncode:
        error = inspected.stderr.lower()
        if inspected.stdout.strip() == '[]' or 'no such' in error or 'not found' in error:
            return None
        raise RuntimeError(f'cannot inspect owned {kind} {name}')
    item = json.loads(inspected.stdout)[0]
    labels = item.get('Config', {}).get('Labels') if kind == 'container' else item.get('Labels')
    return (labels or {}).get('kyubi.smoke', '')


def mine(kind, name, owner):
    found = label(kind, name)
    if found is not None and found != owner:
        raise RuntimeError(f'refusing to use {kind} {name}: fixture ownership label does not match')
    return found is not None


if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker', 'image', 'inspect', POLICY['image']], capture_output=True)
    if inspected.returncode:
        say('Pulling broker image before readiness timing: ' + POLICY['image'])
        raise SystemExit(subprocess.run(['docker', 'pull', POLICY['image']]).returncode)
    say('Broker image is available: ' + POLICY['image'])
    raise SystemExit(0)

if sys.argv[1:2] == ['--cleanup']:
    # The plant is also removed by tools/smoke/cleanup_container.py; whichever runs first wins.
    plant, hub, link = names(sys.argv[2])
    for name in (hub, plant):
        if mine('container', name, sys.argv[2]):
            run('docker', 'rm', '-f', '-v', name)
    if mine('network', link, sys.argv[2]):
        run('docker', 'network', 'rm', link)
    raise SystemExit(0)

mode, owner, port, place = sys.argv[1:]
if mode not in ('out', 'in'):
    raise SystemExit('usage: smoke_shovel.py out|in <owner> <port> <receipts|work>')
plant, hub, link = names(owner)
work = Path(place).resolve().parent if mode == 'out' else Path(place).resolve()


def attached(name):
    networks = run('docker', 'container', 'inspect', '-f', '{{json .NetworkSettings.Networks}}', name).stdout
    return link in (json.loads(networks) or {})


def broker(name, config):
    if mine('container', name, owner):
        say('Reusing owned broker ' + name)
        run('docker', 'start', name)
    else:
        say('Starting owned broker ' + name)
        run('docker', 'run', '--pull', 'never', '-d', '--name', name, '--hostname', name,
            '--label', f'kyubi.smoke={owner}', '--memory', POLICY['memory'], '--cpus', POLICY['cpus'],
            '-v', f'{config}:/etc/rabbitmq/conf.d/90-kyubi-smoke.conf:ro',
            '-p', f'127.0.0.1::{PORT}', POLICY['image'])
    # Clients use the published port on the default network; the shovel uses the link network.
    # A start after an interrupted cut joins the hub again.
    if not attached(name):
        run('docker', 'network', 'connect', link, name)


def ready(name):
    deadline = time.monotonic() + POLICY['deadline_seconds']
    while True:
        try:
            run('docker', 'exec', name, 'rabbitmq-diagnostics', '-q', 'check_port_connectivity',
                timeout=POLICY['probe_seconds'])
            return
        except (RuntimeError, subprocess.TimeoutExpired):
            state = run('docker', 'container', 'inspect', '-f', '{{.State.Running}}', name, check=False)
            if state.stdout.strip() != 'true':
                # The broker stopped by itself: show why instead of waiting for the deadline.
                print(run('docker', 'logs', name, check=False).stdout, file=sys.stderr, flush=True)
                raise RuntimeError(f'owned broker {name} stopped during startup; its log is above')
            if time.monotonic() > deadline:
                print(run('docker', 'logs', name, check=False).stdout, file=sys.stderr, flush=True)
                raise
            time.sleep(POLICY['poll_seconds'])


def mapped(name):
    return int(run('docker', 'port', name, f'{PORT}/tcp').stdout.split()[0].rsplit(':', 1)[1])


def queues(name):
    """Queue name -> (ready messages, consumers) on one broker."""
    listed = run('docker', 'exec', name, 'rabbitmqctl', '-q', 'list_queues', '--no-table-headers',
                 'name', 'messages', 'consumers', timeout=POLICY['probe_seconds']).stdout
    table = {}
    for line in listed.splitlines():
        parts = line.rsplit(None, 2)
        if len(parts) == 3 and parts[1].isdigit() and parts[2].isdigit():
            table[parts[0]] = (int(parts[1]), int(parts[2]))
    return table


def until(check, what):
    deadline = time.monotonic() + POLICY['deadline_seconds']
    while time.monotonic() < deadline:
        try:
            if check():
                return
        except (RuntimeError, subprocess.TimeoutExpired):
            pass
        time.sleep(POLICY['poll_seconds'])
    raise RuntimeError('deadline elapsed: ' + what)


def shovel(source, destination):
    """Declare (or keep) the dynamic shovel on the plant and wait until it consumes."""
    uri = (f"amqp://{POLICY['user']}:{POLICY['password']}@{hub}:{PORT}"
           f"?heartbeat={POLICY['heartbeat_seconds']}&connection_timeout={POLICY['connection_timeout_ms']}")
    definition = json.dumps({
        'src-protocol': 'amqp091', 'src-uri': 'amqp://', 'src-queue': source,
        'dest-protocol': 'amqp091', 'dest-uri': uri, 'dest-queue': destination,
        'ack-mode': 'on-confirm', 'dest-add-forward-headers': True, 'dest-add-timestamp-header': True,
        'reconnect-delay': POLICY['reconnect_delay_seconds'],
    })
    # The plugin may still be starting: the parameter is refused until it validates.
    last = []

    def declared():
        result = run('docker', 'exec', plant, 'rabbitmqctl', 'set_parameter', 'shovel', POLICY['shovel'],
                     definition, check=False)
        last[:] = [result.stdout + result.stderr]
        return result.returncode == 0

    try:
        until(declared, 'the plant did not accept the shovel')
    except RuntimeError:
        print(''.join(last), file=sys.stderr, flush=True)
        raise
    until(lambda: linked(source, destination), 'the shovel did not start consuming')


def linked(source, destination):
    return queues(plant).get(source, (0, 0))[1] >= 1 and destination in queues(hub)


def cut(source, destination):
    """Break the link for real, wait until the shovel gave it up, then restore it."""
    started = time.monotonic()
    say('Cutting the shovel link')
    run('docker', 'network', 'disconnect', link, hub)
    try:
        until(lambda: queues(plant).get(source, (0, 1))[1] == 0, 'the shovel did not notice the cut link')
        noticed = time.monotonic() - started
        time.sleep(POLICY['cut_hold_seconds'])
        backlog = queues(plant).get(source, (0, 0))[0]
    finally:
        run('docker', 'network', 'connect', link, hub)
    until(lambda: linked(source, destination), 'the shovel did not resume after the cut')
    evidence = dict(mode=mode, noticed_seconds=round(noticed, 1), backlog_at_plant=backlog,
                    restored_seconds=round(time.monotonic() - started, 1))
    path = work / 'shovel-evidence.json'
    try:
        cuts = json.loads(path.read_text(encoding='utf-8'))
    except (OSError, ValueError):
        cuts = []
    path.write_text(json.dumps(cuts + [evidence]), encoding='utf-8')
    say('Shovel link restored: ' + json.dumps(evidence))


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


def relay(listener, upstream_port):
    while True:
        client, _ = listener.accept()
        try:
            upstream = socket.create_connection(('127.0.0.1', upstream_port), timeout=POLICY['probe_seconds'])
            upstream.settimeout(None)
        except OSError:
            client.close()
            continue
        threading.Thread(target=pump, args=(client, upstream), daemon=True).start()
        threading.Thread(target=pump, args=(upstream, client), daemon=True).start()


def independent(name, arguments):
    program = ROOT / 'target/debug/examples' / (name + ('.exe' if sys.platform == 'win32' else ''))
    child = subprocess.Popen([str(program), *arguments], stdout=subprocess.PIPE, text=True)
    if child.stdout.readline().strip() != 'READY':
        raise RuntimeError(f'independent {name} did not become ready')
    return child


# RabbitMQ's config parser refuses CR line ends, and a Windows checkout may turn the repository
# file into CRLF: mount an LF-only copy owned by this fixture. The path depends only on the
# owner, so reused containers still find it.
config = Path(tempfile.gettempdir()) / f'{owner}-rabbitmq.conf'
config.write_text((HERE / POLICY['config']).read_text(encoding='utf-8'), encoding='utf-8', newline='\n')
if not mine('network', link, owner):
    run('docker', 'network', 'create', '--label', f'kyubi.smoke={owner}', link)
for name in (hub, plant):
    broker(name, config)
for name in (hub, plant):
    ready(name)
run('docker', 'exec', plant, 'rabbitmq-plugins', 'enable', 'rabbitmq_shovel')
login = [POLICY['user'], POLICY['password']]
if mode == 'out':
    queue = POLICY['out_queue']
    # Counts at the hub what the shovel moved there; repeats keep the sealed bytes.
    child = independent('rabbitmq_smoke_consumer', [f'127.0.0.1:{mapped(hub)}', *login, place])
    shovel(queue, queue)
    target = mapped(plant)

    def cut_while_flowing():
        receipts = Path(place)
        while True:
            try:
                counted = len(receipts.read_text(encoding='utf-8').splitlines())
            except OSError:
                counted = 0
            if counted >= POLICY['cut_after_receipts']:
                break
            time.sleep(POLICY['poll_seconds'])
        try:
            cut(queue, queue)
        except Exception as error:
            # A cut that fails must fail the case: end the fixture, so delivery stops.
            print(f'shovel link cut failed: {error}', file=sys.stderr, flush=True)
            os._exit(1)

    threading.Thread(target=cut_while_flowing, daemon=True).start()
else:
    source, queue = POLICY['in_source_queue'], POLICY['in_queue']
    shovel(source, queue)
    child = independent('rabbitmq_in_smoke_publisher',
                        [f'127.0.0.1:{mapped(plant)}', *login, source, str(POLICY['publish_period_ms'])])
    until(lambda: queues(hub).get(queue, (0, 0))[0] > 0, 'no message reached the hub queue')
    cut(source, queue)
    target = mapped(hub)

listener = socket.socket()
listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
listener.bind(('127.0.0.1', int(port)))
listener.listen()
threading.Thread(target=relay, args=(listener, target), daemon=True).start()
say('READY')
child.wait()
raise RuntimeError('independent client ended')
