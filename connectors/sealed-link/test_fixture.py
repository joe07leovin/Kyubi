"""Run disposable enrolment and sites against the shipping binary without opening a WAL copy."""
import json
import os
from pathlib import Path
import runpy
import ssl
import tempfile
import unittest
import urllib.error
import urllib.request

LINK = runpy.run_path(str(Path(__file__).with_name('simulate.py')))


class Fixture(unittest.TestCase):
    def test_two_boxes_enrol_approve_show_sites_and_revoke(self):
        binary = LINK['ROOT'] / 'target/debug' / ('kyubi.exe' if os.name == 'nt' else 'kyubi')
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            central = LINK['start'](binary, root / 'central', LINK['SMOKE']['available_port']())
            try:
                for box in ['one', 'two']:
                    home = root / box
                    home.mkdir()
                    config = home / 'channels.toml'
                    config.write_text(LINK['SMOKE']['CONFIG'](box, home / 'state'))
                    central.enrol(config, home, 'plant-' + box)
                    self.assertEqual(LINK['tomllib'].loads(config.read_text())['edge']['site'], 'plant-' + box)
                    context = ssl.create_default_context(cafile=str(central.directory / 'ca.pem'))
                    context.load_cert_chain(str(home / 'box.pem'), str(home / 'box.key'))
                    hello = dict(operation='hello', log=box + '/raw', site='plant-' + box)
                    request = urllib.request.Request(f'https://127.0.0.1:{central.port}/v1/link', data=json.dumps(hello).encode(), headers={'Content-Type': 'application/json'})
                    with urllib.request.urlopen(request, context=context, timeout=LINK['POLICY']['request_seconds']) as response:
                        self.assertEqual(json.load(response), dict(outcome='ready', version='1.0'))
                page = central.call(dict(operation='sites', after=None, limit=2), '/v1/look', True)
                self.assertEqual([item['site'] for item in page['items']], ['plant-one', 'plant-two'])
                self.assertTrue(all(item['head'] is None and item['last_contact'] is not None for item in page['items']))
                central.call(dict(operation='revoke', log='two/raw'), '/v1/link/admin', True)
                with self.assertRaises(urllib.error.HTTPError) as caught:
                    urllib.request.urlopen(request, context=context, timeout=LINK['POLICY']['request_seconds'])
                self.assertEqual(caught.exception.code, 400)
                page = central.call(dict(operation='sites', after=None, limit=2), '/v1/look', True)
                self.assertTrue(page['items'][1]['revoked'])
                self.assertGreater(page['items'][1]['refusals'], 0)
            finally:
                central.child.stop()


if __name__ == '__main__':
    unittest.main()
