"""Disposable loopback S3 simulator: signed path-style object GET/PUT/DELETE with ETags and
conditional writes (If-None-Match: *, If-Match), bucket HEAD, and ListObjectsV2 with
continuation tokens. Every PUT's condition is appended to <root>/wire.log. With <root>/ignore
present it ignores conditions, as a store without conditional writes would. With
<root>/refuse-token present it answers a listing that carries a continuation token with 400
(InvalidArgument), as a bucket does for a token it did not give or that has expired.

A simulator, not S3: what it shows about a real bucket (AWS, MinIO) stays assumed until a test
runs against one.
"""
from email.utils import formatdate
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import sys
import time
from urllib.parse import urlsplit, parse_qs, unquote
from xml.sax.saxutils import escape

root = Path(sys.argv[1])
objects = {}


class Bucket(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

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
        self.params = parse_qs(url.query)
        self.path = unquote(url.path)
        if (self.params.get("X-Amz-Credential", [""])[0].startswith("sample/")
                and len(self.params.get("X-Amz-Signature", [""])[0]) == 64):
            return True
        self.reply(403)
        return False

    def do_HEAD(self):
        if self.signed():
            self.reply(200)

    def do_GET(self):
        if not self.signed():
            return
        if self.params.get("list-type") == ["2"]:
            bucket = "/" + self.path.strip("/").split("/")[0] + "/"
            prefix = self.params.get("prefix", [""])[0]
            after = self.params.get("continuation-token", [""])[0]
            if after and (root / "refuse-token").exists():
                self.reply(400, b"<Error><Code>InvalidArgument</Code></Error>")
                return
            keys = int(self.params.get("max-keys", ["1000"])[0])
            names = sorted(k[len(bucket):] for k in objects
                           if k.startswith(bucket) and k[len(bucket):].startswith(prefix)
                           and k[len(bucket):] > after)
            page, more = names[:keys], len(names) > keys
            body = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult>"
            for name in page:
                data, _, at = objects[bucket + name]
                stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(at))
                body += (f"<Contents><Key>{escape(name)}</Key><LastModified>{stamp}</LastModified>"
                         f"<Size>{len(data)}</Size></Contents>")
            if more:
                body += f"<NextContinuationToken>{escape(page[-1])}</NextContinuationToken>"
            body += "</ListBucketResult>"
            self.reply(200, body.encode())
            return
        item = objects.get(self.path)
        self.reply(200, item[0], item[1]) if item else self.reply(404)

    def do_PUT(self):
        if not self.signed():
            return
        size = int(self.headers["Content-Length"])
        body = self.rfile.read(size)
        previous = objects.get(self.path)
        none_match = self.headers.get("If-None-Match")
        match = self.headers.get("If-Match")
        with open(root / "wire.log", "a") as log:
            log.write(f"{self.path}\t{none_match or ''}\t{match or ''}\n")
        if not (root / "ignore").exists() and (
                (none_match == "*" and previous) or (match and (not previous or match != previous[1]))):
            self.reply(412)
            return
        etag = '"' + sha256(body + str(time.time_ns()).encode()).hexdigest() + '"'
        objects[self.path] = (body, etag, time.time())
        self.reply(200, etag=etag)

    def do_DELETE(self):
        if self.signed():
            objects.pop(self.path, None)
            self.reply(204)

    def log_message(self, *_):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Bucket)
print(server.server_port, flush=True)
server.serve_forever()
