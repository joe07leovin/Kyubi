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
    writer.write(f'HTTP/1.1 {status} Fixture\r\nContent-Length: {len(body)}\r\n\r\n'.encode()+body)
    await writer.drain()


def keep_alive(one):
    """One connection, many requests, until the client closes it (HTTP/1.1 persistent
    connections, as a real server keeps them). A client's pooled connection is reused, so a test
    run no longer leaves one closed connection per request waiting in the system: about 22,000
    from one webhook conformance run, more than the ~16,000 local ports macOS has for new
    connections, which made the next tests fail with "Can't assign requested address"."""
    async def handle(reader, writer, *rest):
        while not reader.at_eof():
            await one(reader, writer, *rest)
    return handle
