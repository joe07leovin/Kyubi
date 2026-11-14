"""Independent local BACnet/IP Who-Is/I-Am and unsegmented property read fixture."""
import asyncio
from pathlib import Path
import runpy
import struct
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))
DEVICE = (8 << 22)|123
OBJECTS = [DEVICE, 1, (3 << 22)|1]
COUNTER = 0


def context(n, data):
    return bytes([(n << 4)|8|len(data)])+data


def read(data):
    h = data[0]
    size = h & 7
    if size > 4 or len(data) < size+1:
        raise ValueError('fixture expects simple context primitives')
    return h >> 4, data[1:1+size], data[1+size:]


def packet(apdu):
    return b'\x81\x0a'+struct.pack('!H', len(apdu)+6)+b'\x01\0'+apdu


def value(obj, prop, index):
    if prop == 76 and obj == DEVICE:
        return b'\x21'+bytes([len(OBJECTS)]) if index == 0 else b'\xc4'+struct.pack('!I', OBJECTS[index-1])
    if prop == 111:
        return b'\x82\x04\0'
    if prop == 85:
        return b'\x91'+bytes([COUNTER % 2]) if obj >> 22 == 3 else b'\x44'+struct.pack('!f', COUNTER+0.5)
    raise ValueError('unsupported property')


def handle(data, policy, control):
    global COUNTER
    if data[:2] != b'\x81\x0a' or data[4] != 1:
        return None
    apdu = data[6:]
    if apdu == b'\x10\x08':
        return packet(b'\x10\0\xc4'+struct.pack('!I', DEVICE)+b'\x22\x05\xc4\x91\x03\x21\0')
    if len(apdu) < 4 or apdu[0] != 0 or apdu[3] not in (12, 14):
        return None  # No write, COV, alarm acknowledgement or control service.
    _, raw_obj, body = read(apdu[4:]); obj = int.from_bytes(raw_obj, 'big')
    invoke, service = apdu[2], apdu[3]
    COUNTER += 1
    if COMMON['mode'](control) == 'bad':
        return packet(bytes([0x50, invoke, service])+b'\x91\0\x91\x20')
    if service == 12:
        _, raw_prop, body = read(body); prop = int.from_bytes(raw_prop, 'big')
        index = None
        if body:
            _, raw_index, body = read(body); index = int.from_bytes(raw_index, 'big')
        encoded = value(obj, prop, index)
        reply = bytes([0x30, invoke, 12])+context(0, raw_obj)+context(1, raw_prop)
        if index is not None:
            reply += context(2, raw_index)
        return packet(reply+b'\x3e'+encoded+b'\x3f')
    if body[0] != 0x1e or body[-1] != 0x1f:
        return None
    body = body[1:-1]
    reply = bytes([0x30, invoke, 14])+context(0, raw_obj)+b'\x1e'
    while body:
        _, raw_prop, body = read(body); prop = int.from_bytes(raw_prop, 'big')
        reply += context(2, raw_prop)+b'\x4e'+value(obj, prop, None)+b'\x4f'
    return packet(reply+b'\x1f')


if __name__ == '__main__':
    asyncio.run(COMMON['udp'](handle, __file__))
