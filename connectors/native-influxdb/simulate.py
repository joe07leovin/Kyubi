"""InfluxDB v2 line-protocol loopback fixture: a point is its measurement, tags and time, so a
replayed record lands on the same point. Each line is one sealed record, told apart by its audit
tags (log genesis and position); its receipt is the sealed record's hash (`kyubi-hash`)."""
import asyncio
import os
from pathlib import Path
import re
import runpy
import tomllib
from urllib.parse import urlsplit, parse_qs

ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT / 'crates/kyubi-sql-sink/tests/simulator.py'))
HTTP = runpy.run_path(str(ROOT / 'connectors/native-webhook/simulator_http.py'))
# The measurements the write profile names (its tables), the only ones a line may write.
TABLES = set(tomllib.loads((ROOT / 'context/formats/influx-row.toml').read_text(encoding='utf-8'))['tables'].values())
# The measurement ends at its first unescaped comma; the audit tags end the tag set (an escaped
# comma or space inside a hostile value never starts or ends one); the hash is a quoted field.
MEASUREMENT = re.compile(r'((?:\\.|[^, \\])+),')
AUDIT = re.compile(r'(?<!\\),kyubi-log-genesis=(?P<log>[0-9a-f]+),kyubi-position=(?P<position>[0-9]+) ')
HASH = re.compile(r',kyubi-hash="(?P<hash>[0-9a-f]+)"')


def split_lines(body):
    """Lines of a body; a newline inside a quoted string field belongs to its line."""
    lines, line, quoted, escaped = [], [], False, False
    for ch in body:
        if escaped:
            line.append(ch)
            escaped = False
        elif ch == '\\':
            line.append(ch)
            escaped = True
        elif ch == '"':
            line.append(ch)
            quoted = not quoted
        elif ch == '\n' and not quoted:
            lines.append(''.join(line))
            line = []
        else:
            line.append(ch)
    if line:
        lines.append(''.join(line))
    return lines


async def handle(reader, writer, store, version, limit):
    method, target, headers, body = await HTTP['request'](reader, limit)
    if store.control and store.control.exists() and store.control.read_text().strip() in ('reject', 'redirect'):
        await HTTP['reply'](writer, 503 if store.control.read_text().strip() == 'reject' else 307)
        return
    url = urlsplit(target)
    if method != 'POST' or url.path != '/api/v2/write' or headers.get('authorization') != 'Token '+os.environ.get('KYUBI_FIXTURE_TOKEN', 'fixture-secret'):
        await HTTP['reply'](writer, 401)
        return
    if parse_qs(url.query) != dict(org=['kyubi'], bucket=['evidence'], precision=['ms']):
        await HTTP['reply'](writer, 400)
        return
    staged = {}
    for line in split_lines(body.decode()):
        measurement, audit, digest = MEASUREMENT.match(line), AUDIT.search(line), HASH.search(line)
        if not (measurement and audit and digest) or measurement.group(1) not in TABLES:
            await HTTP['reply'](writer, 400)
            return
        staged[(audit['log'], int(audit['position']))] = digest['hash']
    await store.commit(staged)
    await HTTP['reply'](writer, 204)


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](HTTP['keep_alive'](handle), __file__))
