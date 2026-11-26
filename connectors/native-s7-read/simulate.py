"""Independent S7comm read-only fixture (RFC 1006 TPKT, ISO 8073 COTP, S7comm Setup
Communication and Read Var): markers answer a changing image; every other S7 function is
refused, so no write or PLC control can succeed."""
import asyncio
from pathlib import Path
import runpy
import struct
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))


async def frame(reader):
    head = await reader.readexactly(4)
    size = struct.unpack('>H', head[2:4])[0]
    return await reader.readexactly(size - 4)


def tpkt(payload):
    return bytes([3, 0]) + struct.pack('>H', len(payload) + 4) + payload


def ack(reference, params, data, error=(0, 0)):
    s7 = bytes([0x32, 3, 0, 0]) + struct.pack('>HHH', reference, len(params), len(data)) + bytes(error)
    return tpkt(bytes([2, 0xF0, 0x80]) + s7 + params + data)


async def handle(reader, writer, policy, control):
    counter = 0
    body = await frame(reader)
    if body[1] != 0xE0:
        return
    writer.write(tpkt(bytes([0x11, 0xD0, 0, 1, 0, 1, 0]) + body[7:]))
    await writer.drain()
    while True:
        body = await frame(reader)
        s7 = body[3:]
        if s7[0] != 0x32 or s7[1] != 1:
            return
        reference = struct.unpack('>H', s7[4:6])[0]
        plen = struct.unpack('>H', s7[6:8])[0]
        params = s7[10:10 + plen]
        counter += 1
        if params[0] == 0xF0:
            writer.write(ack(reference, params[:6] + struct.pack('>H', 480), b''))
        elif params[0] == 0x04 and COMMON['mode'](control) == 'bad':
            writer.write(ack(reference, b'', b'', (0x81, 0x04)))
        elif params[0] == 0x04:
            count = params[1]
            data = b''
            for i in range(count):
                item = params[2 + 12 * i: 14 + 12 * i]
                transport, length, db, area = item[3], struct.unpack('>H', item[4:6])[0], item[6:8], item[8]
                address = int.from_bytes(item[9:12], 'big')
                if area != 0x83:
                    value = bytes([0x0A, 0, 0, 0])
                elif transport == 1:
                    bit = (address + counter) % 2
                    value = bytes([0xFF, 3, 0, 1, bit])
                else:
                    words = bytes(((address // 8 + j + counter) % 256) for j in range(length))
                    value = bytes([0xFF, 4]) + struct.pack('>H', length * 8) + words
                if i + 1 < count and len(value) % 2:
                    value += b'\0'
                data += value
            writer.write(ack(reference, bytes([4, count]), data))
        else:
            writer.write(ack(reference, b'', b'', (0x81, 0x04)))
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['tcp'](handle, __file__))
