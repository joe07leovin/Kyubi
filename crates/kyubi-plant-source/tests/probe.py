"""Own an independent protocol simulator and exercise the actual native source exchange."""
import argparse
import json
import os
import re
import socket
import uuid
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import tomllib
ROOT = Path(__file__).resolve().parents[3]
POLICY = tomllib.loads((ROOT/'config/source-process-defaults.toml').read_text())
EXPAND = runpy.run_path(str(ROOT/'tools/smoke/run.py'))['expand']


class Source:
    def __init__(self, binary, manifest, settings, channels, secrets):
        self.version = 4 if manifest['contract'] == 'source-v4' else 3
        self.sequence = 0
        self.child = subprocess.Popen([str(binary), '--request-bytes', str(POLICY['request_bytes']), '--reply-bytes', str(POLICY['response_bytes']), '--json-depth', str(POLICY['json_depth'])], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        try:
            assert self.call(dict(kind='describe'))['kind'] == 'described'
            opened = dict(kind='open', connection='protocol-probe', purpose='collect', settings=settings, channels=channels)
            if self.version == 4:
                opened['credentials'] = secrets
            result = self.call(opened)
            assert result['kind'] == 'opened', 'source did not open: '+result['kind']+': '+result.get('reason', '')
        except BaseException:
            self.stop()
            raise

    def call(self, operation):
        self.sequence += 1
        request = dict(version=self.version, request_id=self.sequence, operation=operation)
        self.child.stdin.write(json.dumps(request)+'\n'); self.child.stdin.flush()
        line = self.child.stdout.readline()
        if not line:
            raise AssertionError('source closed before response')
        response = json.loads(line)
        assert response['request_id'] == self.sequence
        return response['result']

    def stop(self):
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait(timeout=POLICY['close_timeout_ms']/1000)
        for stream in (self.child.stdin, self.child.stdout, self.child.stderr):
            stream.close()


def probe(case_file, binary=None, endpoint=None, case_index=0):
    case = tomllib.loads(Path(case_file).read_text())['case'][case_index]
    with tempfile.TemporaryDirectory(prefix='kyubi-plant-probe-') as directory:
        control = Path(directory)/'control'
        control.write_text('ready')
        variables = dict(root=str(ROOT), python=sys.executable, port='0', suffix='.exe' if os.name == 'nt' else '', work=directory)
        variables['owner']='kyubi-plant-probe-'+uuid.uuid4().hex
        fixture_environment=dict(os.environ, **case.get('environment', {}))
        if 'docker' in case.get('requires_commands',[]):
            with socket.socket() as listener:
                listener.bind(('127.0.0.1',0));variables['port']=str(listener.getsockname()[1])
        simulator, source = None, None
        try:
            if endpoint is None:
                for command in EXPAND(case.get('prepare_commands', []),variables):
                    subprocess.run(command,check=True,env=fixture_environment)
                command = EXPAND(case['simulator_command'], variables)
                if 'docker' not in case.get('requires_commands',[]):
                    command += [str(control)]
                simulator = subprocess.Popen(command, stdout=subprocess.PIPE, text=True, env=fixture_environment)
                ready = simulator.stdout.readline().strip()
                assert ready.startswith('READY '), 'protocol simulator did not become ready'
                match=re.search(case['ready_line'], ready)
                assert match and match['endpoint']==ready.split(' ',1)[1], 'readiness pattern truncated endpoint'
                endpoint = match['endpoint']
            variables['endpoint'] = endpoint
            binary = Path(binary or EXPAND(case['artifact'], variables)).resolve()
            manifest = tomllib.loads(subprocess.check_output([str(binary),'--package-manifest',binary.name,'0'*64,str(binary.stat().st_size)],text=True))
            values = {f['id']:f.get('default','') for f in manifest['setup']['fields']}
            values.update(EXPAND(case['settings'],variables))
            secrets = {}
            for field in manifest.get('credentials',[]):
                reference = values[field['field']]
                scheme, name = reference.split(':',1)
                assert scheme == 'env'
                secrets[field['field']] = fixture_environment[name]
            source = Source(binary,manifest,dict(adapter=manifest['id'],values=values),case['channels'],secrets)
            versions = source.call(dict(kind='peer_versions'))
            assert versions['kind'] == 'peer_versions'
            browse = source.call(dict(kind='browse',cursor=None,limit=len(case['channels'])))
            assert browse['kind'] == 'browsed' and browse['channels']
            observed = []
            loss_observed = False
            audit = control.with_suffix('.confirm.jsonl')
            auditing = case.get('probe_receipt_audit', False) and simulator is not None and 'docker' not in case.get('requires_commands',[])
            # A peer whose Open read also carries events (DNP3's integrity poll) takes a receipt
            # for it too; every other peer's first answer needs none. Declared per package.
            opened = 1 if case.get('probe_open_receipt', False) else 0
            def confirmed():
                return len(audit.read_text().splitlines()) if audit.exists() else 0
            offer = None
            for turn in range(4):
                if offer is not None:
                    assert source.call(dict(kind='sealed_through',token=offer))['kind'] == 'sealed_through'
                    offer = None
                result = source.call(dict(kind='read',limit=100))
                if result['kind'] == 'positioned':
                    offer, result = result['token'], result['batch']
                assert result['kind'] in ('read','events'), 'poll was not successful: '+result.get('reason','')
                samples = result.get('samples',[]) + [event['sample'] for event in result.get('events',[]) if event['kind']=='reading']
                observed.extend(samples)
                if auditing:
                    # The reply to this poll proves the peer handled any earlier confirm.
                    assert offer is not None, 'a peer with delivery receipts must take the sealed-through receipt'
                    assert confirmed() == max(0, turn-1+opened), 'peer confirmed a response that was not reported sealed, or missed one that was'
                assert all(sample['payload'] for sample in samples)
            if auditing:
                # A Read is not a receipt: with the last batch unsealed it is refused, never confirmed.
                before = confirmed()
                assert source.call(dict(kind='read',limit=100))['kind'] == 'failed', 'a Read before the sealed-through receipt must be refused'
                source.stop()
                assert confirmed() == before, 'peer confirmed a response that was not reported sealed'
                source = Source(binary,manifest,dict(adapter=manifest['id'],values=values),case['channels'],secrets)
                # The first Read after Open returns what Open already polled; take it first.
                result = source.call(dict(kind='read',limit=100))
                assert result['kind'] == 'positioned', 'poll was not successful: '+result.get('reason','')
                offer = result['token']
            assert {sample['channel']['address'] for sample in observed} == {c['address'] for c in case['channels']}
            if case.get('probe_clock', False):
                assert any(sample['source_time_ms'] is not None for sample in observed), 'event clock must come from the peer'
            if simulator is not None and 'docker' not in case.get('requires_commands',[]):
                if offer is not None:
                    assert source.call(dict(kind='sealed_through',token=offer))['kind'] == 'sealed_through'
                control.write_text(case['probe_fault'])
                result = source.call(dict(kind='read',limit=100))
                if result['kind'] == 'positioned':
                    result = result['batch']
                loss_observed = result['kind']=='failed' or any(e['kind']=='loss' for e in result.get('events',[]))
                assert loss_observed, 'a bad poll or sequence/overflow loss must not look successful'
            print('PASS: real protocol reads, Browse, peer evidence, original clocks/flags'
                  + (' and explicit loss' if loss_observed else ''))
        finally:
            if source is not None:
                source.stop()
            if simulator is not None:
                simulator.kill(); simulator.wait(timeout=POLICY['close_timeout_ms']/1000); simulator.stdout.close()
                for command in EXPAND(case.get('cleanup_commands',[]),variables):
                    subprocess.run(command,check=True,env=fixture_environment)


if __name__ == '__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('case_file');parser.add_argument('--binary');parser.add_argument('--endpoint')
    parser.add_argument('--case-index', type=int, default=0)
    args=parser.parse_args();probe(args.case_file,args.binary,args.endpoint,args.case_index)
