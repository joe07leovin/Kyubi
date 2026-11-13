"""InfluxDB v2 line-protocol loopback fixture with stable-point upserts."""
import asyncio
import os
from pathlib import Path
import re
import runpy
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
    match = re.fullmatch(rb'kyubi_evidence,log=([a-f0-9]+),position=([0-9]+) evidence="([a-f0-9]+)" -?[0-9]+\nkyubi_readings,log=[a-f0-9]+,position=[0-9]+ .+ -?[0-9]+\n', body)
    if not match:
        await HTTP['reply'](writer, 400)
        return
    log, position, evidence = (v.decode() for v in match.groups())
    await store.commit({(log, int(position)): evidence})
    await HTTP['reply'](writer, 204)


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
