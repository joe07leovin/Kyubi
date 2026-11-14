"""Owned Net-SNMP server, with an immutable image and fixture-only read community."""
from pathlib import Path
import asyncio
import runpy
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
    with tempfile.TemporaryDirectory(prefix='kyubi-snmpd-config-') as directory:
        directory=Path(directory);directory.chmod(0o755)
        config=directory/'snmpd.conf';config.write_text('agentAddress udp:161\nrocommunity fixture\nsysLocation loopback-fixture\n');config.chmod(0o644)
        backend=HELPER['free_port'](udp=True)
        HELPER['start'](SPEC['image'],owner,backend,SPEC['internal_port'],['-f','-Lo','-C','-c','/fixture/snmpd.conf'],['--entrypoint','/usr/sbin/snmpd','-v',str(directory)+':/fixture:ro'])
        # Wait for the configured UDP bind, not just a live container: the first
        # native GET must not race daemon startup. The actual probe still checks the protocol.
        def ready():
            port_hex=format(int(SPEC['internal_port'].split('/')[0]), '04X')
            sockets=HELPER['run'](['docker','exec',owner,'cat','/proc/net/udp'])
            return any(line.split()[1].rsplit(':',1)[-1].upper()==port_hex for line in sockets.splitlines()[1:])
        asyncio.run(HELPER['relay'](port,backend,ready,'127.0.0.1:'+port,PACKAGE['frame_bytes'],PACKAGE['timeout_ms'],udp=True))
