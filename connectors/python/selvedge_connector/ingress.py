"""Authenticated loopback client; submission retries are owned by the outbox."""
import http.client
import json
import socket
import threading
from urllib.parse import urlsplit
from .outbox import OutboxError


class IngressClient:
    def __init__(self, base_url, *, token, timeout_s=5):
        parsed = urlsplit(base_url)
        if (parsed.scheme != "http" or parsed.hostname not in ("127.0.0.1", "::1")
                or parsed.username or parsed.password or parsed.query or parsed.fragment
                or parsed.path not in ("", "/")):
            raise ValueError("ingress must be explicit numeric loopback HTTP origin")
        if not isinstance(token, str) or not 32 <= len(token) <= 256 or any(not 33 <= ord(c) <= 126 for c in token):
            raise ValueError("invalid ingress credential")
        if type(timeout_s) not in (int, float) or not 0.05 <= timeout_s <= 30:
            raise ValueError("invalid ingress timeout")
        self.host, self.port, self.timeout, self.token = parsed.hostname, parsed.port or 80, timeout_s, token

    def send(self, body):
        if not isinstance(body, bytes) or len(body) > 2_100_000:
            raise OutboxError("submission exceeds wire limit")
        connection = http.client.HTTPConnection(self.host, self.port, timeout=self.timeout)
        watchdog = None
        try:
            connection.connect()
            active_socket = connection.sock
            def interrupt():
                try:
                    active_socket.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
            watchdog = threading.Timer(self.timeout, interrupt)
            watchdog.daemon = True
            watchdog.start()
            connection.request("POST", "/business/v1/observations", body=body,
                               headers={"Authorization": "Bearer " + self.token, "Content-Type": "application/json"})
            response = connection.getresponse()
            if response.status not in (200, 201):
                raise OutboxError("business ingress refused submission (HTTP %d)" % response.status)
            data = response.read(8193)
            if len(data) > 8192:
                raise OutboxError("ingress receipt exceeds bound")
            return json.loads(data.decode("utf-8"))
        except (OSError, http.client.HTTPException, ValueError):
            raise OutboxError("ingress unavailable or invalid receipt; retained page must be retried") from None
        finally:
            if watchdog is not None:
                watchdog.cancel()
            connection.close()
