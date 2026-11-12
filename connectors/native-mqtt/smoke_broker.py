"""Owned public/authenticated fixture listeners and independent wire observer."""
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import time
import tomllib
ROOT = Path(__file__).resolve().parents[2]
POLICY = tomllib.loads(Path(__file__).with_name('smoke-broker.toml').read_text())

def run(*args, **kwargs):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=POLICY['command_seconds'], **kwargs)
    if result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result.stdout

if sys.argv[1:] == ['--prepare']:
    inspected = subprocess.run(['docker','image','inspect',POLICY['image']],capture_output=True)
    if inspected.returncode:
        print('Pulling simulator image before readiness timing: ' + POLICY['image'],flush=True)
        raise SystemExit(subprocess.run(['docker','pull',POLICY['image']]).returncode)
    print('Simulator image is available: ' + POLICY['image'],flush=True)
    raise SystemExit(0)

owner, port, receipts = sys.argv[1:]
with socket.socket() as listener:
    listener.bind(('127.0.0.1',0))
    auth_port = listener.getsockname()[1]
folder = Path(receipts).parent
password_file = folder / 'broker.passwd'
password_file.write_text('')
config = folder / 'broker.conf'
config.write_text('per_listener_settings true\nlistener 1883 0.0.0.0\nallow_anonymous true\n'
                  'listener 1884 0.0.0.0\nallow_anonymous false\npassword_file /mosquitto/config/passwd\npersistence false\n')
print('Starting owned broker ' + owner,flush=True)
run('docker','run','--pull','never','-d','--name',owner,'--label',f'kyubi.smoke={owner}',
    '-p',f'127.0.0.1:{port}:1883','-p',f'127.0.0.1:{auth_port}:1884',
    '--mount',f'type=bind,source={config},target=/mosquitto/config/mosquitto.conf,readonly',
    '--mount',f'type=bind,source={password_file},target=/mosquitto/config/passwd,readonly',POLICY['image'])
# A disposable account; the generated real password travels only on private stdin.
# Only the broker's salted hash is stored in this owned fixture, never plaintext.
run('docker','exec','-i',owner,'sh','-c',
    'read PW; mosquitto_passwd -b -c /tmp/smoke-passwd fixture-user "$PW"', input=secrets.token_urlsafe(32)+'\n')
password_file.write_text(run('docker','exec',owner,'cat','/tmp/smoke-passwd'))
run('docker','kill','--signal','HUP',owner)
deadline = time.monotonic()+POLICY['deadline_seconds']
while True:
    try:
        with socket.create_connection(('127.0.0.1',int(port)),timeout=1):break
    except OSError:
        if time.monotonic()>deadline:
            print(run('docker','logs',owner),file=sys.stderr,flush=True)
            raise
        time.sleep(POLICY['poll_seconds'])
observer = ROOT/'target/debug/examples'/('mqtt_smoke_consumer.exe' if sys.platform=='win32' else 'mqtt_smoke_consumer')
child = subprocess.Popen([str(observer),port,owner,receipts],stdout=subprocess.PIPE,text=True)
if child.stdout.readline().strip()!='READY':raise RuntimeError('independent consumer did not become ready')
print(f'READY auth_port={auth_port}',flush=True)
child.wait()
raise RuntimeError('independent consumer ended')
