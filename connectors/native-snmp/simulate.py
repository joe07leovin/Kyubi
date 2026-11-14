"""Independent RFC 3416 v2c GET/GETNEXT fixture; SET and other PDUs are refused."""
import asyncio
import os
from pathlib import Path
import runpy
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))


def tlv(tag, body):
    n = len(body)
    length = bytes([n]) if n < 128 else bytes([0x82])+n.to_bytes(2, 'big')
    return bytes([tag])+length+body


def take(data):
    tag, length, at = data[0], data[1], 2
    if length & 128:
        count = length & 127
        if not count:
            raise ValueError('indefinite')
        length = int.from_bytes(data[at:at+count], 'big')
        at += count
    if at+length > len(data):
        raise ValueError('truncated')
    return tag, data[at:at+length], data[at+length:]


def oid_decode(data):
    out, value = [], 0
    for b in data:
        value = value*128+(b & 127)
        if not b & 128:
            out.append(value)
            value = 0
    first = out.pop(0)
    a = min(first//40, 2)
    return tuple([a, first-a*40]+out)


def oid_encode(oid):
    out = b''
    for value in [oid[0]*40+oid[1]]+list(oid[2:]):
        part = bytes([value & 127])
        value >>= 7
        while value:
            part = bytes([(value & 127)|128])+part
            value >>= 7
        out += part
    return tlv(6, out)


COUNTER = 0
INVENTORY = [(1,3,6,1,2,1,1,1,0), (1,3,6,1,2,1,1,3,0)]


def handle(data, policy, control):
    global COUNTER
    _, message, rest = take(data)
    if rest:
        return None
    _, version, message = take(message)
    _, community, message = take(message)
    op, pdu, rest = take(message)
    if version != b'\x01' or community != os.environ.get('KYUBI_SNMP_COMMUNITY', 'fixture').encode() or op not in (0xa0, 0xa1) or rest:
        return None
    _, reqid, pdu = take(pdu)
    _, _, pdu = take(pdu)
    _, _, pdu = take(pdu)
    _, bindings, _ = take(pdu)
    response = b''
    COUNTER += 1
    while bindings:
        _, binding, bindings = take(bindings)
        _, raw_oid, _ = take(binding)
        oid = oid_decode(raw_oid)
        if op == 0xa1:
            oid = next((key for key in INVENTORY if key > oid), None)
        if oid not in INVENTORY:
            response += tlv(0x30, oid_encode(oid or INVENTORY[-1])+tlv(0x82, b''))
        else:
            value = tlv(4, b'Kyubi SNMP fixture') if oid == INVENTORY[0] else tlv(0x43, COUNTER.to_bytes(4, 'big'))
            response += tlv(0x30, oid_encode(oid)+value)
    if COMMON['mode'](control) == 'bad':
        reqid = b'\x7f'
    pdu = tlv(2, reqid)+tlv(2, b'\0')+tlv(2, b'\0')+tlv(0x30, response)
    return tlv(0x30, tlv(2, b'\x01')+tlv(4, community)+tlv(0xa2, pdu))


if __name__ == '__main__':
    asyncio.run(COMMON['udp'](handle, __file__))
