"""Independent SLMP 3E binary read-only D/M memory fixture, public manual framing."""
import asyncio
from pathlib import Path
import runpy
import struct
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))


async def handle(reader, writer, policy, control):
    counter = 0
    while True:
        header = await reader.readexactly(9)
        if header[:7] != bytes.fromhex('500000ffff0300'):
            return
        size = int.from_bytes(header[7:9], 'little')
        if size > policy['frame_bytes']:
            return
        body = await reader.readexactly(size)
        if len(body) != 12 or body[2:4] != b'\x01\x04' or body[-2:] != b'\x01\0':
            return  # No write/control command can get a successful fixture response.
        sub = int.from_bytes(body[4:6], 'little')
        offset = int.from_bytes(body[6:9], 'little')
        code = body[9]
        counter += 1
        if COMMON['mode'](control) == 'bad':
            response = b'\x51\xc0'
        elif sub == 0 and code == 0xa8:
            response = b'\0\0'+struct.pack('<H', (offset+counter) % 65536)
        elif sub == 1 and code == 0x90:
            response = b'\0\0'+bytes([0x10 if (offset+counter) % 2 else 0])
        else:
            return
        writer.write(bytes.fromhex('d00000ffff0300')+struct.pack('<H', len(response))+response)
        await writer.drain()


if __name__ == '__main__':
    asyncio.run(COMMON['tcp'](handle, __file__))
