"""Use the real smoke process-tree kill to verify a server endpoint outage/restart.

This checks native protocol loss/recovery, not a sealed host WAL. Container
ownership, process trees, readiness and source exchange are the existing helpers.
"""
import argparse
import json
import os
from pathlib import Path
import runpy
import socket
import subprocess
import sys
import tempfile
import tomllib
import uuid
ROOT = Path(__file__).resolve().parents[3]
RUNNER = runpy.run_path(str(ROOT/'tools/smoke/run.py'))
PROBE = runpy.run_path(str(Path(__file__).with_name('probe.py')))


def run(case_file, case_id):
    case = next(c for c in tomllib.loads(Path(case_file).read_text())['case'] if c['id'] == case_id)
    with tempfile.TemporaryDirectory(prefix='kyubi-real-restart-') as directory:
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            port = listener.getsockname()[1]
        variables = dict(root=str(ROOT), python=sys.executable, port=str(port),
                         suffix='.exe' if os.name == 'nt' else '', work=directory,
                         owner='kyubi-restart-'+uuid.uuid4().hex)
        owned, source = [], None
        environment = dict(os.environ, **case.get('environment', {}))
        try:
            for command in RUNNER['expand'](case.get('prepare_commands', []), variables):
                subprocess.run(command, check=True, env=environment)
            simulator = RUNNER['start_simulator'](case, variables, owned)
            endpoint = variables['endpoint']
            binary = Path(RUNNER['expand'](case['artifact'], variables))
            manifest = tomllib.loads(subprocess.check_output([str(binary), '--package-manifest', binary.name, '0'*64, str(binary.stat().st_size)], text=True))
            values = {f['id']: f.get('default', '') for f in manifest['setup']['fields']}
            values.update(RUNNER['expand'](case['settings'], variables))
            secrets = {c['field']: environment[values[c['field']].split(':', 1)[1]]
                       for c in manifest.get('credentials', []) if values.get(c['field'])}
            source = PROBE['Source'](binary, manifest, dict(adapter=manifest['id'], values=values), case['channels'], secrets)
            def reading():
                reply = source.call(dict(kind='read', limit=1))
                return reply if reply.get('samples') or any(e.get('kind') == 'reading' for e in reply.get('events', [])) else False
            RUNNER['wait'](reading)
            print('Observed real native reading',flush=True)
            simulator.stop()  # SIGKILL / Windows job close, exactly as host smoke.
            def lost():
                reply = source.call(dict(kind='read', limit=1))
                return reply if reply.get('kind') == 'failed' or any(e.get('kind') == 'loss' for e in reply.get('events', [])) else False
            RUNNER['wait'](lost)
            print('Observed native loss after process-tree kill',flush=True)
            source.stop()
            source = None
            # Keep the same owner and address: start must retire only its own old container.
            variables['endpoint'] = endpoint
            RUNNER['start_simulator'](case, variables, owned, suffix='restarted')
            assert variables['endpoint'] == endpoint
            # A failed native operation closes its process; the host reopens it.
            source = PROBE['Source'](binary, manifest, dict(adapter=manifest['id'], values=values), case['channels'], secrets)
            RUNNER['wait'](reading)
            print('PASS: real native read, fixture-tree kill causes loss, same-owner/address restart recovers')
        finally:
            try:
                if source is not None:
                    source.stop()
            finally:
                for child in reversed(owned):
                    child.stop()
                for command in RUNNER['expand'](case.get('cleanup_commands', []), variables):
                    subprocess.run(command, check=True, env=environment)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('case_file')
    parser.add_argument('--case', required=True)
    args = parser.parse_args()
    run(args.case_file, args.case)
