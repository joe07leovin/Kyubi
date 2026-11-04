"""Bounded same-origin HTTP reads; no vendor URLs, pagination or write calls."""
import http.client
import json
import socket
import threading
import time
from dataclasses import dataclass
from urllib.parse import urlsplit, urljoin
from email.utils import parsedate_to_datetime


class ConnectorError(Exception):
    """Redacted operational failure; response bodies/tokens never enter errors."""


class Cancelled(ConnectorError):
    """Connector cancellation requested."""


@dataclass(frozen=True)
class Limits:
    """Per-instance hard limits; validation cannot disable TLS verification."""
    timeout_s: float = 5
    response_bytes: int = 1_048_576
    attempts: int = 3
    retry_delay_s: float = 2
    request_target_bytes: int = 8192

    def __post_init__(self):
        if (type(self.timeout_s) not in (int, float) or type(self.retry_delay_s) not in (int, float)
                or any(type(value) is not int for value in (self.response_bytes, self.attempts, self.request_target_bytes))):
            raise ValueError("invalid HTTP limit type")
        if not (0.05 <= self.timeout_s <= 30 and 1 <= self.response_bytes <= 4_194_304
                and 1 <= self.attempts <= 5 and 0 <= self.retry_delay_s <= 30
                and 1 <= self.request_target_bytes <= 16384):
            raise ValueError("HTTP limits outside allowed bounds")


class HttpReader:
    """One connection pool slot per instance; GET only and no redirects.

    cancellation interrupts retry waits immediately. In-flight connect/read ends
    within at most connect timeout plus request timeout per attempt; response reads also check cancellation
    and a monotonic whole-response deadline. A client is owned by one worker.
    """
    def __init__(self, base_url, *, headers=None, limits=None, allow_loopback_http=False, cancel=None):
        base = urlsplit(base_url)
        if base.username or base.password or base.query or base.fragment or not base.hostname:
            raise ValueError("invalid base URL")
        if base.scheme != "https" and not (base.scheme == "http" and allow_loopback_http
                                             and base.hostname in ("127.0.0.1", "::1", "localhost")):
            raise ValueError("HTTPS required outside explicit loopback fixture")
        self.base_url = base_url.rstrip("/") + "/"
        self.origin = (base.scheme, base.hostname, base.port or (443 if base.scheme == "https" else 80))
        self.headers = dict(headers or {})
        # Reject header injection and overrides of authority/HTTP framing.
        for key, value in self.headers.items():
            if (not isinstance(key, str) or not isinstance(value, str)
                    or key.lower() in ("host", "content-length", "transfer-encoding", "connection")
                    or any(c in key + value for c in "\r\n")):
                raise ValueError("invalid credential/header configuration")
        self.limits = limits or Limits()
        self.cancel = cancel if cancel is not None else threading.Event()
        self._connection = None

    def close(self):
        """Release this instance's pooled connection."""
        if self._connection is not None:
            self._connection.close()
            self._connection = None

    def check_cancelled(self):
        if self.cancel.is_set():
            raise Cancelled("connector cancelled")

    def _target(self, path):
        parsed = urlsplit(urljoin(self.base_url, path))
        origin = (parsed.scheme, parsed.hostname, parsed.port or (443 if parsed.scheme == "https" else 80))
        if parsed.username or parsed.password or parsed.fragment or origin != self.origin:
            raise ConnectorError("cross-origin or invalid request target refused")
        target = parsed.path or "/"
        if parsed.query:
            target += "?" + parsed.query
        if len(target.encode("utf-8")) > self.limits.request_target_bytes:
            raise ConnectorError("request target exceeds limit")
        return target

    def _delay(self, header, attempt):
        delay = min(self.limits.retry_delay_s, 0.1 * 2 ** attempt)
        if header:
            try:
                delay = float(header)
            except ValueError:
                try:
                    delay = parsedate_to_datetime(header).timestamp() - time.time()
                except (ValueError, TypeError, OverflowError):
                    pass
        # Never retry earlier than a server-requested delay beyond our budget.
        if not 0 <= delay <= self.limits.retry_delay_s:
            raise ConnectorError("retry delay exceeds configured budget")
        if self.cancel.wait(delay):
            raise Cancelled("connector cancelled")

    def get_json(self, path):
        """Read bounded JSON. Retry transient safe reads, never auth/schema errors."""
        target = self._target(path)
        for attempt in range(self.limits.attempts):
            self.check_cancelled()
            retry_after = None
            watchdog = None
            try:
                if self._connection is None:
                    factory = http.client.HTTPSConnection if self.origin[0] == "https" else http.client.HTTPConnection
                    self._connection = factory(self.origin[1], self.origin[2], timeout=self.limits.timeout_s)
                if self._connection.sock is None:
                    self._connection.connect()
                self.check_cancelled()
                active_socket = self._connection.sock
                def interrupt(active_socket=active_socket):
                    try:
                        if active_socket is not None:
                            active_socket.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass
                watchdog = threading.Timer(self.limits.timeout_s, interrupt)
                watchdog.daemon = True
                watchdog.start()
                deadline = time.monotonic() + self.limits.timeout_s
                self._connection.request("GET", target, headers={"Accept": "application/json", **self.headers})
                response = self._connection.getresponse()
                status = response.status
                if status in (429, 502, 503, 504):
                    retry_after = response.getheader("Retry-After")
                    self.close()
                elif status != 200:
                    self.close()
                    raise ConnectorError("authentication refused" if status in (401, 403) else "HTTP read refused")
                else:
                    content_type = response.getheader("Content-Type", "").split(";", 1)[0].strip().lower()
                    if content_type != "application/json" and not content_type.endswith("+json"):
                        self.close()
                        raise ConnectorError("expected JSON response")
                    body = bytearray()
                    while True:
                        self.check_cancelled()
                        remaining = deadline - time.monotonic()
                        if remaining <= 0:
                            raise ConnectorError("HTTP response deadline exceeded")
                        if self._connection.sock is not None:
                            self._connection.sock.settimeout(remaining)
                        chunk = response.read1(min(65536, self.limits.response_bytes + 1 - len(body)))
                        if not chunk:
                            break
                        body.extend(chunk)
                        if len(body) > self.limits.response_bytes:
                            raise ConnectorError("HTTP response exceeds limit")
                    try:
                        return json.loads(bytes(body).decode("utf-8"), parse_constant=_invalid_constant)
                    except (ValueError, UnicodeError, RecursionError):
                        raise ConnectorError("malformed JSON response") from None
            except (OSError, http.client.HTTPException):
                self.close()
            except ConnectorError:
                self.close()
                raise
            finally:
                if watchdog is not None:
                    watchdog.cancel()
            if attempt + 1 == self.limits.attempts:
                raise ConnectorError("HTTP retry budget exhausted")
            self._delay(retry_after, attempt)
        raise ConnectorError("HTTP retry budget exhausted")


def _invalid_constant(_):
    raise ValueError("non-JSON constant")
