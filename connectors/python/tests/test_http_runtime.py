"""Actual loopback HTTP fixtures, deliberately incompatible vendor contracts."""
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import threading
import time
import unittest
from urllib.parse import parse_qs, urlsplit

from selvedge_connector.http import HttpReader, Limits, ConnectorError, Cancelled
from selvedge_connector.runtime import Page, poll_pages
from fixture_plugins import OffsetCmms, CursorBusiness


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *_):
        pass

    def handle(self):
        try:
            super().handle()
        except (ConnectionResetError, BrokenPipeError):
            pass

    def do_GET(self):
        path = urlsplit(self.path)
        self.server.calls.append(path.path)
        if self.headers.get("Authorization") != "Bearer fixture-only":
            self.reply(401, {})
        elif path.path == "/work-orders":
            offset = int(parse_qs(path.query)["offset"][0])
            self.reply(200, {"rows": [{"id": n, "version": 1, "status": "Open"} for n in range(offset, min(offset + 2, 3))], "total": 3})
        elif path.path == "/purchase-orders":
            token = parse_qs(path.query).get("after", [None])[0]
            self.reply(200, {"data": [{"key": "PO-a" if token is None else "PO-b", "etag": "r1"}], "next": "page-two" if token is None else None})
        elif path.path == "/rate":
            self.server.rate += 1
            self.reply(429 if self.server.rate == 1 else 200, {}, {"Retry-After": "0"})
        elif path.path == "/forever":
            self.reply(503, {}, {"Retry-After": "0"})
        elif path.path == "/wait":
            self.reply(429, {}, {"Retry-After": "1"})
        elif path.path == "/too-long":
            self.reply(429, {}, {"Retry-After": "999999"})
        elif path.path == "/redirect":
            self.reply(302, {}, {"Location": "http://localhost:9/secret"})
        elif path.path == "/malformed":
            self.reply(200, b"not json")
        elif path.path == "/large":
            self.reply(200, {"body": "x" * 1000})
        elif path.path == "/drip":
            try:
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", "100")
                self.send_header("Connection", "close")
                self.end_headers()
                for _ in range(100):
                    self.wfile.write(b" ")
                    self.wfile.flush()
                    if self.server.release.wait(0.02):
                        break
            except (BrokenPipeError, ConnectionResetError):
                pass
        elif path.path == "/hang":
            self.server.release.wait(3)
        else:
            self.reply(200, {"wrong": []})

    def reply(self, status, value, headers=None):
        body = value if isinstance(value, bytes) else json.dumps(value).encode()
        try:
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            for key, value in (headers or {}).items():
                self.send_header(key, value)
            self.end_headers()
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass


class HttpTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        cls.server.daemon_threads = True
        cls.server.calls = []
        cls.server.rate = 0
        cls.server.release = threading.Event()
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.base = "http://127.0.0.1:%d/" % cls.server.server_port

    @classmethod
    def tearDownClass(cls):
        cls.server.release.set()
        cls.server.shutdown()
        cls.server.server_close()
        cls.thread.join(2)

    def reader(self, **kwargs):
        reader = HttpReader(self.base, headers={"Authorization": "Bearer fixture-only"},
                            allow_loopback_http=True, **kwargs)
        self.addCleanup(reader.close)
        return reader

    def test_two_incompatible_plugins_same_runtime(self):
        cmms = [row for page in poll_pages(OffsetCmms(), self.reader()) for row in page.entities]
        business = [row for page in poll_pages(CursorBusiness(), self.reader()) for row in page.entities]
        self.assertEqual([row["id"] for row in cmms], [0, 1, 2])
        self.assertEqual([row["key"] for row in business], ["PO-a", "PO-b"])
        self.assertNotIn("id", business[0])

    def test_retry_limits_auth_schema_and_response_bound(self):
        self.assertEqual(self.reader().get_json("rate"), {})
        for path in ("forever", "too-long", "redirect", "malformed"):
            with self.subTest(path=path), self.assertRaises(ConnectorError):
                self.reader(limits=Limits(attempts=2)).get_json(path)
        with self.assertRaises(ConnectorError):
            self.reader(limits=Limits(response_bytes=30)).get_json("large")
        reader = HttpReader(self.base, allow_loopback_http=True)
        self.addCleanup(reader.close)
        before = self.server.calls.count("/work-orders")
        with self.assertRaisesRegex(ConnectorError, "authentication"):
            reader.get_json("work-orders")
        self.assertEqual(self.server.calls.count("/work-orders"), before + 1)
        with self.assertRaisesRegex(ConnectorError, "invalid offset"):
            list(poll_pages(OffsetCmms(), self.reader_at_wrong_path()))

    def reader_at_wrong_path(self):
        reader = self.reader()
        reader.base_url += "wrong/"
        return reader

    def test_cross_origin_refused_before_network(self):
        reader = self.reader()
        for path in ("http://localhost:9/", "//example.com/", "http://user:password@127.0.0.1/", "/x#fragment"):
            with self.assertRaises(ConnectorError):
                reader.get_json(path)
        with self.assertRaises(ValueError):
            HttpReader("http://example.com", allow_loopback_http=True)

    def test_cancel_retry_and_hung_headers_are_bounded(self):
        cancel = threading.Event()
        reader = self.reader(cancel=cancel)
        timer = threading.Timer(0.05, cancel.set)
        timer.start()
        start = time.monotonic()
        with self.assertRaises(Cancelled):
            reader.get_json("wait")
        timer.join()
        self.assertLess(time.monotonic() - start, 0.8)
        start = time.monotonic()
        with self.assertRaises(ConnectorError):
            self.reader(limits=Limits(timeout_s=0.1, attempts=1)).get_json("hang")
        self.assertLess(time.monotonic() - start, 0.8)
        start = time.monotonic()
        with self.assertRaises(ConnectorError):
            self.reader(limits=Limits(timeout_s=0.1, attempts=1)).get_json("drip")
        self.assertLess(time.monotonic() - start, 0.8)
        # A failed/cancelled instance does not cancel another instance.
        self.assertEqual(len(list(poll_pages(CursorBusiness(), self.reader()))), 2)

    def test_runtime_no_progress_page_limit_and_empty_idle(self):
        class Repeated:
            def read_page(self, reader, token):
                return Page((), "same")
        with self.assertRaisesRegex(ConnectorError, "repeated"):
            list(poll_pages(Repeated(), self.reader()))
        with self.assertRaisesRegex(ConnectorError, "budget"):
            list(poll_pages(CursorBusiness(), self.reader(), max_pages=1))
        class Empty:
            def read_page(self, reader, token):
                return Page((), None)
        self.assertEqual(list(poll_pages(Empty(), self.reader())), [Page((), None)])
        with self.assertRaises(ConnectorError):
            Page(tuple(range(501)), None)


if __name__ == "__main__":
    unittest.main()
