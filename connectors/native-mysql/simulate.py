"""MySQL protocol-10 loopback simulator (text and prepared statements) with transaction receipts."""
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
    if size < 1 << 16:
        return b'\xfc'+struct.pack('<H', size)+raw
    if size < 1 << 24:
        return b'\xfd'+size.to_bytes(3, 'little')+raw
    return b'\xfe'+struct.pack('<Q', size)+raw


async def read(reader, limit):
    header = await reader.readexactly(4)
    size = int.from_bytes(header[:3], 'little')
    if size > limit:
        raise ValueError('packet exceeds budget')
    return await reader.readexactly(size)


EOF = b'\xfe\0\0\x02\0'
OK = b'\0\0\0\x02\0\0\0'


def column(name=b'evidence'):
    return b''.join(length(s) for s in [b'def', b'', b'', b'', name, b'']) + b'\x0c'+struct.pack('<HIBHB', 33, 8388608, 253, 0, 0)+b'\0\0'


def result(value):
    return packet(b'\x01', 1)+packet(column(), 2)+packet(EOF, 3)+packet(length(value.encode()), 4)+packet(EOF, 5)


def binary(value):
    rows = [packet(b'\0\0'+length(value.encode()), 4)] if value is not None else []
    return packet(b'\x01', 1)+packet(column(), 2)+packet(EOF, 3)+b''.join(rows)+packet(EOF, 4+len(rows))


def number(raw, at):
    first = raw[at]
    if first < 251:
        return first, at+1
    size = {0xfc: 2, 0xfd: 3, 0xfe: 8}[first]
    return int.from_bytes(raw[at+1:at+1+size], 'little'), at+1+size


def prepared(query, statement):
    """COM_STMT_PREPARE answer: every parameter is text; a SELECT returns one text column."""
    count = query.count('?')
    columns = 1 if query.upper().startswith('SELECT') else 0
    out = packet(b'\0'+struct.pack('<IHHBH', statement, columns, count, 0, 0), 1)
    sequence = 2
    for definitions in ([column(b'?')]*count, [column()]*columns):
        if definitions:
            for definition in definitions:
                out += packet(definition, sequence); sequence += 1
            out += packet(EOF, sequence); sequence += 1
    return out


def arguments(request, count, long):
    """COM_STMT_EXECUTE values: NULL bitmap, declared types, then each value apart from the SQL."""
    at = 10
    nulls = request[at:at+(count+7)//8]
    at += (count+7)//8
    types = []
    if request[at] == 1:
        types = [request[at+1+2*i] for i in range(count)]
        at += 1+2*count
    else:
        at += 1
    params = []
    for index in range(count):
        if nulls[index//8] >> (index % 8) & 1:
            params.append(None)
        elif index in long:
            params.append(long[index].decode())
        elif types and types[index] in (8, 5):
            raw = request[at:at+8]; at += 8
            params.append(str(struct.unpack('<d' if types[index] == 5 else '<q', raw)[0]))
        else:
            size, at = number(request, at)
            params.append(request[at:at+size].decode()); at += size
    return params


async def handle(reader, writer, store, version, limit):
    capabilities = 0x0008A205  # protocol41, secure connection, plugin auth, transactions, long password
    hello = b'\x0a'+version.encode()+b'\0'+struct.pack('<I', 1)+b'abcdefgh\0'+struct.pack('<H', capabilities & 65535)+b'\x21'+struct.pack('<HHB', 2, capabilities >> 16, 21)+b'\0'*10+b'ijklmnopqrst\0mysql_native_password\0'
    writer.write(packet(hello, 0)); await writer.drain()
    await read(reader, limit)
    writer.write(packet(b'\0\0\0\x02\0\0\0', 2)); await writer.drain()
    staged = {}
    statements = {}
    long = {}
    while True:
        request = await read(reader, limit)
        if request[:1] == b'\x01':
            return
        if request[:1] == b'\x0e':
            writer.write(packet(OK, 1)); await writer.drain(); continue
        if request[:1] == b'\x16':  # prepare: the template only, never a value
            query = request[1:].decode()
            statements[len(statements)+1] = query
            writer.write(prepared(query, len(statements))); await writer.drain(); continue
        if request[:1] == b'\x18':  # long data for one parameter
            statement, index = struct.unpack('<IH', request[1:7])
            long.setdefault(index, b'')
            long[index] += request[7:]
            continue
        if request[:1] in (b'\x19',):  # close statement: no answer
            continue
        if request[:1] == b'\x1a':  # reset statement
            long.clear(); writer.write(packet(OK, 1)); await writer.drain(); continue
        if request[:1] == b'\x17':  # execute with bound values
            statement = struct.unpack('<I', request[1:5])[0]
            query = statements[statement]
            params = arguments(request, query.count('?'), long)
            long.clear()
            value = await store.query(COMMON['bind'](query, params, '?'), staged)
            writer.write(binary(value) if query.upper().startswith('SELECT') else packet(OK, 1))
            await writer.drain(); continue
        if request[:1] != b'\x03':
            raise ValueError('unsupported command')
        query = request[1:].decode()
        if query.upper().startswith('SELECT VERSION()'):
            value = version
        else:
            value = await store.query(query, staged)
        writer.write(result(value) if value is not None else packet(OK, 1))
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['serve'](handle, __file__))
