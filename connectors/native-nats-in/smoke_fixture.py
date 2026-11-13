"""Pieces shared by the NATS smoke fixtures (imported, never run): bounded docker commands,
image preparation and a TCP relay owned by the fixture process.

The relay is what makes an outage real: its sockets live in the fixture process, so when
the harness kills that process group every relayed connection breaks, while the detached
containers keep running and keep their streams. `cut()` breaks the relayed connections and
refuses new ones until `restore()`, for a fixture that schedules its own outage.
"""
import socket
import subprocess
import sys
import threading


def run(seconds, *args, check=True):
    result = subprocess.run(list(args), capture_output=True, text=True, timeout=seconds)
    if check and result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr, flush=True)
        raise RuntimeError(f'{args[0]} {args[1]} exited {result.returncode}')
    return result


def prepare(image):
    """Pull the exact image before readiness timing starts; exit with the pull's status."""
    inspected = subprocess.run(['docker', 'image', 'inspect', image], capture_output=True)
    if inspected.returncode:
        print('Pulling server image before readiness timing: ' + image, flush=True)
        raise SystemExit(subprocess.run(['docker', 'pull', image]).returncode)
    print('Server image is available: ' + image, flush=True)
    raise SystemExit(0)


def _close(end):
    try:
        end.shutdown(socket.SHUT_RDWR)
    except OSError:
        pass
    try:
        end.close()
    except OSError:
        pass


class Relay:
    """Forward every connection accepted on `listener` to `upstream` (host, port)."""

    def __init__(self, listener, upstream, connect_seconds):
        self.listener = listener
        self.upstream = upstream
        self.connect_seconds = connect_seconds
        self.lock = threading.Lock()
        self.live = set()
        self.open = True

    @staticmethod
    def listen(host, port):
        listener = socket.socket()
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        listener.bind((host, int(port)))
        listener.listen()
        return listener

    def start(self):
        threading.Thread(target=self._accept, daemon=True).start()
        return self

    def cut(self):
        with self.lock:
            self.open = False
            live, self.live = self.live, set()
        for end in live:
            _close(end)

    def restore(self):
        with self.lock:
            self.open = True

    def _pump(self, source, target):
        try:
            while data := source.recv(65536):
                target.sendall(data)
        except OSError:
            pass
        finally:
            with self.lock:
                self.live.discard(source)
                self.live.discard(target)
            _close(source)
            _close(target)

    def _accept(self):
        while True:
            client, _ = self.listener.accept()
            with self.lock:
                admitted = self.open
            if not admitted:
                _close(client)
                continue
            try:
                upstream = socket.create_connection(self.upstream, timeout=self.connect_seconds)
                upstream.settimeout(None)
            except OSError:
                _close(client)
                continue
            with self.lock:
                if not self.open:
                    _close(client)
                    _close(upstream)
                    continue
                self.live.update((client, upstream))
            threading.Thread(target=self._pump, args=(client, upstream), daemon=True).start()
            threading.Thread(target=self._pump, args=(upstream, client), daemon=True).start()
