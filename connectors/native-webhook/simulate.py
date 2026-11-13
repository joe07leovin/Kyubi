"""Idempotent webhook receiver; a receipt is fsynced before the final 204."""
import asyncio
import os
import json
from pathlib import Path
import runpy

COMMON = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'crates/kyubi-sql-sink/tests/simulator.py'))
HTTP = runpy.run_path(str(Path(__file__).with_name('simulator_http.py')))


async def handle(reader, writer, store, version, limit):
    method, target, headers, body = await HTTP['request'](reader, limit)
    if store.control and store.control.exists() and store.control.read_text().strip() in ('reject', 'redirect'):
        await HTTP['reply'](writer, 503 if store.control.read_text().strip() == 'reject' else 307)
        return
    if method == 'GET' and target.startswith('/readings?'):
        from urllib.parse import urlsplit,parse_qs
        q=parse_qs(urlsplit(target).query)
        rows=[row for row in store.readings.values() if row['readable']['point']==q['point'][0] and int(q['start'][0]) <= (row['readable']['source_time_ms'] or row['readable']['observed_time_ms']) <= int(q['end'][0])]
        await HTTP['reply'](writer,200,json.dumps(rows).encode())
        return
    if method != 'POST'  or target != '/events' or headers.get('authorization') != 'Bearer '+os.environ.get('KYUBI_FIXTURE_TOKEN', 'fixture-secret'):
        await HTTP['reply'](writer, 401)
        return
    value = json.loads(body)
    key = headers.get('idempotency-key', '')
    log, position = key.split(':')
    if int(position) != value['sequence']:
        raise ValueError('key mismatch')
    await store.commit({(log, int(position)): value['evidence']})
    prior=store.readings.setdefault((log,int(position)), value)
    if prior != value: raise ValueError('readable replay differs')
    await HTTP['reply'](writer, 204)


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
