"""Versioned per-instance configuration; credentials are environment references."""
from dataclasses import dataclass
import hashlib
import json
import os
import re
from urllib.parse import urlsplit
from .contract import _identity
from .http import Limits


@dataclass(frozen=True)
class ConnectorConfig:
    """Resolved profile metadata; contains no secret values or executable code."""
    scope: str
    instance: str
    plugin: str
    base_url: str
    resources: tuple[str, ...]
    poll_seconds: int
    bearer_env: str | None
    limits: Limits
    digest: str

    def credential_headers(self, environment=None):
        """Resolve credentials at startup; never include their values in errors."""
        if self.bearer_env is None:
            return {}
        env = os.environ if environment is None else environment
        value = env.get(self.bearer_env)
        if not value or not isinstance(value, str) or any(c in value for c in "\r\n"):
            raise ValueError("missing or invalid connector secret")
        return {"Authorization": "Bearer " + value}


def load_config(body):
    """Parse a bounded strict profile; plugin name is a registry key, not a path.

    The future host must bind this scope/instance to persisted checkpoint state.
    This parser does not activate a worker or provide lifecycle/audit evidence.
    """
    if not isinstance(body, bytes) or len(body) > 65536:
        raise ValueError("invalid configuration size")
    def pairs(items):
        value = {}
        for key, item in items:
            if key in value:
                raise ValueError("duplicate configuration field")
            value[key] = item
        return value
    value = json.loads(body.decode("utf-8"), object_pairs_hook=pairs)
    required = {"version", "scope", "instance", "plugin", "base_url", "resources", "poll_seconds", "bearer_env", "limits"}
    if not isinstance(value, dict) or set(value) != required or type(value["version"]) is not int or value["version"] != 1:
        raise ValueError("unsupported configuration shape/version")
    for key in ("scope", "instance"):
        _identity(value[key])
    if not isinstance(value["plugin"], str) or not re.fullmatch(r"[a-z][a-z0-9_-]{0,63}", value["plugin"]):
        raise ValueError("invalid plugin registry name")
    if not isinstance(value["base_url"], str) or len(value["base_url"]) > 8192:
        raise ValueError("invalid API URL")
    parsed = urlsplit(value["base_url"])
    if parsed.scheme not in ("https", "http") or not parsed.hostname or parsed.username or parsed.password or parsed.query or parsed.fragment:
        raise ValueError("invalid API URL")
    if type(value["poll_seconds"]) is not int or not 1 <= value["poll_seconds"] <= 86400:
        raise ValueError("invalid polling interval")
    resources = value["resources"]
    if not isinstance(resources, list) or not 1 <= len(resources) <= 32 or any(not isinstance(x, str) for x in resources):
        raise ValueError("invalid resources")
    if len(set(resources)) != len(resources):
        raise ValueError("duplicate resources")
    for resource in resources:
        _identity(resource)
    secret = value["bearer_env"]
    if secret is not None and (not isinstance(secret, str) or not re.fullmatch(r"[A-Z_][A-Z0-9_]{0,127}", secret)):
        raise ValueError("invalid secret reference")
    raw_limits = value["limits"]
    if not isinstance(raw_limits, dict) or set(raw_limits) - {"timeout_s", "response_bytes", "attempts", "retry_delay_s", "request_target_bytes"}:
        raise ValueError("invalid HTTP limits")
    for name, limit in raw_limits.items():
        expected = (int, float) if name in ("timeout_s", "retry_delay_s") else (int,)
        if type(limit) not in expected:
            raise ValueError("invalid HTTP limit type")
    limits = Limits(**raw_limits)
    canonical = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode()
    return ConnectorConfig(value["scope"], value["instance"], value["plugin"], value["base_url"],
                           tuple(resources), value["poll_seconds"], secret, limits,
                           hashlib.sha256(canonical).hexdigest())
