"""Independent DNP3 TCP READ outstation; no controls, writes or alarm acknowledgements."""
import asyncio
from pathlib import Path
import runpy
import struct
import json
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))
COUNTER = 1
PENDING = None


def crc(data):
    value = 0
    for b in data:
        value ^= b
        for _ in range(8):
            value = (value >> 1) ^ (0xa6bc if value & 1 else 0)
    return (~value) & 65535


def frame(source, destination, data):
    head = b'\x05\x64'+bytes([len(data)+5, 0x44])+struct.pack('<HH', destination, source)
    out = head+struct.pack('<H', crc(head))
    for at in range(0, len(data), 16):
        block = data[at:at+16]
        out += block+struct.pack('<H', crc(block))
    return out


async def handle(reader, writer, policy, control):
    global COUNTER, PENDING
    while True:
        head = await reader.readexactly(10)
        if head[:2] != b'\x05\x64' or head[3] != 0xc4 or int.from_bytes(head[8:], 'little') != crc(head[:8]):
            return
        destination, source = struct.unpack('<HH', head[4:8])
        n = head[2]-5
        body = b''
        while len(body) < n:
            block = await reader.readexactly(min(16, n-len(body)))
            check = await reader.readexactly(2)
            if int.from_bytes(check, 'little') != crc(block):
                return
            body += block
        if len(body) < 3 or body[0] & 0xc0 != 0xc0:
            return
        app = body[1:]
        sequence, function = app[0] & 15, app[1]
        if function == 0:
            # Protocol delivery receipt only, never an alarm/control service.
            if PENDING is not None and PENDING == sequence:
                if control is not None:
                    with control.with_suffix('.confirm.jsonl').open('a') as output:
                        output.write(json.dumps(dict(sequence=sequence, event=COUNTER))+'\n')
                COUNTER += 1
                PENDING = None
            continue
        if function != 1 or app[2:] not in (bytes([60,1,6]), bytes([60,2,6,60,3,6,60,4,6])):
            return
        integrity = app[2:] == bytes([60,1,6])
        if integrity:
            objects = bytes([30,1,0,0,0,1])+struct.pack('<i', COUNTER)+bytes([1,2,0,1,1,0x81])
        else:
            objects = bytes([32,3,0x17,1,0,1])+struct.pack('<i', COUNTER)+(1700000000000+COUNTER).to_bytes(6, 'little')
            PENDING = sequence
        iin = 0x0800 if COMMON['mode'](control) == 'overflow' else 0
        application = bytes([0xc0|sequence|(0 if integrity else 0x20), 0x81])+struct.pack('<H', iin)+objects
        response = frame(destination, source, b'\xc0'+application)
        if COMMON['mode'](control) == 'bad':
            response = response[:-1]+bytes([response[-1]^1])
        writer.write(response)
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['tcp'](handle, __file__))
