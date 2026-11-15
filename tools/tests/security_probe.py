"""Disposable hostile branches: exercise the actual installed policy scanners."""
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def command(args, cwd):
    return subprocess.run(list(map(str, args)), cwd=cwd, text=True, capture_output=True)


def write_package(root, dependencies=''):
    (root / 'Cargo.toml').write_text('[package]\nname="policy-probe"\nversion="0.0.0"\nedition="2024"\nlicense="MIT"\n[dependencies]\n' + dependencies)
    (root / 'src').mkdir(exist_ok=True)
    (root / 'src/lib.rs').write_text('// Disposable policy probe.\n')


def main():
    with tempfile.TemporaryDirectory(prefix='kyubi-hostile-policy-') as temp:
        root = Path(temp)
        for args in [['git', 'init', '-q'], ['git', 'config', 'user.name', 'Policy fixture'],
                     ['git', 'config', 'user.email', 'fixture@example.invalid']]:
            assert command(args, root).returncode == 0
        write_package(root)
        assert command(['git', 'add', '.'], root).returncode == 0
        assert command(['git', 'commit', '-qm', 'clean fixture'], root).returncode == 0
        assert command(['git', 'switch', '-qc', 'hostile-advisory'], root).returncode == 0
        write_package(root, 'rsa="=0.9.10"\n')
        advisory = command(['cargo', 'deny', '--manifest-path', root / 'Cargo.toml',
                            '--config', ROOT / 'deny.toml', 'check', 'advisories'], root)
        assert advisory.returncode != 0 and 'RUSTSEC-2023-0071' in advisory.stderr, advisory.stderr
        print('CAUGHT known advisory: rsa 0.9.10 / RUSTSEC-2023-0071 (nonzero)')
        assert command(['git', 'switch', '-qc', 'hostile-gpl'], root).returncode == 0
        dependency = root / 'hostile-gpl'
        dependency.mkdir()
        write_package(dependency)
        manifest = dependency / 'Cargo.toml'
        manifest.write_text(manifest.read_text().replace('name="policy-probe"', 'name="hostile-gpl"').replace('license="MIT"', 'license="GPL-3.0-only"'))
        write_package(root, 'hostile-gpl={path="hostile-gpl"}\n')
        licence = command(['cargo', 'deny', '--manifest-path', root / 'Cargo.toml',
                           '--config', ROOT / 'deny.toml', 'check', 'licenses'], root)
        assert licence.returncode != 0 and 'GPL-3.0-only' in licence.stderr, licence.stderr
        print('CAUGHT forbidden licence: GPL-3.0-only dependency (nonzero)')
        assert command(['git', 'switch', '-qc', 'hostile-secrets'], root).returncode == 0
        # Construct public canaries here so the probe itself contains no token match.
        (root / 'credential.txt').write_text('ghp_' + 'A1b2C3d4' * 5 + '\n')
        (root / 'key.pem').write_bytes((ROOT / 'crates/kyubi-ingest-json/tests/fixtures/tls/server-key.pem').read_bytes())
        assert command(['git', 'add', '.'], root).returncode == 0
        assert command(['git', 'commit', '-qm', 'hostile test values'], root).returncode == 0
        # Remove them from HEAD too: history must still catch both.
        (root / 'credential.txt').unlink()
        (root / 'key.pem').unlink()
        assert command(['git', 'add', '-u'], root).returncode == 0
        assert command(['git', 'commit', '-qm', 'remove canaries from head'], root).returncode == 0
        report = root / 'report.json'
        secret = command(['gitleaks', 'git', '--config', ROOT / '.gitleaks.toml', '--redact',
                          '--log-opts=--all', '--report-format=json', '--report-path', report], root)
        assert secret.returncode == 1, secret.stderr
        rules = {finding['RuleID'] for finding in json.loads(report.read_text())}
        assert {'github-pat', 'private-key'} <= rules, rules
        print('CAUGHT historical token and private key on hostile branch after removal from HEAD (nonzero)')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
