"""Minimal PostgreSQL v3 loopback simulator (simple and extended query); never a production server."""
import asyncio
from pathlib import Path
import runpy
import struct

COMMON = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'crates/kyubi-sql-sink/tests/simulator.py'))
TEXT = 25
FIELD = b'evidence\0' + struct.pack('!IhIhih', 0, 0, TEXT, -1, -1, 0)


def message(kind, payload):
    return kind + struct.pack('!I', len(payload)+4) + payload


def row(value):
    raw = value.encode()
    return message(b'D', struct.pack('!hI', 1, len(raw))+raw)


def result(value):
    return message(b'T', struct.pack('!h', 1)+FIELD) + row(value)


def cstring(payload, at):
    end = payload.index(b'\0', at)
    return payload[at:end].decode(), end+1


def placeholders(query):
    import re
    return max([int(n) for n in re.findall(r'\$(\d+)', query)] or [0])


async def handle(reader, writer, store, version, limit):
    size = struct.unpack('!I', await reader.readexactly(4))[0]
    if size > limit or size < 8:
        return
    await reader.readexactly(size-4)
    # Trust authentication exists only inside this explicit synthetic fixture.
    writer.write(message(b'R', struct.pack('!I', 0)) + message(b'S', b'server_version\0'+version.encode()+b'\0') + message(b'S', b'client_encoding\0UTF8\0') + message(b'K', struct.pack('!II', 1, 1)) + message(b'Z', b'I'))
    await writer.drain()
    staged = {}
    statements = {}
    portals = {}
    while True:
        kind = await reader.readexactly(1)
        size = struct.unpack('!I', await reader.readexactly(4))[0]
        if size > limit or size < 4:
            return
        payload = await reader.readexactly(size-4)
        if kind == b'X':
            return
        if kind == b'Q':
            query = payload.rstrip(b'\0').decode()
            value = version if query == 'SHOW server_version' else await store.query(query, staged)
            response = result(value) if value is not None else b''
            writer.write(response + message(b'C', b'SELECT 1\0' if value is not None else b'OK\0') + message(b'Z', b'T' if staged else b'I'))
            await writer.drain()
        elif kind == b'P':  # Parse: every parameter is announced as text
            name, at = cstring(payload, 0)
            query, at = cstring(payload, at)
            statements[name] = query
            writer.write(message(b'1', b''))
        elif kind == b'D':  # Describe statement
            name, _ = cstring(payload, 1)
            query = statements[name]
            count = placeholders(query)
            writer.write(message(b't', struct.pack('!h', count) + struct.pack('!I', TEXT)*count))
            writer.write(message(b'T', struct.pack('!h', 1)+FIELD) if query.upper().startswith('SELECT') else message(b'n', b''))
        elif kind == b'B':  # Bind: values arrive apart from the statement text
            portal, at = cstring(payload, 0)
            name, at = cstring(payload, at)
            formats = struct.unpack('!h', payload[at:at+2])[0]
            at += 2 + 2*formats
            count = struct.unpack('!h', payload[at:at+2])[0]
            at += 2
            params = []
            for _ in range(count):
                length = struct.unpack('!i', payload[at:at+4])[0]
                at += 4
                if length < 0:
                    params.append(None)
                else:
                    params.append(payload[at:at+length].decode())
                    at += length
            portals[portal] = (statements[name], params)
            writer.write(message(b'2', b''))
        elif kind == b'E':  # Execute
            portal, _ = cstring(payload, 0)
            query, params = portals.pop(portal)
            value = await store.query(COMMON['bind'](query, params, '$'), staged)
            writer.write((row(value) if value is not None else b'') + message(b'C', b'SELECT 1\0' if value is not None else b'OK\0'))
        elif kind == b'C':  # Close statement or portal
            writer.write(message(b'3', b''))
        elif kind == b'S':  # Sync
            writer.write(message(b'Z', b'T' if staged else b'I'))
            await writer.drain()
        elif kind == b'H':  # Flush
            await writer.drain()
        else:
            raise ValueError('unsupported message')


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
