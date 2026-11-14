"""Pinned official agent and a read-only SHDR fixture in the same owned container."""
from http.client import HTTPConnection
import asyncio
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time
import tomllib
ROOT=Path(__file__).resolve().parents[2]
HELPER=runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/container.py'))
SPEC=tomllib.loads(Path(__file__).with_name('smoke-server.toml').read_text())
PACKAGE=tomllib.loads(Path(__file__).with_name('policy.toml').read_text())

if __name__=='__main__':
    if sys.argv[1:]==['--prepare']:
        HELPER['prepare'](SPEC['image']);raise SystemExit(0)
    owner,port=sys.argv[1:]
    with tempfile.TemporaryDirectory(prefix='kyubi-agent-config-') as directory:
        directory=Path(directory);directory.chmod(0o755)
        devices=directory/'devices.xml'
        devices.write_text('<MTConnectDevices xmlns="urn:mtconnect.org:MTConnectDevices:2.2"><Header creationTime="2026-01-01T00:00:00Z" sender="fixture" instanceId="1" version="1.0"/><Devices><Device id="dev" name="fixture" uuid="fixture"><DataItems><DataItem id="temp" name="temp" category="SAMPLE" type="TEMPERATURE" units="CELSIUS"/></DataItems></Device></Devices></MTConnectDevices>');devices.chmod(0o644)
        config=directory/'agent.cfg'
        config.write_text('logger_config {\n output = cout\n logging_level = warning\n}\nDevices = /fixture/devices.xml\nPort = 5000\nSchemaVersion = 2.2\nDisableAgentDevice = true\nAdapters {\n fixture {\n Host = 127.0.0.1\n Port = 7878\n ReconnectInterval = 500\n }\n}\n');config.chmod(0o644)
        backend=HELPER['free_port']()
        HELPER['start'](SPEC['image'],owner,backend,SPEC['internal_port'],['/usr/bin/mtcagent','run','/fixture/agent.cfg'],['-v',str(directory)+':/fixture:ro'])
        # nc, date and sh ship in this pinned image. Fixture writes only to its own SHDR socket.
        script='while true; do n=0; while true; do n=$((n+1)); printf "%s|temp|%s.250\\n" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$n"; sleep '+str(PACKAGE['poll_ms']/1000)+'; done | nc -l -p 7878; done'
        producer=subprocess.Popen(['docker','exec',owner,'sh','-c',script],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            def ready():
                connection=HTTPConnection('127.0.0.1',int(port),timeout=PACKAGE['timeout_ms']/1000)
                try:
                    connection.request('GET','/current');response=connection.getresponse();body=response.read(PACKAGE['frame_bytes'])
                    return response.status==200 and b'dataItemId="temp"' in body and b'.25<' in body
                finally:
                    connection.close()
            asyncio.run(HELPER['relay'](port,backend,ready,'http://127.0.0.1:'+port+'/',PACKAGE['frame_bytes'],PACKAGE['timeout_ms']))
        finally:
            producer.terminate();producer.wait(timeout=HELPER['POLICY']['command_seconds'])
