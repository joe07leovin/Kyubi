"""Reviewed ownership for non-Cargo inputs. Unknown behavior inputs refuse the gate."""
from __future__ import annotations

from dataclasses import dataclass, field
from fnmatch import fnmatchcase
import pathlib
import subprocess
import sys
import tomllib


class Unowned(ValueError):
    """An input or ownership declaration cannot be safely classified."""


@dataclass
class Selection:
    crates: set[str] = field(default_factory=set)
    checks: set[str] = field(default_factory=set)
    web: bool = False


def commands(check: dict, platform: str = sys.platform) -> list[list[str]]:
    """Common checks plus the declared platform implementation; never an empty success."""
    selected = check.get('commands', []) + check.get('platform_commands', {}).get(platform, [])
    if not selected:
        raise Unowned('no executable check declared for platform ' + platform)
    return selected


def policy(root: pathlib.Path) -> dict:
    with (root / '.github/affected.toml').open('rb') as stream:
        result = tomllib.load(stream)
    if result.get('version') != 1 or result.keys() - {'version', 'check', 'input'}:
        raise Unowned('unsupported affected ownership map version')
    if not isinstance(result.get('input'), list) or not result['input'] or not isinstance(result.get('check'), dict):
        raise Unowned('ownership map needs input rules and declared checks')
    def valid_commands(value):
        return isinstance(value, list) and all(
                isinstance(command, list) and command and
                all(isinstance(arg, str) and arg for arg in command)
                for command in value)
    for check in result['check'].values():
        if not isinstance(check, dict) or check.keys() - {'commands', 'platform_commands'}:
            raise Unowned('unknown check declaration field')
        per_platform = check.get('platform_commands', {})
        if (not valid_commands(check.get('commands', [])) or not isinstance(per_platform, dict)
                or not all(valid_commands(value) for value in per_platform.values())
                or not check.get('commands') and not any(per_platform.values())):
            raise Unowned('declared check has no executable command')
    for rule in result['input']:
        if not isinstance(rule, dict) or rule.keys() - {'paths', 'crates', 'checks', 'references', 'documentation'}:
            raise Unowned('unknown ownership declaration field')
        if any(not isinstance(rule.get(key, []), list) or
               any(not isinstance(value, str) or not value for value in rule.get(key, []))
               for key in ('paths', 'crates', 'checks')):
            raise Unowned('ownership paths, crates and checks must be lists of names')
        if any(key in rule and not isinstance(rule[key], bool) for key in ('references', 'documentation')):
            raise Unowned('ownership classification must be a boolean')
        if not rule.get('paths') or not (
                rule.get('crates') or rule.get('checks') or
                rule.get('references') is True or rule.get('documentation') is True):
            raise Unowned('ownership rule has no paths or coverage')
        if set(rule.get('checks', ())) - result['check'].keys():
            raise Unowned('ownership rule names an undeclared check')
    return result


def local_lock_owners(root: pathlib.Path, base: str, dirs: dict) -> set[str]:
    """A local dependency edge affects its owner, not every external lock entry.

    Only identical package identities and identical external package records qualify.
    New/removed packages or any external change conservatively select every crate.
    """
    old_text = subprocess.run(['git', 'show', f'{base}:Cargo.lock'], cwd=root,
                              check=True, capture_output=True, text=True,
                              encoding='utf-8').stdout
    before = tomllib.loads(old_text)
    after = tomllib.loads((root / 'Cargo.lock').read_text(encoding='utf-8'))
    def entries(lock):
        return {(p['name'], p['version'], p.get('source')): p for p in lock['package']}
    old, new = entries(before), entries(after)
    if before.get('version') != after.get('version') or old.keys() != new.keys():
        return set(dirs)
    owners = set()
    for identity, entry in new.items():
        previous = old[identity]
        if entry == previous:
            continue
        name, _, source = identity
        if source is not None or name not in dirs:
            return set(dirs)
        if {k: v for k, v in entry.items() if k != 'dependencies'} != {
                k: v for k, v in previous.items() if k != 'dependencies'}:
            return set(dirs)
        owners.add(name)
    return owners


def select(files: list[str], root: pathlib.Path, dirs: dict,
           rules: dict, lock_base: str = 'HEAD') -> Selection:
    selected = Selection()
    references = None
    for name in files:
        path = (root / name).resolve()
        parts = pathlib.PurePosixPath(name).parts
        if name in ('Cargo.toml', 'rust-toolchain.toml') or parts[:1] == ('.cargo',):
            selected.crates.update(dirs)
            continue
        if name == 'Cargo.lock':
            selected.crates.update(local_lock_owners(root, lock_base, dirs))
            continue
        if parts[:1] == ('web',):
            selected.web = True
            continue
        owners = [crate for crate, folder in dirs.items()
                  if folder == path or folder in path.parents]
        if owners:
            selected.crates.add(max(owners, key=lambda crate: len(dirs[crate].parts)))
            continue
        matched = False
        covered = False
        for rule in rules['input']:
            # A root-only pattern such as *.md must not classify an unknown runtime
            # directory's embedded prompt as documentation. fnmatch itself crosses '/'.
            if not any(('/' in pattern or '/' not in name) and fnmatchcase(name, pattern)
                       for pattern in rule['paths']):
                continue
            matched = True
            declared = set(rule.get('crates', ()))
            if declared - dirs.keys():
                raise Unowned('ownership map names unknown crates: ' + ', '.join(sorted(declared - dirs.keys())))
            selected.crates.update(declared)
            selected.checks.update(rule.get('checks', ()))
            covered |= bool(declared or rule.get('checks') or rule.get('documentation'))
            if rule.get('references'):
                if references is None:
                    references = {crate: '\n'.join(file.read_text(encoding='utf-8', errors='strict')
                                  for file in folder.rglob('*.rs'))
                                  for crate, folder in dirs.items()}
                # Literal include paths can be relative to any module. The basename is
                # conservative when unrelated files share it; every matching owner is kept.
                needle = ('/'.join(parts[:2]) if parts[:1] == ('connectors',)
                          else pathlib.PurePosixPath(name).name)
                found = {crate for crate, text in references.items() if needle in text}
                covered |= bool(found)
                selected.crates.update(found)
        if not matched:
            raise Unowned('unowned input: ' + name + '; add its owner/check to .github/affected.toml')
        if not covered:
            raise Unowned('no reader declared for ' + name)
    return selected
