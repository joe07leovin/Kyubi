"""Disposable loopback S3 simulator for conditional publication and interrupted uploads."""
from email.utils import formatdate
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import sys
import time
from urllib.parse import urlsplit, parse_qs

root = Path(sys.argv[1])
objects = {}

class Bucket(BaseHTTPRequestHandler):
    def reply(self, status, body=b"", etag=None):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Last-Modified", formatdate(usegmt=True))
        if etag:
            self.send_header("ETag", etag)
        self.end_headers()
        self.wfile.write(body)

    def signed(self):
        url = urlsplit(self.path)
        params = parse_qs(url.query)
        self.path = url.path
        if (params.get("X-Amz-Credential", [""])[0].startswith("sample/")
                and len(params.get("X-Amz-Signature", [""])[0]) == 64):
            return True
        self.reply(403)
        return False

    def do_GET(self):
        if self.signed():
            item = objects.get(self.path)
            self.reply(200, *item) if item else self.reply(404)

    def do_PUT(self):
        if not self.signed():
            return
        size = int(self.headers["Content-Length"])
        if self.path.endswith(".parquet") and (root / "interrupt").exists():
            self.rfile.read(size // 2)
            (root / "partial-seen").touch()
            while (root / "interrupt").exists():
                time.sleep(0.01)
            return
        body = self.rfile.read(size)
        if len(body) != size:
            return
        previous = objects.get(self.path)
        match = self.headers.get("If-Match")
        if (self.headers.get("If-None-Match") == "*" and previous) or (match and (not previous or match != previous[1])):
            self.reply(412)
            return
        etag = '"' + sha256(body).hexdigest() + '"'
        objects[self.path] = (body, etag)
        self.reply(200, etag=etag)

    def do_DELETE(self):
        if self.signed():
            objects.pop(self.path, None)
            self.reply(204)

    def log_message(self, *_):
        pass

server = HTTPServer(("127.0.0.1", 0), Bucket)
print(server.server_port, flush=True)
server.serve_forever()
