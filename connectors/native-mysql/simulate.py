"""MySQL protocol-10/text-query loopback simulator with transaction receipts."""
import asyncio
from pathlib import Path
import runpy
import struct

COMMON = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'crates/kyubi-sql-sink/tests/simulator.py'))


def packet(payload, sequence):
    return len(payload).to_bytes(3, 'little')+bytes([sequence])+payload


def length(raw):
    size = len(raw)
    if size < 251:
        return bytes([size])+raw
    return b'\xfc'+struct.pack('<H', size)+raw


async def read(reader, limit):
    header = await reader.readexactly(4)
    size = int.from_bytes(header[:3], 'little')
    if size > limit:
        raise ValueError('packet exceeds budget')
    return await reader.readexactly(size)


def result(value):
    rows = value if isinstance(value, list) else [(value,)]
    count = len(rows[0]) if rows else 3
    out = packet(bytes([count]), 1)
    sequence = 2
    for i in range(count):
        column = b''.join(length(s) for s in [b'def', b'', b'', b'', b'evidence'+str(i).encode(), b'']) + b'\x0c'+struct.pack('<HIBHB', 33, 8388608, 253, 0, 0)+b'\0\0'
        out += packet(column, sequence)
        sequence += 1
    eof = b'\xfe\0\0\x02\0'
    out += packet(eof, sequence)
    sequence += 1
    for row in rows:
        out += packet(b''.join(b'\xfb' if field is None else length(field.encode()) for field in row), sequence)
        sequence += 1
    return out+packet(eof, sequence)


async def handle(reader, writer, store, version, limit):
    capabilities = 0x0008A205  # protocol41, secure connection, plugin auth, transactions, long password
    hello = b'\x0a'+version.encode()+b'\0'+struct.pack('<I', 1)+b'abcdefgh\0'+struct.pack('<H', capabilities & 65535)+b'\x21'+struct.pack('<HHB', 2, capabilities >> 16, 21)+b'\0'*10+b'ijklmnopqrst\0mysql_native_password\0'
    writer.write(packet(hello, 0)); await writer.drain()
    await read(reader, limit)
    writer.write(packet(b'\0\0\0\x02\0\0\0', 2)); await writer.drain()
    staged = {}
    while True:
        request = await read(reader, limit)
        if request[:1] == b'\x01':
            return
        if request[:1] == b'\x0e':
            writer.write(packet(b'\0\0\0\x02\0\0\0', 1)); await writer.drain(); continue
        if request[:1] != b'\x03':
            raise ValueError('text queries only')
        query = request[1:].decode()
        if query.upper().startswith('SELECT VERSION()'):
            value = version
        else:
            value = await store.query(query, staged)
        writer.write(result(value) if value is not None else packet(b'\0\0\0\x02\0\0\0', 1))
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
