"""Loopback HTTPS release fixture; all paths, certificates and times are test-owned."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import ssl
import socket
import time

parser = argparse.ArgumentParser()
parser.add_argument('--config', type=Path, required=True)
args = parser.parse_args()
settings = json.loads(args.config.read_text(encoding='utf-8'))
root = Path(settings['root'])

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        with Path(settings['requests']).open('a', encoding='utf-8') as sent:
            sent.write(self.path + '\n')
        mode = settings['mode']
        if mode == 'headers':
            time.sleep(settings['hold_seconds'])
            return
        name = self.path.removeprefix('/')
        if '/' in name or name not in ('release.json', 'release.sig', 'kyubi'):
            self.send_error(404)
            return
        payload = (root / name).read_bytes()
        if mode == 'oversize':
            self.send_response(200)
            self.send_header('Content-Length', str(settings['oversize_bytes']))
            self.end_headers()
            return
        self.send_response(200)
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        if mode == 'body':
            time.sleep(settings['hold_seconds'])
            return
        try:
            if mode == 'drip':
                for byte in payload:
                    self.wfile.write(bytes([byte]))
                    self.wfile.flush()
                    time.sleep(settings['drip_seconds'])
            else:
                self.wfile.write(payload)
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
            pass

def publish(port):
    ready = Path(settings['ready'])
    temporary = ready.with_suffix('.tmp')
    temporary.write_text(str(port), encoding='ascii')
    os.replace(temporary, ready)

if settings['mode'] == 'handshake':
    with socket.socket() as listener:
        listener.bind(('127.0.0.1', 0))
        listener.listen()
        publish(listener.getsockname()[1])
        connection, _ = listener.accept()
        with connection:
            time.sleep(settings['hold_seconds'])
else:
    server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    server.daemon_threads = True
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(settings['certificate'], settings['key'])
    server.socket = context.wrap_socket(server.socket, server_side=True)
    publish(server.server_address[1])
    server.serve_forever()
