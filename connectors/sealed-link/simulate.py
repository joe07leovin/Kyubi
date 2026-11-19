"""Disposable PKI and enrolment around the real central binary; shared smoke owns the process tree."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import secrets
import ssl
import sys
import time
import tomllib
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
SMOKE = runpy.run_path(str(ROOT / 'tools/smoke/run.py'))
POLICY = tomllib.loads(Path(__file__).with_name('fixture.toml').read_text())


def document(values):
    return '\n'.join(key + ' = ' + SMOKE['VALUE'](value) for key, value in values.items()) + '\n'


def openssl(*args):
    return SMOKE['command'](['openssl', *map(str, args)])


def key(path):
    openssl('genpkey', '-algorithm', 'RSA', '-pkeyopt', f"rsa_keygen_bits:{POLICY['rsa_bits']}", '-out', path)
    path.chmod(0o600)


def pki(directory):
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    if (directory / 'ca.pem').exists():
        return
    key(directory / 'ca.key')
    openssl('req', '-new', '-x509', '-key', directory / 'ca.key', '-out', directory / 'ca.pem',
            '-subj', '/CN=Disposable Link CA', '-days', POLICY['validity_days'],
            '-addext', 'basicConstraints=critical,CA:TRUE', '-addext', 'keyUsage=critical,keyCertSign,cRLSign')
    key(directory / 'server.key')
    openssl('req', '-new', '-key', directory / 'server.key', '-out', directory / 'server.csr', '-subj', '/CN=localhost')
    extensions = directory / 'server.ext'
    extensions.write_text('basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n')
    openssl('x509', '-req', '-in', directory / 'server.csr', '-CA', directory / 'ca.pem', '-CAkey', directory / 'ca.key',
            '-set_serial', secrets.randbits(128), '-days', POLICY['validity_days'], '-extfile', extensions, '-out', directory / 'server.pem')


def start(binary, directory, port):
    pki(directory)
    settings = tomllib.loads((ROOT / 'config/nexo.toml').read_text())
    settings['authority'].update(certificate=str(directory / 'ca.pem'), sha256=hashlib.sha256((directory / 'ca.pem').read_bytes()).hexdigest())
    settings['engine']['directory'] = str(directory / 'central')
    settings['door']['bind'] = f'127.0.0.1:{port}'
    settings['door']['tls'].update(certificate=str(directory / 'server.pem'), client_ca=str(directory / 'ca.pem'))
    config = directory / 'central.toml'
    config.write_text(document(settings))
    token = secrets.token_hex(32)
    environment = dict(os.environ, KYUBI_NEXO_TOKEN=token, KYUBI_NEXO_CA_KEY=(directory / 'ca.key').read_text(), KYUBI_NEXO_SERVER_KEY=(directory / 'server.key').read_text())
    child = SMOKE['Owned']([str(binary), 'nexo', '--settings', str(config)], directory / 'central.log', env=environment, same_group=True)
    try:
        SMOKE['wait'](lambda: 'READY ' in child.path.read_text(errors='replace'), [child])
    except BaseException:
        print(child.path.read_text(errors='replace'), flush=True)
        child.stop()
        raise
    return Central(binary, directory, port, token, child)


class Central:
    def __init__(self, binary, directory, port, token, child):
        self.binary, self.directory, self.port, self.token, self.child = binary, directory, port, token, child
        self.context = ssl.create_default_context(cafile=str(directory / 'ca.pem'))

    def call(self, operation, path='/v1/link', human=False):
        headers = {'Content-Type': 'application/json'}
        if human:
            headers['Authorization'] = 'Bearer ' + self.token
        request = urllib.request.Request(f'https://127.0.0.1:{self.port}{path}', data=json.dumps(operation).encode(), headers=headers)
        with urllib.request.urlopen(request, context=self.context, timeout=POLICY['request_seconds']) as response:
            value = response.read(POLICY['certificate_bytes'] + 1)
        if len(value) > POLICY['certificate_bytes']:
            raise ValueError('Fixture response exceeds its budget')
        return json.loads(value)

    def enrol(self, config, directory, site=None):
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        plant = tomllib.loads(config.read_text())
        box = plant['edge']['id']
        site = site or box
        if not (directory / 'box.pem').exists():
            key(directory / 'box.key')
            openssl('req', '-new', '-key', directory / 'box.key', '-outform', 'DER', '-out', directory / 'box.csr', '-subj', '/CN=Unapproved box')
            # Caller keeps the plant stopped across this boundary; no existing envelope is edited.
            raw = Path(plant['edge']['log_dir'])
            boundary = 1
            if raw.exists() and any(raw.iterdir()):
                status = json.loads(SMOKE['command']([str(self.binary), '--config', str(config), 'sites']))
                head = status['items'][0]['head']
                boundary = 1 if head is None else head['sequence'] + 1
            invitation = self.call(dict(operation='invite', site=site), '/v1/link/admin', True)
            pending = self.call(dict(operation='enrol', code=invitation['code'], log=box + '/raw', valid_from=boundary, request=list((directory / 'box.csr').read_bytes())))
            assert pending['outcome'] == 'pending' and pending['site'] == site
            self.set_site(config, directory, pending['site'])
            print(f'Enrolled {box} as {site} from record {boundary}; pending human approval', flush=True)
            # This is an explicitly disposable simulator; the real API requires the human's token.
            self.call(dict(operation='approve', request=pending['request']), '/v1/link/admin', True)
            approved = self.call(dict(operation='certificate', request=pending['request']))
            (directory / 'box.pem').write_text(ssl.DER_cert_to_PEM_cert(bytes(approved['certificate'])))
            print(f'Approved {box}; decision records site-owner and time', flush=True)
        return box, site

    def set_site(self, config, directory, site):
        """Set the plant's site the way a person does: export, edit, review, then apply."""
        candidate = directory / 'site.toml'
        candidate.unlink(missing_ok=True)

        def settings(*values):
            return SMOKE['command']([str(self.binary), '--config', str(config), 'workspace', 'settings', *map(str, values)])
        settings('export', '--owner', POLICY['site_owner'], '--out', candidate)
        exported = tomllib.loads(candidate.read_text())
        exported['draft']['values']['site'] = site
        candidate.write_text(document(exported))
        review = settings('apply', candidate)
        digest = next(line.removeprefix('Settings review: ') for line in review.splitlines() if line.startswith('Settings review: '))
        settings('apply', candidate, '--confirm', digest)

    def settings(self, directory, site):
        return dict(endpoint=f'https://127.0.0.1:{self.port}/v1/link', site=site, ca=str(self.directory / 'ca.pem'),
                    ca_sha256=hashlib.sha256((self.directory / 'ca.pem').read_bytes()).hexdigest(), certificate=str(directory / 'box.pem'),
                    certificate_sha256=hashlib.sha256((directory / 'box.pem').read_bytes()).hexdigest(), client_key='env:KYUBI_LINK_KEY')

    def witness(self, box, first):
        suffix = '.exe' if os.name == 'nt' else ''
        return SMOKE['command']([str(ROOT / 'target/debug/examples' / ('copy_witness' + suffix)), str(self.directory / 'central.toml'), box, str(first)])


def main():
    binary, port, receipts, config = sys.argv[1:]
    receipts, config = Path(receipts), Path(config)
    directory = receipts.parent / 'link-fixture'
    central = start(Path(binary), directory, int(port))
    try:
        box, site = central.enrol(config, directory)
        values = central.settings(directory, site)
        print(f"READY 127.0.0.1:{port} {values['ca']}|{values['ca_sha256']} {values['certificate']}|{values['certificate_sha256']} {site}", flush=True)
        events = SMOKE['receipt_events']({'receipts': receipts})
        first = max((row['sequence'] for row in events), default=0) + 1
        while central.child.process.poll() is None:
            output = central.witness(box, first)
            if output:
                if receipts.exists() and receipts.stat().st_size + len(output.encode()) > POLICY['receipt_bytes']:
                    raise ValueError('Fixture receipts reached their configured limit')
                with receipts.open('a', encoding='utf-8') as target:
                    target.write(output)
                    target.flush()
                    os.fsync(target.fileno())
                first = json.loads(output.splitlines()[-1])['sequence'] + 1
            time.sleep(POLICY['poll_seconds'])
        raise RuntimeError('Central process exited; see ' + str(central.child.path))
    finally:
        central.child.stop()


if __name__ == '__main__':
    main()
