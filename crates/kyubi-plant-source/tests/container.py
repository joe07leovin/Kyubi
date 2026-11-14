"""Pinned fixture image operations; cleanup always uses the existing ownership checker."""
from pathlib import Path
import subprocess
import sys
import time
import tomllib

ROOT = Path(__file__).resolve().parents[3]
POLICY = tomllib.loads((ROOT/'tools/smoke/settings.toml').read_text())


def run(argv):
    result = subprocess.run(argv,capture_output=True,text=True,timeout=POLICY['command_seconds'])
    if result.returncode:
        raise RuntimeError('owned fixture command failed: '+argv[0]+': '+result.stderr.strip())
    return result.stdout


def prepare(image):
    inspected = subprocess.run(['docker','image','inspect',image],capture_output=True)
    if inspected.returncode:
        subprocess.run(['docker','pull',image],check=True)


def start(image,owner,port,internal,arguments,extra=()):
    run([sys.executable, str(ROOT/'tools/smoke/cleanup_container.py'), owner])
    return run(['docker','run','--pull','never','-d','--name',owner,'--label','kyubi.smoke='+owner,'-p',f'127.0.0.1:{port}:{internal}',*extra,image,*arguments])


def wait(check):
    deadline=time.monotonic()+POLICY['deadline_seconds']
    while True:
        try:
            if check():
                return
        except (OSError,ValueError):
            pass
        if time.monotonic()>deadline:
            raise RuntimeError('owned real fixture did not become ready')
        time.sleep(POLICY['poll_seconds'])


def free_port(udp=False):
    """Reserve a backend port independently of the fixture-owned front door."""
    import socket
    with socket.socket(type=socket.SOCK_DGRAM if udp else socket.SOCK_STREAM) as listener:
        listener.bind(('127.0.0.1', 0))
        return listener.getsockname()[1]


async def relay(port, backend, ready, endpoint, frame_bytes, timeout_ms, udp=False):
    """The killed fixture owns the only address supplied to the native source.

    Containers survive a smoke process-tree kill. This byte relay does not: the
    endpoint closes immediately, for TCP and UDP alike, without signal handlers
    or modifications to the smoke runner. The next start removes its owned old
    container through the standard label checker.
    """
    import asyncio
    import socket
    timeout = timeout_ms / 1000
    if udp:
        tasks = set()
        class Front(asyncio.DatagramProtocol):
            def connection_made(self, transport):
                self.transport = transport
            def datagram_received(self, data, address):
                if len(data) > frame_bytes:
                    return
                task = asyncio.create_task(self.exchange(data, address))
                tasks.add(task)
                task.add_done_callback(tasks.discard)
            async def exchange(self, data, address):
                loop = asyncio.get_running_loop()
                try:
                    with socket.socket(type=socket.SOCK_DGRAM) as peer:
                        peer.setblocking(False)
                        await loop.sock_sendto(peer, data, ('127.0.0.1', backend))
                        response, _ = await asyncio.wait_for(loop.sock_recvfrom(peer, frame_bytes), timeout)
                        self.transport.sendto(response, address)
                except (OSError, TimeoutError):
                    pass
        transport, _ = await asyncio.get_running_loop().create_datagram_endpoint(Front, local_addr=('127.0.0.1', int(port)))
        try:
            await asyncio.to_thread(wait, ready)
            print('READY '+endpoint, flush=True)
            await asyncio.Future()
        finally:
            transport.close()
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)
    else:
        async def connection(reader, writer):
            peer = None
            tasks = []
            try:
                incoming, peer = await asyncio.wait_for(asyncio.open_connection('127.0.0.1', backend), timeout)
                async def copy(source, target):
                    while data := await source.read(frame_bytes):
                        target.write(data)
                        await target.drain()
                tasks = [asyncio.create_task(copy(reader, peer)), asyncio.create_task(copy(incoming, writer))]
                await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            except (OSError, TimeoutError):
                pass
            finally:
                for task in tasks:
                    task.cancel()
                await asyncio.gather(*tasks, return_exceptions=True)
                writer.close()
                if peer is not None:
                    peer.close()
        server = await asyncio.start_server(connection, '127.0.0.1', int(port))
        async with server:
            await asyncio.to_thread(wait, ready)
            print('READY '+endpoint, flush=True)
            await server.serve_forever()
