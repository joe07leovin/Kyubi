"""Loopback MQTT 3.1.1 broker and independent wire observer, without Docker.

Enough of the protocol for the destination smoke: CONNECT with a will, PUBLISH at QoS 0, 1 and 2
with retained messages, SUBSCRIBE with + and # filters, PINGREQ, DISCONNECT and keep-alive.
Loopback only and anonymous; never a product broker."""
import asyncio
from pathlib import Path
import secrets
import sys

ROOT = Path(__file__).resolve().parents[2]
OBSERVER = ROOT / 'target/debug/examples' / ('mqtt_smoke_consumer.exe' if sys.platform == 'win32' else 'mqtt_smoke_consumer')


def matches(pattern, topic):
    """MQTT 3.1.1 topic filter match; wildcards never match a leading-$ topic level."""
    filters, levels = pattern.split('/'), topic.split('/')
    if topic.startswith('$') and filters[0] in ('#', '+'):
        return False
    for index, part in enumerate(filters):
        if part == '#':
            return True
        if index >= len(levels) or (part != '+' and part != levels[index]):
            return False
    return len(filters) == len(levels)


def text(data, at):
    size = int.from_bytes(data[at:at + 2], 'big')
    return data[at + 2:at + 2 + size], at + 2 + size


def string(value):
    raw = value.encode() if isinstance(value, str) else value
    return len(raw).to_bytes(2, 'big') + raw


def packet(kind, body):
    size, length = len(body), bytearray()
    while True:
        digit, size = size % 128, size // 128
        length.append(digit | (0x80 if size else 0))
        if not size:
            return bytes([kind]) + bytes(length) + body


class Broker:
    def __init__(self):
        self.clients = {}
        self.retained = {}

    def route(self, topic, payload, qos):
        for client in list(self.clients.values()):
            granted = max((q for pattern, q in client.subscriptions.items() if matches(pattern, topic)), default=None)
            if granted is not None:
                client.send(topic, payload, min(qos, granted), retain=False)


class Client:
    def __init__(self, broker, reader, writer):
        self.broker, self.reader, self.writer = broker, reader, writer
        self.subscriptions, self.will, self.client_id, self.next_id = {}, None, None, 0

    def send(self, topic, payload, qos, retain):
        flags = (qos << 1) | (1 if retain else 0)
        body = string(topic)
        if qos:
            self.next_id = self.next_id % 65535 + 1
            body += self.next_id.to_bytes(2, 'big')
        self.writer.write(packet(0x30 | flags, body + payload))

    async def read(self, keepalive):
        first = await asyncio.wait_for(self.reader.readexactly(1), keepalive * 1.5 if keepalive else None)
        size, shift = 0, 0
        while True:
            digit = (await self.reader.readexactly(1))[0]
            size |= (digit & 0x7F) << shift
            shift += 7
            if not digit & 0x80:
                break
        return first[0], await self.reader.readexactly(size)

    async def serve(self):
        clean = False
        try:
            kind, body = await self.read(10)
            if kind >> 4 != 1:
                return
            name, at = text(body, 0)
            level, flags, keepalive = body[at], body[at + 1], int.from_bytes(body[at + 2:at + 4], 'big')
            client_id, at = text(body, at + 4)
            if flags & 0x04:
                will_topic, at = text(body, at)
                will_payload, at = text(body, at)
                self.will = (will_topic.decode(), will_payload, (flags >> 3) & 3, bool(flags & 0x20))
            if name != b'MQTT' or level != 4:
                self.writer.write(packet(0x20, b'\x00\x01'))
                return
            if flags & 0xC0:
                # Anonymous loopback only: any login is refused as not authorised.
                self.writer.write(packet(0x20, b'\x00\x05'))
                return
            self.client_id = client_id.decode() or 'anonymous-' + secrets.token_hex(4)
            previous = self.broker.clients.get(self.client_id)
            if previous:
                previous.writer.close()
            self.broker.clients[self.client_id] = self
            self.writer.write(packet(0x20, b'\x00\x00'))
            while True:
                kind, body = await self.read(keepalive)
                code, flags = kind >> 4, kind & 0x0F
                if code == 3:
                    qos, retain = (flags >> 1) & 3, flags & 1
                    topic, at = text(body, 0)
                    if qos:
                        identifier, at = body[at:at + 2], at + 2
                        self.writer.write(packet(0x40 if qos == 1 else 0x50, identifier))
                    payload = body[at:]
                    if retain:
                        if payload:
                            self.broker.retained[topic.decode()] = (payload, qos)
                        else:
                            self.broker.retained.pop(topic.decode(), None)
                    self.broker.route(topic.decode(), payload, qos)
                elif code == 6:
                    self.writer.write(packet(0x70, body[:2]))
                elif code == 8:
                    identifier, at, added = body[:2], 2, []
                    while at < len(body):
                        pattern, at = text(body, at)
                        added.append((pattern.decode(), min(body[at], 1)))
                        at += 1
                    self.subscriptions.update(added)
                    self.writer.write(packet(0x90, identifier + bytes(qos for _, qos in added)))
                    for pattern, qos in added:
                        for topic, (payload, stored) in list(self.broker.retained.items()):
                            if matches(pattern, topic):
                                self.send(topic, payload, min(stored, qos), retain=True)
                elif code == 10:
                    at = 2
                    while at < len(body):
                        pattern, at = text(body, at)
                        self.subscriptions.pop(pattern.decode(), None)
                    self.writer.write(packet(0xB0, body[:2]))
                elif code == 12:
                    self.writer.write(packet(0xD0, b''))
                elif code == 14:
                    clean = True
                    return
                await self.writer.drain()
        except (asyncio.IncompleteReadError, asyncio.TimeoutError, ConnectionError, OSError):
            pass
        finally:
            if self.client_id and self.broker.clients.get(self.client_id) is self:
                del self.broker.clients[self.client_id]
                if self.will and not clean:
                    topic, payload, qos, retain = self.will
                    if retain:
                        self.broker.retained[topic] = (payload, qos)
                    self.broker.route(topic, payload, qos)
            self.writer.close()


async def main(owner, port, receipts):
    broker = Broker()
    server = await asyncio.start_server(lambda r, w: Client(broker, r, w).serve(), '127.0.0.1', int(port))
    observer = await asyncio.create_subprocess_exec(str(OBSERVER), str(port), owner, receipts, stdout=asyncio.subprocess.PIPE)
    if (await observer.stdout.readline()).decode().strip() != 'READY':
        raise RuntimeError('independent consumer did not become ready')
    print('READY', flush=True)
    async with server:
        await observer.wait()
    raise RuntimeError('independent consumer ended')


if __name__ == '__main__':
    asyncio.run(main(*sys.argv[1:]))
