"""Owned Net-SNMP server, with an immutable image and fixture-only read community."""
from pathlib import Path
import runpy
import sys
import tempfile
import time
import tomllib
ROOT=Path(__file__).resolve().parents[2]
HELPER=runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/container.py'))
SPEC=tomllib.loads(Path(__file__).with_name('smoke-server.toml').read_text())
if __name__=='__main__':
    if sys.argv[1:]==['--prepare']:
        HELPER['prepare'](SPEC['image']);raise SystemExit(0)
    owner,port=sys.argv[1:]
    with tempfile.TemporaryDirectory(prefix='kyubi-snmpd-config-') as directory:
        directory=Path(directory);directory.chmod(0o755)
        config=directory/'snmpd.conf';config.write_text('agentAddress udp:161\nrocommunity fixture\nsysLocation loopback-fixture\n');config.chmod(0o644)
        HELPER['start'](SPEC['image'],owner,port,SPEC['internal_port'],['-f','-Lo','-C','-c','/fixture/snmpd.conf'],['--entrypoint','/usr/sbin/snmpd','-v',str(directory)+':/fixture:ro'])
        # The native probe performs the actual correlated GET; readiness here is process liveness.
        HELPER['wait'](lambda:'true' in HELPER['run'](['docker','inspect','--format','{{.State.Running}}',owner]))
        print('READY 127.0.0.1:'+port,flush=True)
        while True:
            time.sleep(HELPER['POLICY']['poll_seconds'])
