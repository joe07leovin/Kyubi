"""Independent read-only plain-socket Modbus TCP simulator. Loopback only."""
import socket
import struct
import sys
import threading

def exact(stream, size):
    data = bytearray()
    while len(data) < size:
        chunk = stream.recv(size - len(data))
        if not chunk:
            raise EOFError()
        data.extend(chunk)
    return data

def session(stream):
    with stream:
        try:
            while True:
                transaction, protocol, length, unit = struct.unpack('>HHHB', exact(stream, 7))
                if protocol or not 1 < length <= 254:
                    return
                pdu = exact(stream, length - 1)
                if pdu[0] in (3, 4) and len(pdu) == 5:
                    _, first, count = struct.unpack('>BHH', pdu)
                    if not 0 < count <= 125:
                        return
                    body = bytes((pdu[0], count * 2)) + b''.join(struct.pack('>H', 42 + first + i) for i in range(count))
                else:
                    body = bytes((pdu[0] | 0x80, 1))
                stream.sendall(struct.pack('>HHHB', transaction, 0, len(body) + 1, unit) + body)
        except (EOFError, ConnectionError, OSError):
            pass

with socket.socket() as listener:
    listener.bind(('127.0.0.1', int(sys.argv[1])))
    listener.listen()
    print('READY', listener.getsockname()[1], flush=True)
    while True:
        stream, _ = listener.accept()
        threading.Thread(target=session, args=(stream,), daemon=True).start()
