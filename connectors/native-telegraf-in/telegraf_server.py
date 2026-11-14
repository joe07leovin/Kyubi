"""Pinned real Telegraf output, with an owned byte-transparent TCP/stdin bridge.

The bridge lets the real output reach a loopback-only native listener from Docker
without host networking, a host-side gateway exception, or an unauthenticated public bind.
It does not parse or change HTTP, gzip, metrics, tokens, or source acknowledgements.
"""
from pathlib import Path
import runpy
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
ROOT=Path(__file__).resolve().parents[2]
SPEC=tomllib.loads(Path(__file__).with_name('telegraf-server.toml').read_text())


def command(arguments):
    result=subprocess.run(arguments,capture_output=True,text=True,timeout=SPEC['command_seconds'])
    if result.returncode:raise RuntimeError('owned fixture command failed: '+arguments[0])
    return result.stdout


def prepare():
    if subprocess.run(['docker','image','inspect',SPEC['image']],capture_output=True).returncode:
        subprocess.run(['docker','pull',SPEC['image']],check=True)


def serve(owner,port,work):
    with tempfile.TemporaryDirectory(prefix='kyubi-real-telegraf-',dir=work) as directory:
        directory=Path(directory);directory.chmod(0o755)
        metrics=directory/'metrics.lp';metrics.write_text('cpu,host=fixture temperature=21i 1700000000001000000\n');metrics.chmod(0o644)
        config=directory/'telegraf.conf'
        config.write_text(f'''[agent]
interval = "{SPEC['fixture_interval_ms']}ms"
round_interval = false
flush_interval = "{SPEC['fixture_interval_ms']}ms"
metric_batch_size = {SPEC['fixture_batch']}
metric_buffer_limit = {SPEC['fixture_buffer']}
omit_hostname = true
[[inputs.file]]
files = ["/fixture/metrics.lp"]
data_format = "influx"
[[outputs.influxdb_v2]]
urls = ["http://127.0.0.1:{SPEC['bridge_port']}"]
organization = "fixture"
bucket = "fixture"
token = "${{KYUBI_FIXTURE_TOKEN}}"
content_encoding = "gzip"
timeout = "12s"
''');config.chmod(0o644)
        # A restart after an outage reuses the owner name; remove only this owner's earlier container.
        subprocess.run(['docker','rm','-f',owner],capture_output=True,timeout=SPEC['command_seconds'])
        command(['docker','run','--pull','never','-d','--name',owner,'--label','kyubi.smoke='+owner,'-v',str(directory)+':/fixture:ro','--entrypoint','sh',SPEC['image'],'-c','while true; do sleep 1; done'])
        # Alpine ships BusyBox nc. One bidirectional connection remains open for
        # the real output's keep-alive requests, so responses retain their timing.
        finished=threading.Event()
        def bridge():
            while not finished.is_set():
                try:
                    target=socket.create_connection(('127.0.0.1',int(port)),timeout=SPEC['command_seconds'])
                    target.settimeout(None)
                except OSError:
                    finished.wait(SPEC['retry_ms']/1000);continue
                subprocess.run(['docker','exec',owner,'pkill','-x','nc'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=SPEC['command_seconds'])
                child=subprocess.Popen(['docker','exec','-i',owner,'nc','-l','-p',str(SPEC['bridge_port'])],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
                def upstream():
                    try:
                        while data:=child.stdout.read1(SPEC['buffer_bytes']):target.sendall(data)
                    except OSError:pass
                    finally:
                        try:target.shutdown(socket.SHUT_WR)
                        except OSError:pass
                thread=threading.Thread(target=upstream,daemon=True);thread.start()
                try:
                    while data:=target.recv(SPEC['buffer_bytes']):
                        child.stdin.write(data);child.stdin.flush()
                except (OSError,BrokenPipeError):pass
                finally:
                    target.close();child.stdin.close();child.terminate();child.wait(timeout=SPEC['command_seconds']);thread.join(timeout=SPEC['command_seconds']);child.stdout.close()
                finished.wait(SPEC['retry_ms']/1000)
        thread=threading.Thread(target=bridge,daemon=True);thread.start()
        agent=subprocess.Popen(['docker','exec','-e','KYUBI_FIXTURE_TOKEN='+SPEC['fixture_token'],owner,'telegraf','--config','/fixture/telegraf.conf'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            print('READY 127.0.0.1:'+str(port),flush=True)
            while agent.poll() is None:time.sleep(SPEC['retry_ms']/1000)
            raise RuntimeError('real Telegraf producer exited')
        finally:
            finished.set();agent.terminate();agent.wait(timeout=SPEC['command_seconds'])

if __name__=='__main__':
    if sys.argv[1:]==['--prepare']:prepare()
    else:serve(*sys.argv[1:])
