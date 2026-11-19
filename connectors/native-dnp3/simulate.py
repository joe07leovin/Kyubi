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
SEGMENT = 249  # Link user data is at most 250 bytes, one of them the transport header.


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


def segments(application):
    """One FIR|FIN segment when it fits (the original single frame), else numbered segments."""
    chunks = [application[at:at+SEGMENT] for at in range(0, len(application), SEGMENT)]
    return [bytes([(0x40 if n == 0 else 0) | (0x80 if n == len(chunks)-1 else 0) | (n & 63)])+chunk
            for n, chunk in enumerate(chunks)]


def static(points):
    """Class 0: g30v1 analog points 0..N-1 (range qualifier) and the unselected binary:1."""
    qualifier, width = (0, 1) if points <= 256 else (1, 2)
    rows = [bytes([1])+struct.pack('<i', COUNTER) for _ in range(points)]
    witnessed = [('analog:'+str(i), dict(address='analog:'+str(i), group=30, variation=1, flags=1, value=COUNTER,
                                         wire_hex=row.hex(), source_time_ms=None), 30) for i, row in enumerate(rows)]
    objects = bytes([30, 1, qualifier])+(0).to_bytes(width, 'little')+(points-1).to_bytes(width, 'little')+b''.join(rows)
    return objects+bytes([1, 2, 0, 1, 1, 0x81]), witnessed


def events(points):
    """Class 1-3: one timed g32v3 event per point (index-prefixed count qualifier)."""
    qualifier, width = (0x17, 1) if points <= 255 else (0x28, 2)
    stamp = 1700000000000+COUNTER
    rows = [bytes([1])+struct.pack('<i', COUNTER)+stamp.to_bytes(6, 'little') for _ in range(points)]
    witnessed = [('analog:'+str(i), dict(address='analog:'+str(i), group=32, variation=3, flags=1, value=COUNTER,
                                         wire_hex=row.hex(), source_time_ms=stamp), 32) for i, row in enumerate(rows)]
    objects = bytes([32, 3, qualifier])+points.to_bytes(width, 'little')
    objects += b''.join(i.to_bytes(width, 'little')+row for i, row in enumerate(rows))
    return objects, witnessed


async def handle(reader, writer, policy, control):
    global COUNTER, PENDING
    stress = COMMON['active']()
    points = stress.profile['points'] if stress else 1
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
        # Class 0 alone, class 1-3 events, or the standard integrity poll: class 1-3 then 0 in
        # one request, answered events first and static values after them.
        requests = {bytes([60,1,6]): (False, True), bytes([60,2,6,60,3,6,60,4,6]): (True, False),
                    bytes([60,2,6,60,3,6,60,4,6,60,1,6]): (True, True)}
        if function != 1 or app[2:] not in requests:
            return
        asks_events, asks_static = requests[app[2:]]
        drained = asks_events and stress is not None and stress.stopping() and PENDING is None
        objects, witnessed = b'', []
        offered = asks_events and not drained
        if offered:
            objects, witnessed = events(points)
            PENDING = sequence
        elif drained:
            # Stress stop: every offered event is confirmed (so sealed); offer no new ones.
            stress.finish()
        if asks_static:
            more, seen = static(points)
            objects, witnessed = objects+more, witnessed+seen
        iin = 0x0800 if COMMON['mode'](control) == 'overflow' else 0
        confirm = 0x20 if offered else 0
        application = bytes([0xc0|sequence|confirm, 0x81])+struct.pack('<H', iin)+objects
        response = b''.join(frame(destination, source, segment) for segment in segments(application))
        bad = COMMON['mode'](control) == 'bad'
        if bad:
            response = response[:-1]+bytes([response[-1]^1])
        if stress and not await stress.answer():
            return  # Declared far-side refusal; unconfirmed events stay retained.
        writer.write(response)
        await writer.drain()
        if stress and not bad and not writer.is_closing():
            for address, value, lane in witnessed:
                stress.sent(address, value, COUNTER, lane)


if __name__ == '__main__':
    asyncio.run(COMMON['tcp'](handle, __file__))
