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
        def value(row,path):
            for key in path.strip('/').split('/'):row=row[key]
            return row
        def clock(row):
            result=value(row,q.get('time_path',['/readable/time'])[0])
            if isinstance(result,str):
                from datetime import datetime,timezone
                return int(datetime.fromisoformat(result).replace(tzinfo=timezone.utc).timestamp()*1000)
            return result
        rows=[row for row in store.readings.values() if value(row,q.get('point_path',['/readable/point'])[0])==q['point'][0] and clock(row) is not None and int(q['start'][0])<=clock(row)<=int(q['end'][0])]
        await HTTP['reply'](writer,200,json.dumps(rows).encode())
        return
    if method != 'POST'  or target != '/events' or headers.get('authorization') != 'Bearer '+os.environ.get('KYUBI_FIXTURE_TOKEN', 'fixture-secret'):
        await HTTP['reply'](writer, 401)
        return
    value = json.loads(body)
    key = headers.get('idempotency-key', '')
    log, position = key.split(':')
    # The body is the write profile's; the sealed record travels in the audit headers.
    if int(position) != value['position'] or headers.get('kyubi-position') != position:
        raise ValueError('key mismatch')
    await store.commit({(log, int(position)): headers.get('kyubi-hash', '')})
    fresh=(log,int(position)) not in store.readings
    prior=store.readings.setdefault((log,int(position)), value)
    if fresh:
        with store.path.with_suffix('.documents.jsonl').open('a',encoding='utf-8') as out:out.write(json.dumps(value)+'\n')
    if prior != value: raise ValueError('readable replay differs')
    await HTTP['reply'](writer, 204)


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](HTTP['keep_alive'](handle), __file__))
