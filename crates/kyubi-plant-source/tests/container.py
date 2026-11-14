"""Pinned fixture image operations; cleanup always uses the existing ownership checker."""
from pathlib import Path
import subprocess
import time
import tomllib

ROOT = Path(__file__).resolve().parents[3]
POLICY = tomllib.loads((ROOT/'tools/smoke/settings.toml').read_text())


def run(argv):
    result = subprocess.run(argv,capture_output=True,text=True,timeout=POLICY['command_seconds'])
    if result.returncode:
        raise RuntimeError('owned fixture command failed: '+argv[0]+': '+result.stderr.strip())
    return result.stdout


def prepare(image):
    inspected = subprocess.run(['docker','image','inspect',image],capture_output=True)
    if inspected.returncode:
        subprocess.run(['docker','pull',image],check=True)


def start(image,owner,port,internal,arguments,extra=()):
    return run(['docker','run','--pull','never','-d','--name',owner,'--label','kyubi.smoke='+owner,'-p',f'127.0.0.1:{port}:{internal}',*extra,image,*arguments])


def wait(check):
    deadline=time.monotonic()+POLICY['deadline_seconds']
    while True:
        try:
            if check():
                return
        except (OSError,ValueError):
            pass
        if time.monotonic()>deadline:
            raise RuntimeError('owned real fixture did not become ready')
        time.sleep(POLICY['poll_seconds'])
