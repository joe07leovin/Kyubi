"""Owned RabbitMQ broker and independent observer; image preparation has its own deadline."""
from pathlib import Path
import subprocess
import sys
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
POLICY = tomllib.loads((HERE / 'smoke-broker.toml').read_text())


def run(*args, timeout=None):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=timeout or POLICY['command_seconds'])
    if result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result.stdout


if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker', 'image', 'inspect', POLICY['image']], capture_output=True)
    if inspected.returncode:
        print('Pulling broker image before readiness timing: ' + POLICY['image'], flush=True)
        result = subprocess.run(['docker', 'pull', POLICY['image']])
        raise SystemExit(result.returncode)
    print('Broker image is available: ' + POLICY['image'], flush=True)
    raise SystemExit(0)

owner, port, receipts = sys.argv[1:]
# RabbitMQ's config parser refuses CR line ends, and a Windows checkout may turn the
# repository file into CRLF: mount an LF-only copy from this run's own folder.
config = Path(receipts).resolve().parent / 'rabbitmq-smoke.conf'
config.write_text((HERE / POLICY['config']).read_text(encoding='utf-8'), encoding='utf-8', newline='\n')
print('Starting owned broker ' + owner, flush=True)
run('docker', 'run', '--pull', 'never', '-d', '--name', owner, '--label', f'kyubi.smoke={owner}',
    '--memory', POLICY['memory'], '--cpus', POLICY['cpus'],
    '-v', f'{config}:/etc/rabbitmq/conf.d/90-kyubi-smoke.conf:ro',
    '-p', f"127.0.0.1:{port}:{POLICY['internal_port']}", POLICY['image'])
deadline = time.monotonic() + POLICY['deadline_seconds']
while True:
    try:
        run('docker', 'exec', owner, 'rabbitmq-diagnostics', '-q', 'check_port_connectivity',
            timeout=POLICY['probe_seconds'])
        break
    except (RuntimeError, subprocess.TimeoutExpired):
        state = subprocess.run(['docker', 'container', 'inspect', '-f', '{{.State.Running}}', owner],
                               capture_output=True, text=True, timeout=POLICY['command_seconds'])
        if state.stdout.strip() != 'true':
            # The broker stopped by itself: show why instead of waiting for the deadline.
            print(subprocess.run(['docker', 'logs', owner], capture_output=True, text=True,
                                 timeout=POLICY['command_seconds']).stdout, file=sys.stderr, flush=True)
            raise RuntimeError('owned broker stopped during startup; its log is above')
        if time.monotonic() > deadline:
            print(run('docker', 'logs', owner), file=sys.stderr, flush=True)
            raise
        time.sleep(POLICY['poll_seconds'])
print('Broker ready; starting independent consumer', flush=True)
observer = ROOT / 'target/debug/examples' / ('rabbitmq_smoke_consumer.exe' if sys.platform == 'win32' else 'rabbitmq_smoke_consumer')
child = subprocess.Popen([str(observer), f'127.0.0.1:{port}', POLICY['consumer_user'], POLICY['consumer_password'], receipts],
                         stdout=subprocess.PIPE, text=True)
if child.stdout.readline().strip() != 'READY':
    raise RuntimeError('independent consumer did not become ready')
print('READY', flush=True)
child.wait()
raise RuntimeError('independent consumer ended')
