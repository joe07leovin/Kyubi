"""Generic owned loopback server lifecycle; protocol codecs live beside each adapter."""
import asyncio
from pathlib import Path
import sys
import tomllib


def arguments(script):
    policy = tomllib.loads(Path(script).with_name('policy.toml').read_text())
    return policy, int(sys.argv[1]), Path(sys.argv[2]) if len(sys.argv) > 2 else None


async def tcp(handler, script):
    policy, port, control = arguments(script)
    async def connection(reader, writer):
        try:
            await handler(reader, writer, policy, control)
        except (asyncio.IncompleteReadError, ConnectionError, ValueError, IndexError):
            pass
        finally:
            writer.close()
            try:
                await writer.wait_closed()
            except ConnectionError:
                pass
    server = await asyncio.start_server(connection, '127.0.0.1', port, limit=policy['frame_bytes'])
    print('READY 127.0.0.1:'+str(server.sockets[0].getsockname()[1]), flush=True)
    async with server:
        await server.serve_forever()


async def udp(handler, script):
    policy, port, control = arguments(script)
    class Peer(asyncio.DatagramProtocol):
        def connection_made(self, transport):
            self.transport = transport
        def datagram_received(self, data, address):
            try:
                if len(data) > policy['frame_bytes']:
                    return
                response = handler(data, policy, control)
                if response is not None:
                    self.transport.sendto(response, address)
            except (ValueError, IndexError, OverflowError):
                pass
    transport, _ = await asyncio.get_running_loop().create_datagram_endpoint(Peer, local_addr=('127.0.0.1', port))
    print('READY 127.0.0.1:'+str(transport.get_extra_info('sockname')[1]), flush=True)
    try:
        await asyncio.Future()
    finally:
        transport.close()


def mode(control):
    return control.read_text().strip() if control and control.exists() else 'ready'
