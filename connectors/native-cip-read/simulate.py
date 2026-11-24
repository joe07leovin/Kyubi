"""Independent EtherNet/IP fixture (ODVA encapsulation, CIP Read Tag 0x4C and Multiple Service
Packet 0x0A, direct to the Message Router): two changing tags, Counter (DINT) and Running
(BOOL); every other service is refused (0x08), so no write can succeed."""
import asyncio
from pathlib import Path
import runpy
import struct
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))


def encapsulation(command, session, data, status=0):
    return struct.pack('<HHII', command, len(data), session, status) + bytes(12) + data


def tag(path):
    if path[0] != 0x91:
        return ''
    n = path[1]
    return path[2:2 + n].decode()


def read_tag(request, counter, bad):
    if request[0] != 0x4C:
        return bytes([request[0] | 0x80, 0, 0x08, 0])
    words = request[1]
    name = tag(request[2:2 + words * 2])
    if bad:
        return bytes([0xCC, 0, 0x04, 0])
    if name == 'Counter':
        return bytes([0xCC, 0, 0, 0]) + struct.pack('<Hi', 0xC4, counter)
    if name == 'Running':
        return bytes([0xCC, 0, 0, 0]) + struct.pack('<HB', 0xC1, counter % 2)
    return bytes([0xCC, 0, 0x04, 0])


def answer(cip, counter, bad):
    if cip[0] == 0x0A:
        body = cip[6:]
        n = struct.unpack('<H', body[:2])[0]
        offsets = [struct.unpack('<H', body[2 + 2 * i:4 + 2 * i])[0] for i in range(n)]
        replies = [read_tag(body[o:(offsets[i + 1] if i + 1 < n else len(body))], counter, bad) for i, o in enumerate(offsets)]
        failed = any(r[2] for r in replies)
        out = bytes([0x8A, 0, 0x1E if failed else 0, 0]) + struct.pack('<H', n)
        offset = 2 + 2 * n
        for r in replies:
            out += struct.pack('<H', offset)
            offset += len(r)
        return out + b''.join(replies)
    return read_tag(cip, counter, bad)


async def handle(reader, writer, policy, control):
    counter = 0
    while True:
        head = await reader.readexactly(24)
        command, length, session = struct.unpack('<HHI', head[:8])
        data = await reader.readexactly(length)
        if command == 0x65:
            writer.write(encapsulation(0x65, 0x11223344, data))
        elif command == 0x6F:
            counter += 1
            size = struct.unpack('<H', data[14:16])[0]
            reply = answer(data[16:16 + size], counter, COMMON['mode'](control) == 'bad')
            items = bytes(4) + struct.pack('<HH', 0, 2) + bytes(4) + struct.pack('<HH', 0xB2, len(reply)) + reply
            writer.write(encapsulation(0x6F, session, items))
        else:
            return
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['tcp'](handle, __file__))
