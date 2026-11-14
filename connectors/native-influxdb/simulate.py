"""InfluxDB v2 line-protocol loopback fixture with stable-point upserts."""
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
    layout=tomllib.loads(Path(os.environ.get('KYUBI_FIXTURE_LAYOUT',ROOT/'crates/kyubi-sql-sink/layouts/default.toml')).read_text())
    tags=[c.get('influx_name',c['name']) for c in layout['column'] if c.get('tag')]
    spec=layout['influx']
    pattern=re.escape(spec['evidence_measurement'])+','+re.escape(tags[0])+r'=([a-f0-9]+),'+re.escape(tags[1])+r'=([0-9]+) '+re.escape(spec['evidence_field'])+r'="([a-f0-9]+)" -?[0-9]+\n'+re.escape(spec['measurement'])+r',.+ -?[0-9]+\n'
    match=re.match(pattern,body.decode())
    if not match:
        await HTTP['reply'](writer, 400)
        return
    extra=body.decode()[match.end():]
    permitted={t['document'] for t in layout.get('context',[])}
    if any(line.split(',',1)[0] not in permitted for line in extra.splitlines()):raise ValueError('unknown context measurement')
    if extra:
        with store.path.with_suffix('.context-lines.jsonl').open('a',encoding='utf-8') as out:
            import json
            for line in extra.splitlines():out.write(json.dumps(line)+'\n')
    log, position, evidence = match.groups()
    await store.commit({(log, int(position)): evidence})
    await HTTP['reply'](writer, 204)


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
