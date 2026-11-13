"""TDS 7.3 simple-batch simulator with real packet framing and commit receipts."""
import asyncio
from pathlib import Path
import runpy
import struct

COMMON = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'crates/kyubi-sql-sink/tests/simulator.py'))
DONE = b'\xfd'+b'\0'*12


def packets(payload, kind=4):
    result = b''
    for at in range(0, len(payload), 4000):
        part = payload[at:at+4000]
        result += struct.pack('!BBHHBB', kind, int(at+4000 >= len(payload)), len(part)+8, 0, 1, 0)+part
    return result


async def read(reader, limit):
    result = b''
    while True:
        kind, status, size, _, _, _ = struct.unpack('!BBHHBB', await reader.readexactly(8))
        if size < 8 or len(result)+size-8 > limit:
            raise ValueError('TDS packet exceeds budget')
        result += await reader.readexactly(size-8)
        if status & 1:
            return kind, result


def result(value):
    raw = value.encode('utf-16le')
    # One nullable NVARCHAR(MAX) column, PLP row data, TDS 7.3 collation.
    metadata = b'\x81\x01\0'+b'\0'*4+b'\x01\0'+b'\xe7\xff\xff'+b'\x09\x04\xd0\0\x34'+b'\x08'+'evidence'.encode('utf-16le')
    row = b'\xd1'+struct.pack('<Q', len(raw))+struct.pack('<I', len(raw))+raw+b'\0'*4
    return metadata+row+DONE


async def handle(reader, writer, store, version, limit):
    kind, _ = await read(reader, limit)
    if kind != 18:
        return
    writer.write(packets(b'\x01\0\x06\0\x01\xff\x02'))  # encryption NOT_SUPPORTED
    await writer.drain()
    kind, _ = await read(reader, limit)
    if kind != 16:
        return
    name = 'Loopback'
    payload = b'\x01'+bytes.fromhex('730b0003')+bytes([len(name)])+name.encode('utf-16le')+bytes([16, 0, 0, 1])
    writer.write(packets(b'\xad'+struct.pack('<H', len(payload))+payload+DONE)); await writer.drain()
    staged = {}
    while True:
        kind, payload = await read(reader, limit)
        if kind == 6:  # attention, cancelled request
            return
        if kind != 1:
            raise ValueError('SQL batches only')
        header_size = struct.unpack('<I', payload[:4])[0]
        query = payload[header_size:].decode('utf-16le')
        if "SERVERPROPERTY('ProductVersion')" in query:
            value = version
        else:
            value = await store.query(query, staged)
        writer.write(packets(result(value) if value is not None else DONE)); await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
