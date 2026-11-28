"""Architecture ratchets. Read-only, standard-library-only Rust source lint; not a compiler.

The existing Rust architecture suite calls each rule. --inventory emits leads for review;
it never accepts them or rewrites the exception file. Comments and explicitly test-only
items are omitted with balanced Rust tokens, not by truncating a file at its first test.
"""
from __future__ import annotations
import argparse
import collections
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
ROOT = Path(__file__).resolve().parents[1]
POLICY = 'crates/kyubi-connectors/tests/coupling.toml'
RAW = re.compile('(?:b|c)?r(#+)?"')
STRING = re.compile('(?:b|c)?"')
CHAR = re.compile("(?:b)?'(?:\\\\(?:u\\{[0-9a-fA-F_]+\\}|x[0-9a-fA-F]{2}|.)|[^'\\\\])'")
IDENT = re.compile('(?:r#)?[^\\W\\d]\\w*')

@dataclass(frozen=True)
class Token:
    kind: str
    value: str
    line: int

    @property
    def symbol(self):
        return self.value if self.kind == 'punct' else None

def string_value(text):
    """Decode Rust string escapes as inert text, including escaped newlines; never evaluate source expressions."""
    text = re.sub('\\\\\\r?\\n\\s*', '', text)
    text = re.sub('\\\\u\\{([0-9a-fA-F_]+)\\}', lambda m: '\\U' + f"{int(m[1].replace('_', ''), 16):08x}", text)
    return bytes(text, 'utf-8').decode('unicode_escape') if text.isascii() else re.sub('\\\\(?:U[0-9a-fA-F]{8}|x[0-9a-fA-F]{2}|[nrt0\\\\\\"\'])', lambda m: bytes(m[0], 'ascii').decode('unicode_escape'), text)

def tokens(text):
    """Lex comments, raw/escaped strings, characters and punctuation without executing input."""
    out = []
    i, line = (0, 1)
    while i < len(text):
        start = i
        if text[i].isspace():
            i += 1
        elif text.startswith('//', i):
            end = text.find('\n', i)
            i = len(text) if end < 0 else end
        elif text.startswith('/*', i):
            depth = 1
            i += 2
            while depth and i < len(text):
                if text.startswith('/*', i):
                    depth += 1
                    i += 2
                elif text.startswith('*/', i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            if depth:
                raise ValueError('unterminated Rust comment')
        else:
            raw = RAW.match(text, i)
            ordinary = STRING.match(text, i)
            char = CHAR.match(text, i)
            ident = IDENT.match(text, i)
            if raw:
                close = '"' + (raw[1] or '')
                at = text.find(close, raw.end())
                if at < 0:
                    raise ValueError('unterminated Rust raw string')
                out.append(Token('string', text[raw.end():at], line))
                i = at + len(close)
            elif ordinary:
                at = ordinary.end()
                begin = at
                while at < len(text):
                    if text[at] == '\\':
                        at += 2
                    elif text[at] == '"':
                        break
                    else:
                        at += 1
                if at >= len(text):
                    raise ValueError('unterminated Rust string')
                out.append(Token('string', string_value(text[begin:at]), line))
                i = at + 1
            elif char:
                i = char.end()
            elif ident:
                out.append(Token('ident', ident[0].removeprefix('r#'), line))
                i = ident.end()
            else:
                out.append(Token('punct', text[i], line))
                i += 1
        line += text.count('\n', start, i)
    return out

def pairs(ts):
    """Index balanced syntactic delimiters; literal bracket text is never syntax."""
    stack, result = ([], {})
    for i, token in enumerate(ts):
        if token.kind != 'punct':
            continue
        if token.value in '([{':
            stack.append(i)
        elif token.value in ')]}':
            if not stack:
                raise ValueError('unbalanced Rust tokens')
            at = stack.pop()
            if '([{'.index(ts[at].value) != ')]}'.index(token.value):
                raise ValueError('mismatched Rust tokens')
            result[at] = i
            result[i] = at
    if stack:
        raise ValueError('unbalanced Rust tokens')
    return result

def cfg_value(ts):
    """Three-valued cfg: only demonstrably test-only items are removed."""
    values = [t.value for t in ts]
    if values == ['test'] or values == ['feature', '=', 'test-support']:
        return False
    if len(ts) > 2 and ts[0].kind == 'ident' and (ts[1].symbol == '(') and (ts[-1].symbol == ')'):
        args = []
        begin = 2
        ps = pairs(ts)
        at = begin
        while at < len(ts) - 1:
            if ts[at].symbol == ',':
                args.append(cfg_value(ts[begin:at]))
                begin = at + 1
            at = ps[at] + 1 if ts[at].symbol in ('(', '[', '{') else at + 1
        if begin < len(ts) - 1:
            args.append(cfg_value(ts[begin:-1]))
        if ts[0].value == 'any':
            return True if True in args else None if None in args else False
        if ts[0].value == 'all':
            return False if False in args else None if None in args else True
        if ts[0].value == 'not' and len(args) == 1:
            return None if args[0] is None else not args[0]
    return None

def production_tokens(text):
    ts = tokens(text)
    ps = pairs(ts)
    omitted = set()
    for i, token in enumerate(ts[:-1]):
        if token.symbol != '#' or ts[i + 1].symbol != '[':
            continue
        end = ps[i + 1]
        attr = [t.value for t in ts[i + 2:end]]
        test_macro = attr == ['test'] or (len(attr) >= 3 and attr[-1] == 'test' and ('::' == ''.join(attr[-3:-1])))
        test_cfg = len(attr) >= 3 and attr[0] == 'cfg' and (cfg_value(ts[i + 4:end - 1]) is False)
        if not test_macro and (not test_cfg):
            continue
        at = end + 1
        while at < len(ts) and ts[at].symbol == '#' and (at + 1 < len(ts)) and (ts[at + 1].symbol == '['):
            at = ps[at + 1] + 1
        if at < len(ts) and ts[at].value == 'pub':
            at += 1
            if at < len(ts) and ts[at].symbol == '(':
                at = ps[at] + 1
        field = at + 1 < len(ts) and ts[at].kind == 'ident' and (ts[at + 1].symbol in (':', ',', '}'))
        angles = 0
        while at < len(ts):
            value = ts[at].symbol
            if field and value == '<':
                angles += 1
            elif field and value == '>' and angles:
                angles -= 1
            elif field and value == ',' and (not angles):
                omitted.update(range(i, at + 1))
                break
            elif field and value == '}':
                omitted.update(range(i, at))
                break
            elif value == ';' or (value == '{' and (not field)):
                stop = ps[at] + 1 if value == '{' else at + 1
                omitted.update(range(i, stop))
                break
            elif value in ('(', '[', '{'):
                at = ps[at]
            at += 1
    for i, token in enumerate(ts[:-1]):
        if token.symbol == '#' and ts[i + 1].symbol == '[' and (i + 2 < len(ts)) and (ts[i + 2].value == 'doc'):
            omitted.update(range(i, ps[i + 1] + 1))
    return [t for i, t in enumerate(ts) if i not in omitted]

def owners(ts):
    """Attach each occurrence to its containing function body or module declaration."""
    result = ['<module>'] * len(ts)
    ps = pairs(ts)
    for i, token in enumerate(ts[:-1]):
        if token.kind != 'ident' or token.value != 'fn' or ts[i + 1].kind != 'ident':
            continue
        at = i + 2
        while at < len(ts):
            if ts[at].symbol == ';':
                break
            if ts[at].symbol == '{':
                end = ps[at]
                result[at:end + 1] = [ts[i + 1].value] * (end - at + 1)
                break
            if ts[at].symbol in ('(', '['):
                at = ps[at] + 1
            else:
                at += 1
    return result

def production_files(manifest):
    """Follow declared modules so test-support descendants are not production by filename."""
    # Anchor source paths and containment checks to the same canonical workspace.
    # Temporary roots may have platform aliases (for example /var -> /private/var).
    workspace_path = manifest.parents[2]
    workspace = workspace_path.resolve()
    manifest = workspace / manifest.relative_to(workspace_path)
    data = tomllib.loads(manifest.read_text(encoding='utf-8'))
    base = manifest.parent
    roots = {base / 'src/lib.rs', base / 'src/main.rs'}
    roots.update((base / 'src/bin').glob('*.rs'))
    roots.update((base / 'src/bin').glob('*/main.rs'))
    if data.get('lib', {}).get('path'):
        roots.add(base / data['lib']['path'])
    for target in data.get('bin', []):
        if 'test-support' not in target.get('required-features', []) and target.get('path'):
            roots.add(base / target['path'])
    found = {}

    def safe(path):
        lexical = Path(os.path.abspath(path))
        if not lexical.is_relative_to(workspace):
            raise ValueError('source module escapes the workspace')
        resolved = lexical.resolve()
        if not resolved.is_relative_to(workspace):
            raise ValueError('source module symlink escapes the workspace')
        return resolved

    def read(path, module_base=None):
        path = safe(path)
        if path in found:
            return
        text = path.read_text(encoding='utf-8')
        ts = production_tokens(text)
        found[path] = ts
        directory = module_base if module_base is not None else path.parent / path.stem

        def modules(part, directory, attribute_directory):
            ps = pairs(part)
            at = 0
            override = None
            while at < len(part):
                t = part[at]
                if t.symbol == '#' and at + 1 < len(part) and (part[at + 1].symbol == '['):
                    end = ps[at + 1]
                    attr = part[at + 2:end]
                    if len(attr) == 3 and attr[0].value == 'path' and (attr[2].kind == 'string'):
                        override = attr[2].value
                    at = end + 1
                    continue
                if t.kind == 'ident' and t.value == 'macro_rules':
                    while at < len(part) and part[at].symbol not in ('{', '(', '['):
                        at += 1
                    if at < len(part):
                        at = ps[at] + 1
                    continue
                if t.kind == 'ident' and t.value == 'mod' and (at + 2 < len(part)) and (part[at + 1].kind == 'ident'):
                    name = part[at + 1].value
                    tail = part[at + 2]
                    if tail.symbol == ';':
                        paths = [attribute_directory / override] if override else [directory / (name + '.rs'), directory / name / 'mod.rs']
                        selected = [safe(p) for p in paths if safe(p).is_file()]
                        if len(selected) != 1:
                            raise ValueError(f'{path}: module {name} has no unique source file')
                        child = selected[0]
                        child_base = child.parent if child.name == 'mod.rs' else child.parent / child.stem
                        read(child, child_base)
                        at += 3
                        override = None
                        continue
                    if tail.symbol == '{':
                        end = ps[at + 2]
                        modules(part[at + 3:end], directory / name, directory / name)
                        at = end + 1
                        override = None
                        continue
                if t.symbol in ('(', '[', '{'):
                    end = ps[at]
                    modules(part[at + 1:end], directory, attribute_directory)
                    at = end + 1
                else:
                    at += 1
        modules(ts, directory, path.parent)
    for path in sorted(roots):
        if path.is_file():
            read(path, path.parent)
    return sorted(found.items())

def words(value):
    value = re.sub('([a-z0-9])([A-Z])', '\\1 \\2', value)
    value = re.sub('([A-Z])([A-Z][a-z])', '\\1 \\2', value)
    return [w.lower() for w in re.findall('[^\\W_]+', value)]

def catalogue(root, policy):
    """Discover identities from installed cards, seed provenance and format/schema profile data."""
    found = {}
    ignored = set(policy['mechanisms'])

    def add(value, source, head=False):
        for prefix in policy['discovery']['package_prefixes']:
            value = value.removeprefix(prefix)
        for suffix in policy['discovery']['package_suffixes']:
            value = value.removesuffix(suffix)
        pieces = [w.lower() for w in re.findall('[^\\W_]+', value)]
        if not pieces:
            return
        candidates = [pieces] + [[w] for w in pieces] if head else [pieces]
        for parts in candidates:
            if all((w in ignored or w.isdecimal() for w in parts)):
                continue
            if len(parts) == 1 and parts[0] in ignored:
                continue
            found.setdefault(''.join(parts), set()).add(source)
    for glob in policy['discovery']['package_cards']:
        for path in sorted(root.glob(glob)):
            data = tomllib.loads(path.read_text(encoding='utf-8'))
            source = path.relative_to(root).as_posix()
            add(data['title'], source, True)
            for package in data.get('packages', []):
                raw = ''.join(re.findall('[^\\W_]+', package['id'].lower()))
                found.setdefault(raw, set()).add(source)
                add(package['id'], source)
            if data.get('edge_schema'):
                add(data['edge_schema'].split('-')[0], source)
    for path in policy['discovery']['seed_sources']:
        data = json.loads((root / path).read_text(encoding='utf-8'))
        for name, source in data.items():
            if isinstance(source, dict) and 'licence' in source:
                add(name, path)
    for glob in policy['discovery']['format_packs']:
        for path in sorted(root.glob(glob)):
            data = tomllib.loads(path.read_text(encoding='utf-8'))
            source = path.relative_to(root).as_posix()
            add(data['name'], source)
            add(data['name'].split('-')[0], source)
    for name in policy['discovery']['format_profiles']:
        data = tomllib.loads((root / name).read_text(encoding='utf-8'))
        for entries in data.values():
            if isinstance(entries, list):
                for profile in entries:
                    if isinstance(profile, dict) and isinstance(profile.get('name'), str):
                        add(profile['name'], name)
                        add(profile['name'].split('-')[0], name)
    for glob in policy['discovery']['schema_packs']:
        for path in sorted(root.glob(glob)):
            data = tomllib.loads(path.read_text(encoding='utf-8'))
            if isinstance(data.get('id'), str):
                add(data['id'], path.relative_to(root).as_posix())
    if not found:
        raise ValueError('no package/source names discovered')
    return found

def subjects(ts, fields):
    """Read only the receiver suffix; a comparison may sit inside an open outer group."""
    named = lambda name: any((name == field or name.endswith('_' + field) for field in fields))
    while ts:
        if ts[-1].kind == 'ident':
            return named(ts[-1].value)
        if ts[-1].symbol != ')':
            return False
        depth = 0
        begin = None
        for at in range(len(ts) - 1, -1, -1):
            if ts[at].kind != 'punct':
                continue
            if ts[at].symbol == ')':
                depth += 1
            elif ts[at].symbol == '(':
                depth -= 1
                if depth == 0:
                    begin = at
                    break
        if begin is None:
            return False
        if begin == 0:
            ts = ts[1:-1]
        elif begin == len(ts) - 2 and ts[begin - 1].kind == 'ident':
            if named(ts[begin - 1].value):
                return True
            ts = ts[:begin - 2] if begin >= 2 and ts[begin - 2].symbol == '.' else []
        else:
            return False
    return False

def literal(ts):
    if len(ts) == 1 and ts[0].kind == 'string':
        return ts[0]
    if len(ts) == 4 and ts[0].value == 'Some' and (ts[1].symbol == '(') and (ts[-1].symbol == ')'):
        return literal(ts[2:-1])
    return None

def kind_hits(ts, fields, methods):
    """Find direct discriminator equalities, pattern matches and equality method calls."""
    ps = pairs(ts)
    out = []

    def record(subject, pattern, at):
        if subjects(subject, fields):
            pattern = pattern[:next((i for i, t in enumerate(pattern) if t.kind == 'ident' and t.value == 'if'), len(pattern))]
            for token in pattern:
                if token.kind == 'string' and any((c.isalpha() for c in token.value)):
                    out.append((at, token.value))
    for i, token in enumerate(ts):
        if token.symbol in ('=', '!') and i + 1 < len(ts) and (ts[i + 1].symbol == '='):
            left = i - 1
            while left >= 0:
                if ts[left].symbol in (')', ']'):
                    left = ps[left] - 1
                elif ts[left].symbol in (';', '{', '}', '(', '[', ',', '&', '|', '='):
                    break
                else:
                    left -= 1
            right = i + 2
            while right < len(ts):
                if ts[right].symbol in ('(', '['):
                    right = ps[right] + 1
                elif ts[right].symbol in (';', '{', '}', ')', ']', ',', '&', '|'):
                    break
                else:
                    right += 1
            a, b = (ts[left + 1:i], ts[i + 2:right])
            av, bv = (literal(a), literal(b))
            if bv:
                record(a, [bv], i)
            if av:
                record(b, [av], i)
        if token.kind == 'ident' and token.value == 'matches' and (i + 2 < len(ts)) and (ts[i + 1].symbol == '!') and (ts[i + 2].symbol == '('):
            end = ps[i + 2]
            at = i + 3
            while at < end:
                if ts[at].symbol == ',':
                    record(ts[i + 3:at], ts[at + 1:end], i)
                    break
                at = ps[at] + 1 if ts[at].symbol in ('(', '[', '{') else at + 1
        if token.kind == 'ident' and token.value == 'match':
            at = i + 1
            while at < len(ts) and ts[at].symbol not in ('{', ';'):
                at = ps[at] + 1 if ts[at].symbol in ('(', '[') else at + 1
            if at < len(ts) and ts[at].symbol == '{' and subjects(ts[i + 1:at], fields):
                end = ps[at]
                begin = at + 1
                cursor = begin
                while cursor < end:
                    if ts[cursor].symbol == '=' and cursor + 1 < end and (ts[cursor + 1].symbol == '>'):
                        record(ts[i + 1:at], ts[begin:cursor], i)
                        cursor += 2
                        while cursor < end and ts[cursor].symbol != ',':
                            cursor = ps[cursor] + 1 if ts[cursor].symbol in ('(', '[', '{') else cursor + 1
                        begin = cursor + 1
                    cursor += 1
        if token.kind == 'ident' and token.value in methods and (i >= 2) and (ts[i - 1].symbol == '.') and (i + 1 < len(ts)) and (ts[i + 1].symbol == '('):
            start = i - 2
            while start >= 0 and ts[start].symbol not in (';', '{', '}', ',', '&', '|', '='):
                start = ps[start] - 1 if ts[start].symbol in (')', ']') else start - 1
            end = ps[i + 1]
            record(ts[start + 1:i - 1], ts[i + 2:end], i)
    return out

def scan(root, policy, rule):
    """Scan the declared production modules of each workspace crate without compiling."""
    root = root.resolve()
    names = catalogue(root, policy) if rule == 'vocabulary' else {}
    max_name = max(map(len, names), default=0)
    counts = collections.Counter()
    locations = {}
    for manifest in sorted((root / 'crates').glob('*/Cargo.toml')):
        data = tomllib.loads(manifest.read_text(encoding='utf-8'))
        meta = data['package'].get('metadata', {}).get('kyubi', {})
        if 'package' in meta and type(meta['package']) is not bool:
            raise ValueError(f'{manifest}: package metadata must be boolean')
        if 'family' in meta and (not isinstance(meta['family'], str) or not meta['family']):
            raise ValueError(f'{manifest}: protocol family metadata must be a nonempty string')
        generic = meta.get('package') is not True and not isinstance(meta.get('family'), str)
        if rule == 'vocabulary' and (not generic):
            continue
        for path, ts in production_files(manifest):
            owner = owners(ts)
            hits = []
            if rule == 'kinds':
                hits = kind_hits(ts, set(policy['discovery']['discriminators']), set(policy['discovery']['comparison_methods']))
            else:
                for i, t in enumerate(ts):
                    if t.kind not in ('ident', 'string'):
                        continue
                    parts = words(t.value)
                    matched = set()
                    for begin in range(len(parts)):
                        joined = ''
                        for part in parts[begin:]:
                            joined += part
                            if len(joined) > max_name:
                                break
                            if joined in names:
                                matched.add(joined)
                    own = ''.join(words(data['package']['name'].removeprefix('kyubi-')))
                    for name in matched:
                        if name != own:
                            hits.append((i, name + ':' + t.kind + ':' + t.value))
            for at, value in hits:
                key = (path.relative_to(root).as_posix(), owner[at], value)
                counts[key] += 1
                locations[key] = ts[at].line
    return [{'path': p, 'owner': o, 'value': v, 'count': n, 'line': locations[p, o, v]} for (p, o, v), n in sorted(counts.items())]

def key(entry):
    return (entry['path'], entry['owner'], entry['value'])

def violations(actual, entries):
    """Return new places or increased occurrence counts, validating every existing exception."""
    allowed = {key(e): e for e in entries}
    if len(allowed) != len(entries):
        raise ValueError('duplicate coupling exception')
    for e in entries:
        if not e.get('reason', '').strip() or type(e.get('count')) is not int or e['count'] <= 0:
            raise ValueError('each exception needs a positive count and verified reason')
    unexpected = [e for e in actual if e['count'] > allowed.get(key(e), {}).get('count', 0)]
    return unexpected

def stale_exceptions(actual, entries):
    """Force an exception to shrink when the corresponding code no longer needs it."""
    observed = {key(e): e['count'] for e in actual}
    return [e for e in entries if observed.get(key(e), 0) < e['count']]

def policy_history(root, path):
    """Read full, committed semantic history for one guard artifact; never hide shallow gaps."""
    shallow = subprocess.run(['git', 'rev-parse', '--is-shallow-repository'], cwd=root, capture_output=True, text=True, check=True).stdout.strip()
    if shallow != 'false':
        raise ValueError('the exception ratchet needs full policy history; fetch history before checking a shallow repository')
    revs = subprocess.run(['git', 'log', '--format=%H', '--', path], cwd=root, capture_output=True, text=True, check=True).stdout.splitlines()
    history = []
    for rev in revs:
        old = subprocess.run(['git', 'show', f'{rev}:{path}'], cwd=root, capture_output=True, check=True).stdout
        history.append(tomllib.loads(old.decode('utf-8')))
    return history


def prior_policy(root):
    """Find the previous distinct policy, including after a policy edit was committed."""
    history = policy_history(root, POLICY)
    current = tomllib.loads((root / POLICY).read_text(encoding='utf-8'))
    for previous in history:
        if previous != current:
            return previous
    return None


def reviewed_moves(root):
    """Read the initial reviewed relocation receipt; later edits or deletion refuse."""
    path = Path(POLICY).with_name('coupling-moves.toml').as_posix()
    history = list(policy_history(root, path))
    if not (root / path).is_file():
        if history:
            raise ValueError('reviewed relocation receipt was removed')
        return []
    receipt = tomllib.loads((root / path).read_text(encoding='utf-8'))
    if any(old != receipt for old in history):
        raise ValueError('reviewed relocation receipt is immutable after its introduction')
    if set(receipt) != {'moves'} or not isinstance(receipt['moves'], list):
        raise ValueError('reviewed relocation receipt must contain exact moves')
    sources, destinations = set(), set()
    for move in receipt['moves']:
        if not isinstance(move, dict) or set(move) != {'rule', 'path', 'from_owner', 'to_owner', 'value', 'count', 'reason', 'decision'}:
            raise ValueError('reviewed relocation has an invalid shape')
        for name in ('rule', 'path', 'from_owner', 'to_owner', 'value', 'reason', 'decision'):
            if not isinstance(move.get(name), str) or not move[name].strip():
                raise ValueError('every reviewed move needs exact names and a decision')
        if move['rule'] not in ('vocabulary', 'kinds') or move['from_owner'] == move['to_owner']:
            raise ValueError('invalid reviewed relocation')
        if type(move.get('count')) is not int or move['count'] <= 0:
            raise ValueError('reviewed relocation needs a positive occurrence budget')
        source = (move['rule'], move['path'], move['from_owner'], move['value'])
        destination = (move['rule'], move['path'], move['to_owner'], move['value'])
        if source in sources or destination in destinations:
            raise ValueError('ambiguous reviewed relocation')
        sources.add(source)
        destinations.add(destination)
    return receipt['moves']


def ratchet(policy, previous, moves=()):
    """Shrink budgets only; an immutable reviewed receipt can relocate an existing budget."""
    if previous is None:
        return
    if policy['discovery'] != previous['discovery'] or policy['mechanisms'] != previous['mechanisms']:
        raise ValueError('discovery/neutral-mechanism policy cannot change silently with a coupling exception')
    for rule in ('vocabulary', 'kinds'):
        entries = [dict(e) for e in previous.get(rule, [])]
        for entry in entries:
            for move in moves:
                if move['rule'] == rule and key(entry) == (move['path'], move['from_owner'], move['value']):
                    if entry['count'] > move['count']:
                        raise ValueError('reviewed relocation occurrence budget exceeded')
                    entry['owner'] = move['to_owner']
                    break
        if violations(policy.get(rule, []), entries):
            raise ValueError(f'{rule} exception list grew; only removal/count reductions are allowed')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('rule', choices=('vocabulary', 'kinds'))
    parser.add_argument('--inventory', action='store_true')
    parser.add_argument('--root', type=Path, default=ROOT)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    try:
        policy = tomllib.loads((root / POLICY).read_text(encoding='utf-8'))
        actual = scan(root, policy, args.rule)
        if args.inventory:
            print(json.dumps(actual, indent=2))
            return 0
        ratchet(policy, prior_policy(root), reviewed_moves(root))
        entries = policy.get(args.rule, [])
        unknown = violations(actual, entries)
        stale = stale_exceptions(actual, entries)
        if unknown or stale:
            print(json.dumps({'new_or_increased': unknown, 'remove_or_reduce': stale}, indent=2), file=sys.stderr)
            return 1
        print(f"COUPLING {args.rule} PASS: {sum((e['count'] for e in actual))} existing occurrences, {len(actual)} verified places")
        return 0
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        print(f'COUPLING REFUSED: {error}', file=sys.stderr)
        return 2
if __name__ == '__main__':
    raise SystemExit(main())
