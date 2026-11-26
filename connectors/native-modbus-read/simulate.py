"""Independent Modbus TCP read-only fixture (Modbus Application Protocol 1.1b3, Messaging on
TCP/IP 1.0b): functions 1-4 answer a changing image; every other function is refused with
exception 1, so no write can succeed."""
import asyncio
from pathlib import Path
import runpy
import struct
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))


async def handle(reader, writer, policy, control):
    counter = 0
    while True:
        header = await reader.readexactly(7)
        tid, proto, length, unit = struct.unpack('>HHHB', header)
        if proto != 0 or not 2 <= length <= 254:
            return
        pdu = await reader.readexactly(length - 1)
        function = pdu[0]
        counter += 1
        if COMMON['mode'](control) == 'bad':
            reply = bytes([function | 0x80, 4])
        elif function in (1, 2, 3, 4) and len(pdu) == 5:
            start, count = struct.unpack('>HH', pdu[1:5])
            if function in (3, 4):
                if not 1 <= count <= 125:
                    reply = bytes([function | 0x80, 3])
                else:
                    words = [(start + i + counter) % 65536 for i in range(count)]
                    data = b''.join(struct.pack('>H', w) for w in words)
                    reply = bytes([function, len(data)]) + data
            else:
                if not 1 <= count <= 2000:
                    reply = bytes([function | 0x80, 3])
                else:
                    bits = [((start + i + counter) % 2) for i in range(count)]
                    data = bytearray((count + 7) // 8)
                    for i, b in enumerate(bits):
                        if b:
                            data[i // 8] |= 1 << (i % 8)
                    reply = bytes([function, len(data)]) + bytes(data)
        else:
            reply = bytes([function | 0x80, 1])
        writer.write(struct.pack('>HHHB', tid, 0, len(reply) + 1, unit) + reply)
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['tcp'](handle, __file__))
