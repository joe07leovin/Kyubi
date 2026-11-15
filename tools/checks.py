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


def tests(plan, suite):
    selected = plan['suites'][suite]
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
                if command.get('filter'):
                    options.append(command['filter'])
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
        print(f'CHECKED: {counts["ok"]} tests run; {counts["ignored"]} ignored with reason; {counts["FAILED"]} failed')


def check_expiry(policy, today=None):
    today = today or datetime.date.today()
    for exception in policy.get('exceptions', []):
        if not exception.get('name') or not exception.get('reason'):
            raise RuntimeError('every exception needs a name and reason')
        added = datetime.date.fromisoformat(str(exception['added']))
        expires = datetime.date.fromisoformat(str(exception['expires']))
        if not added <= today <= expires:
            raise RuntimeError(f'exception outside its dates: {exception["name"]}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('check', choices=['tests'])
    parser.add_argument('suite', nargs='?', default='local')
    args = parser.parse_args()
    try:
        plan = tomllib.loads(PLANS.read_text())
        check_expiry(plan)
        tests(plan, args.suite)
    except (RuntimeError, OSError, KeyError, ValueError, subprocess.TimeoutExpired) as error:
        print(f'CHECK FAILED: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
