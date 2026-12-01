"""Fail-closed check entrypoint. Selection and expectations live beside CI workflows."""
import argparse
import collections
import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
PLANS = ROOT / '.github/checks.toml'


def run(args, **kwargs):
    result = subprocess.run(list(map(str, args)), text=True, **kwargs)
    if result.returncode:
        if kwargs.get("capture_output"):
            for line in result.stdout.splitlines():
                try:
                    item = json.loads(line)
                    if item.get("reason") == "compiler-message":
                        print(item["message"]["rendered"], file=sys.stderr, end="")
                except ValueError:
                    print(line, file=sys.stderr)
            print(result.stderr, file=sys.stderr, end="")
        raise RuntimeError(f'command exited {result.returncode}: {args[0]}')
    return result


def outcomes(output):
    found = {}
    for name, status, reason in re.findall(r'^test (.+?) \.\.\. (ok|FAILED|ignored)([^\n]*)$', output, re.M):
        if name in found:
            raise RuntimeError(f'duplicate test outcome: {name}')
        if status == 'ignored' and not reason.strip(' ,'):
            raise RuntimeError(f'ignored test has no reason: {name}')
        found[name] = (status, reason.strip(' ,'))
    return found


def verify(listed, actual, required):
    if set(listed) != set(actual):
        raise RuntimeError(f'test outcomes differ from listing: missing={sorted(set(listed)-set(actual))}, extra={sorted(set(actual)-set(listed))}')
    for name, status in required.items():
        if name not in actual or actual[name][0] != status:
            raise RuntimeError(f'expected test did not {status}: {name}')
    if any(status == 'FAILED' for status, _ in actual.values()):
        raise RuntimeError('tests failed')


def report_counts(counts):
    executed = counts['ok'] + counts['FAILED']
    print(f'CHECKED: {executed} tests run; {counts["ignored"]} ignored with reason; {counts["FAILED"]} failed')


def python_tests(plan, suite):
    import unittest
    sys.path.insert(0, str(ROOT))
    selected = plan['suites'][suite]
    loaded = unittest.defaultTestLoader.loadTestsFromNames(selected['python_modules'])

    def names(node):
        if isinstance(node, unittest.TestSuite):
            return [name for child in node for name in names(child)]
        return [node.id()]

    listed = names(loaded)
    if len(listed) != len(set(listed)):
        raise RuntimeError("duplicate Python test identifiers; check the module selection/imports")
    actual = {}

    class Result(unittest.TextTestResult):
        def addSuccess(self, test):
            super().addSuccess(test)
            actual[test.id()] = ('ok', '')

        def addFailure(self, test, error):
            super().addFailure(test, error)
            actual[test.id()] = ('FAILED', '')

        def addError(self, test, error):
            super().addError(test, error)
            actual[test.id()] = ('FAILED', '')

        def addSkip(self, test, reason):
            super().addSkip(test, reason)
            if not reason:
                raise RuntimeError('ignored Python test has no reason: ' + test.id())
            actual[test.id()] = ('ignored', reason)

    result = unittest.TextTestRunner(stream=sys.stdout, verbosity=2, resultclass=Result).run(loaded)
    counts = collections.Counter(status for status, _ in actual.values())
    report_counts(counts)
    required = {entry['name']: entry['status'] for entry in plan['expected_python'] if suite in entry['suites']}
    verify(listed, actual, required)
    if not result.wasSuccessful() or not counts['ok']:
        raise RuntimeError('Python tests failed or no tests ran')


def tests(plan, suite):
    selected = plan['suites'][suite]
    if 'python_modules' in selected:
        return python_tests(plan, suite)
    metadata = json.loads(run(['cargo', 'metadata', '--no-deps', '--format-version=1'], cwd=ROOT, capture_output=True).stdout)
    packages = {p['id']: p for p in metadata['packages']}
    seen = set()
    counts = collections.Counter()
    try:
        for command in selected['commands']:
            args = command['args']
            build = run(['cargo', 'test', '--locked', '--no-run', '--message-format=json', *args], cwd=ROOT, capture_output=True)
            print(build.stderr, end='')
            artifacts = {}
            for line in build.stdout.splitlines():
                obj = json.loads(line)
                if obj.get('reason') == 'compiler-artifact' and obj.get('executable') and obj['profile']['test']:
                    package = packages[obj['package_id']]
                    key = (package['name'], obj['target']['name'])
                    artifacts[key] = (obj['executable'], Path(package['manifest_path']).parent)
            if not artifacts:
                raise RuntimeError('no test executables were built')
            for (package, target), (exe, cwd) in artifacts.items():
                options = ['--format=pretty', '--color=never', '--test-threads=1']
                if command.get('ignored'):
                    options.append('--ignored')
                filters = command.get('filter') or []
                options.extend([filters] if isinstance(filters, str) else filters)
                listing = run([exe, *options, '--list'], cwd=cwd, capture_output=True).stdout
                names = re.findall(r'^(.+): test$', listing, re.M)
                completed = subprocess.run([exe, *options], cwd=cwd, capture_output=True, text=True,
                                           timeout=selected['timeout_seconds'])
                print(f'=== {package}/{target} ===\n{completed.stdout}', end='', flush=True)
                if completed.stderr:
                    print(completed.stderr, file=sys.stderr, end='')
                actual = outcomes(completed.stdout)
                required = {e['name']: e['status'] for e in plan['expected']
                            if suite in e['suites'] and e['package'] == package and e['target'] == target}
                for name, (status, reason) in actual.items():
                    seen.add((package, target, name, status))
                    counts[status] += 1
                    if status == 'ignored':
                        print(f'IGNORED {package}/{target}/{name}: {reason}')
                verify(names, actual, required)
                if completed.returncode:
                    raise RuntimeError(f'{package}/{target} exited {completed.returncode}')
        for entry in plan['expected']:
            if suite in entry['suites'] and (entry['package'], entry['target'], entry['name'], entry['status']) not in seen:
                raise RuntimeError(f'expected test did not run: {entry["package"]}/{entry["target"]}/{entry["name"]} ({entry["status"]})')
        if not counts['ok']:
            raise RuntimeError('no tests ran')
        if selected.get('docs'):
            run(['cargo', 'test', '--locked', '--doc', *selected['docs']], cwd=ROOT)
    finally:
        report_counts(counts)


def check_expiry(policy, today=None):
    today = today or datetime.date.today()
    for exception in policy.get('exceptions', []):
        if not exception.get('name') or not exception.get('reason'):
            raise RuntimeError('every exception needs a name and reason')
        added = datetime.date.fromisoformat(str(exception['added']))
        expires = datetime.date.fromisoformat(str(exception['expires']))
        if not added <= today <= expires:
            raise RuntimeError(f'exception outside its dates: {exception["name"]}')


def check_licence_exceptions(policy, plan):
    """A licence outside the allowlist needs a dated, named decision for each crate it covers."""
    dated = {crate: exception
             for exception in plan.get('exceptions', []) if exception.get('scope') == 'licence'
             for crate in exception.get('crates', [])}
    for entry in policy['licenses'].get('exceptions', []):
        name = entry.get('name') or entry.get('crate')
        if name not in dated:
            raise RuntimeError('undated licence exception: ' + str(name))
        if set(entry.get('allow', [])) != set(dated[name].get('licences', [])):
            raise RuntimeError('licence exception differs from its dated decision: ' + str(name))


def check_advisory_paths(plan, metadata):
    """Dated external exceptions never cover workspace edges or unreviewed upstream paths."""
    scoped = [e for e in plan.get('exceptions', [])
              if e.get('scope') == 'advisory' and 'dependency_paths' in e]
    if not scoped:
        return
    try:
        packages = {p['id']: p for p in metadata['packages']}
        members = set(metadata['workspace_members'])
        nodes = metadata['resolve']['nodes']
        if (not members or not members <= packages.keys()
                or not members <= {node['id'] for node in nodes}):
            raise ValueError('missing resolved workspace members')
    except (KeyError, TypeError, ValueError) as error:
        raise RuntimeError('advisory path check requires the full resolved workspace graph') from error
    allowed = set()
    protected = set()
    for exception in scoped:
        paths = exception['dependency_paths']
        crates = set(exception.get('crates', []))
        if not paths or not crates:
            raise RuntimeError('advisory path decision needs crates and dependency_paths')
        for path in paths:
            if (not isinstance(path, list) or len(path) < 2
                    or any(not isinstance(p, str) or not all(p.rpartition('@')) for p in path)
                    or path[-1].rpartition('@')[0] not in crates):
                raise RuntimeError('invalid advisory dependency path: ' + exception['name'])
            allowed.update(zip(path, path[1:]))
            protected.update(p.rpartition('@')[0] for p in path[1:])
        if crates != {path[-1].rpartition('@')[0] for path in paths}:
            raise RuntimeError('advisory dependency paths omit a covered crate')
    for node in nodes:
        try:
            parent = packages[node['id']]
            for edge in node['deps']:
                child = packages[edge['pkg']]
                if child['name'] not in protected:
                    continue
                pair = (parent['name'] + '@' + parent['version'],
                        child['name'] + '@' + child['version'])
                if parent['id'] in members:
                    raise RuntimeError('direct workspace advisory path: ' + ' -> '.join(pair))
                if pair not in allowed:
                    raise RuntimeError('unapproved advisory path: ' + ' -> '.join(pair))
        except (KeyError, TypeError) as error:
            raise RuntimeError('advisory path check requires complete resolved dependency edges') from error


def secret_scan(args, scope, exceptions):
    import tempfile
    with tempfile.TemporaryDirectory(prefix='kyubi-scan-report-') as temp:
        report = Path(temp) / 'findings.json'
        result = subprocess.run(['gitleaks', *args, '--config', str(ROOT / '.gitleaks.toml'),
                                 '--redact', '--report-format=json', '--report-path', str(report)],
                                cwd=ROOT, text=True, capture_output=True)
        if result.returncode not in (0, 1) or not report.exists():
            raise RuntimeError('secret scanner did not complete: ' + result.stderr)
        findings = json.loads(report.read_text()) or []
        failures = []
        for finding in findings:
            matched = None
            for exception in exceptions:
                if exception.get('scope') != scope:
                    continue
                if scope == 'history':
                    matches = exception['fingerprint'] == finding['Fingerprint']
                else:
                    file = Path(finding['File'])
                    relative = file.relative_to(args[1]).as_posix()
                    import hashlib
                    matches = (relative == exception['path'] and finding['RuleID'] == exception['rule']
                               and hashlib.sha256(file.read_bytes()).hexdigest() == exception['sha256'])
                if matches:
                    matched = exception
                    break
            if matched:
                print(f'TEST VALUE {scope}: {matched["name"]}; expires {matched["expires"]}')
            else:
                failures.append(f'{finding["RuleID"]}: {finding["File"]}:{finding["StartLine"]}')
        print(f'SECRETS {scope}: {len(findings)} findings; {len(failures)} unexcepted')
        if failures:
            raise RuntimeError('unreviewed secret matches: ' + '; '.join(failures))


def security(plan):
    import shutil
    import tempfile
    check_expiry(plan)
    versions = plan['security_tools']
    for args, version in [(['cargo', 'deny', '--version'], versions['cargo_deny']),
                          (['gitleaks', 'version'], versions['gitleaks'])]:
        reported = run(args, cwd=ROOT, capture_output=True).stdout.strip()
        if version not in reported.split():
            raise RuntimeError(f'install pinned scanner {args[0]} {version}; found {reported}')
    if run(['git', 'rev-parse', '--is-shallow-repository'], cwd=ROOT, capture_output=True).stdout.strip() != 'false':
        raise RuntimeError('history scan requires a full checkout (fetch-depth: 0)')
    # No advisory ignore can be introduced without a matching dated policy entry.
    policy = tomllib.loads((ROOT / 'deny.toml').read_text())
    for entry in policy['advisories'].get('ignore', []):
        name = entry if isinstance(entry, str) else entry.get('id', entry.get('crate'))
        if not any(e['name'] == name and e.get('scope') == 'advisory' for e in plan.get('exceptions', [])):
            raise RuntimeError('undated advisory exception: ' + str(name))
    check_licence_exceptions(policy, plan)
    metadata = json.loads(run(['cargo', 'metadata', '--locked', '--all-features',
                               '--format-version=1'], cwd=ROOT, capture_output=True).stdout)
    check_advisory_paths(plan, metadata)
    if policy['licenses'].get('private', {}).get('ignore') and not any(
            entry.get('scope') == 'workspace-licensing' for entry in plan.get('exceptions', [])):
        raise RuntimeError('unpublished-workspace licence scope requires a dated policy entry')
    failures = []
    dependency = subprocess.run(['cargo', 'deny', '--locked', '--config', 'deny.toml', 'check'], cwd=ROOT)
    if dependency.returncode:
        failures.append('dependency policy failed')
    try:
        secret_scan(['git', '--log-opts=--all'], 'history', plan.get('exceptions', []))
    except RuntimeError as error:
        failures.append(str(error))
    # Scan tracked and unignored working files, including additions, without
    # traversing build/state folders. Symlinks contribute their committed text.
    files = run(['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], cwd=ROOT, capture_output=True).stdout.split('\0')
    with tempfile.TemporaryDirectory(prefix='kyubi-secret-scan-') as temp:
        for name in set(files) - {''}:
            src = ROOT / name
            if src.is_file() or src.is_symlink():
                dest = Path(temp) / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                if src.is_symlink():
                    dest.write_text(os.readlink(src))
                else:
                    shutil.copyfile(src, dest)
        try:
            secret_scan(['dir', temp], 'working', plan.get('exceptions', []))
        except RuntimeError as error:
            failures.append(str(error))
    if failures:
        raise RuntimeError('; '.join(failures))
    print('CHECKED: dependency policy; complete local history; tracked and unignored working files')


def web_licences(lock, allowed, plan, installed=None):
    """Every package in the lockfile, shipped or tool, has an allowed licence or a dated decision."""
    dated = {name for exception in plan.get('exceptions', []) if exception.get('scope') == 'npm-licence'
             for name in exception.get('packages', [])}
    failures = []
    for path, entry in lock['packages'].items():
        if not path:
            continue
        name = path.rsplit('node_modules/', 1)[-1]
        licence = entry.get('license') or ''
        # npm omits the deprecated `licenses` array from its lockfile. Read that declared
        # metadata from the version npm ci verified, never guess a licence from a name.
        if not licence and installed is not None:
            package = (installed / path / 'package.json').resolve()
            if package.is_relative_to(installed.resolve()) and package.is_file():
                metadata = json.loads(package.read_text(encoding='utf-8'))
                legacy = metadata.get('licenses', [])
                if (metadata.get('name') == name and metadata.get('version') == entry.get('version')
                        and isinstance(legacy, list) and legacy
                        and all(isinstance(item, dict) and isinstance(item.get('type'), str) for item in legacy)):
                    # Require every listed licence to be allowed when the old array did
                    # not say whether they were alternatives. Unknown still fails closed.
                    licence = ' AND '.join(item['type'] for item in legacy)
        words = [w for w in re.split(r'[()\s]+', licence) if w and w not in ('OR', 'AND', 'WITH')]
        either = ' OR ' in licence and ' AND ' not in licence
        ok = bool(words) and (any(w in allowed for w in words) if either else all(w in allowed for w in words))
        if not ok and name not in dated:
            failures.append(f'{name}@{entry.get("version")}: {licence or "no licence declared"}')
    return failures


def web_advisories(report, plan):
    """An advisory in any package needs a dated owner decision naming it; none is assumed."""
    decided = {e['name'] for e in plan.get('exceptions', []) if e.get('scope') == 'npm-advisory'}
    failures = []
    for name, finding in report.get('vulnerabilities', {}).items():
        for via in finding.get('via', []):
            if isinstance(via, dict):
                advisory = via.get('url', '').rsplit('/', 1)[-1] or str(via.get('source'))
                if advisory not in decided:
                    failures.append(f'{name} {via.get("range", "")}: {advisory} {via.get("title", "")}'.strip())
    return sorted(set(failures))


def web(plan):
    """The web screens: pinned install, type check, lint, build, component tests, built-file
    check, licences and advisories, the same way the Rust side is checked."""
    folder = ROOT / 'web'
    env = dict(os.environ)
    npm = 'npm.cmd' if os.name == 'nt' else 'npm'
    run([npm, 'ci', '--no-audit', '--no-fund'], cwd=folder, env=env)
    for script in ('typecheck', 'lint', 'build', 'test'):
        run([npm, 'run', script], cwd=folder, env=env)
    allowed = set(tomllib.loads((ROOT / 'deny.toml').read_text())['licenses']['allow'])
    allowed |= {entry['licence'] for entry in tomllib.loads((folder / 'licences.toml').read_text())['allow']}
    failures = web_licences(json.loads((folder / 'package-lock.json').read_text()), allowed, plan, folder)
    audit = subprocess.run([npm, 'audit', '--json'], cwd=folder, env=env, text=True, capture_output=True)
    failures += web_advisories(json.loads(audit.stdout or '{}'), plan)
    shipped = subprocess.run([npm, 'audit', '--omit=dev', '--json'], cwd=folder, env=env, text=True, capture_output=True)
    if json.loads(shipped.stdout or '{}').get('metadata', {}).get('vulnerabilities', {}).get('total', 1):
        failures.append('a package shipped in the web app has a known advisory')
    if failures:
        raise RuntimeError('web dependency policy: ' + '; '.join(failures))
    run([sys.executable, str(ROOT / 'tools/first-slice/check_web.py')], cwd=ROOT, env=env)
    print('CHECKED: web type check, lint, build, tests, licences, advisories and browser design checks')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('check', choices=['tests', 'security', 'web'])
    parser.add_argument('suite', nargs='?', default='local')
    args = parser.parse_args()
    try:
        plan = tomllib.loads(PLANS.read_text())
        check_expiry(plan)
        if args.check == "tests":
            tests(plan, args.suite)
        elif args.check == "web":
            web(plan)
        else:
            security(plan)
    except (RuntimeError, OSError, KeyError, ValueError, subprocess.TimeoutExpired) as error:
        print(f'CHECK FAILED: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
