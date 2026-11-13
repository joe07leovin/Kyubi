"""Minimal PostgreSQL v3 simple-query loopback simulator; never a production server."""
import asyncio
from pathlib import Path
import runpy
import struct

COMMON = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'crates/kyubi-sql-sink/tests/simulator.py'))


def message(kind, payload):
    return kind + struct.pack('!I', len(payload)+4) + payload


def result(value):
    rows = value if isinstance(value, list) else [(value,)]
    count = len(rows[0]) if rows else 3
    fields = b''.join((b'evidence'+str(i).encode()+b'\0'+struct.pack('!IhIhih', 0, 0, 25, -1, -1, 0)) for i in range(count))
    out = message(b'T', struct.pack('!h', count)+fields)
    for row in rows:
        payload = struct.pack('!h', count)
        for field in row:
            payload += struct.pack('!i', -1) if field is None else struct.pack('!I', len(field.encode()))+field.encode()
        out += message(b'D', payload)
    return out


async def handle(reader, writer, store, version, limit):
    size = struct.unpack('!I', await reader.readexactly(4))[0]
    if size > limit or size < 8:
        return
    await reader.readexactly(size-4)
    # Trust authentication exists only inside this explicit synthetic fixture.
    writer.write(message(b'R', struct.pack('!I', 0)) + message(b'S', b'server_version\0'+version.encode()+b'\0') + message(b'S', b'client_encoding\0UTF8\0') + message(b'K', struct.pack('!II', 1, 1)) + message(b'Z', b'I'))
    await writer.drain()
    staged = {}
    while True:
        kind = await reader.readexactly(1)
        size = struct.unpack('!I', await reader.readexactly(4))[0]
        if size > limit or size < 4:
            return
        payload = await reader.readexactly(size-4)
        if kind == b'X':
            return
        if kind != b'Q':
            raise ValueError('simple queries only')
        query = payload.rstrip(b'\0').decode()
        if query == 'SHOW server_version':
            value = version
        else:
            value = await store.query(query, staged)
        response = result(value) if value is not None else b''
        writer.write(response + message(b'C', b'SELECT 1\0' if value is not None else b'OK\0') + message(b'Z', b'T' if staged else b'I'))
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
