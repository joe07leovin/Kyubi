"""Bounded HTTP/1.1 fixture framing shared by HTTP destination simulators."""
async def request(reader, limit):
    header = await reader.readuntil(b'\r\n\r\n')
    if len(header) > limit:
        raise ValueError('headers exceed fixture budget')
    lines = header.decode('ascii').split('\r\n')
    method, target, _ = lines[0].split(' ')
    headers = dict(line.split(': ', 1) for line in lines[1:] if ': ' in line)
    headers = {key.lower(): value for key, value in headers.items()}
    count = int(headers.get('content-length', '0'))
    if count > limit:
        raise ValueError('body exceeds fixture budget')
    return method, target, headers, await reader.readexactly(count)


async def reply(writer, status, body=b''):
    writer.write(f'HTTP/1.1 {status} Fixture\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n'.encode()+body)
    await writer.drain()
