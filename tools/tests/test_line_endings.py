"""Prove checkout bytes under both Windows-style and Unix-style Git settings."""
import hashlib
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class LineEndings(unittest.TestCase):
    def test_real_attributes_keep_source_lf_binary_exact_and_frozen_answers_crlf(self):
        with tempfile.TemporaryDirectory(prefix='kyubi-eol-') as temp:
            root = Path(temp) / 'origin'
            root.mkdir()

            def git(*args, cwd=root):
                result = subprocess.run(['git', *map(str, args)], cwd=cwd,
                                        text=True, capture_output=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                return result.stdout

            git('init', '-q')
            git('config', 'user.name', 'Line ending fixture')
            git('config', 'user.email', 'fixture@example.invalid')
            (root / '.gitattributes').write_bytes((ROOT / '.gitattributes').read_bytes())
            expected = {}
            for name in ['testdata/context-010/baseline.toml',
                         'testdata/context-010/company-schema.toml',
                         'testdata/context-010/mapping.csv', 'testdata/context-011/capture.json']:
                body = (ROOT / name).read_bytes()
                self.assertIn(b'\r\n', body)
                self.assertEqual(body.count(b'\n'), body.count(b'\r\n'))
                expected[name] = body
            for name in ['example.rs', 'fixture.json', 'screen.snap', 'script.ps1']:
                (root / name).write_bytes(b'first\r\nsecond\r\n')
                expected[name] = b'first\nsecond\n'
            expected['evidence.bin'] = b'\x00\r\n\xff\n'
            for name, body in expected.items():
                if name.startswith('testdata/') or name.endswith('.bin'):
                    path = root / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(body)
            git('add', '.')
            git('add', '--renormalize', '.')
            git('commit', '-qm', 'Line ending fixture')
            hashes = []
            for setting in ['true', 'false']:
                checkout = Path(temp) / setting
                git('-c', 'core.autocrlf=' + setting, 'clone', '-q', '--no-hardlinks', root, checkout)
                actual = {name: (checkout / name).read_bytes() for name in expected}
                self.assertEqual(actual, expected)
                hashes.append({name: hashlib.sha256(body).hexdigest() for name, body in actual.items()})
            self.assertEqual(hashes[0], hashes[1])


if __name__ == '__main__':
    unittest.main()
