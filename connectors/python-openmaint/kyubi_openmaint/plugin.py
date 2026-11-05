"""CMDBuild 4.0 REST v3 cards and workflow instances, using shared read and durable-delivery services.

No HTTP engine, checkpoint database, vendor writes or assumed work-order schema.
Reference: official CMDBuild 4.0 Webservice Manual, section 4.2.21.
"""
from dataclasses import dataclass
import hashlib
import json
import os
import re
from urllib.parse import urlencode, urlsplit

from kyubi_connector.config import ConnectorConfig, load_config
from kyubi_connector.contract import submission
from kyubi_connector.http import ConnectorError, HttpReader
from kyubi_connector.runtime import Page

CONTRACT = "cmdbuild-4.0-rest-v3"


def _object_pairs(items):
    result = {}
    for key, value in items:
        if key in result:
            raise ValueError("duplicate object field")
        result[key] = value
    return result


def _name(value):
    return isinstance(value, str) and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,127}", value) is not None


@dataclass(frozen=True)
class Profile:
    """One explicit concrete card class per instance/outbox, no credentials stored."""
    connection: ConnectorConfig
    class_name: str
    session_env: str
    page_size: int
    digest: str

    @classmethod
    def load(cls, body):
        if not isinstance(body, bytes) or len(body) > 65536:
            raise ValueError("invalid openMAINT profile size")
        raw = json.loads(body.decode("utf-8"), object_pairs_hook=_object_pairs)
        if not isinstance(raw, dict) or set(raw) != {"version", "api_contract", "connection", "class_name", "session_env", "page_size"}:
            raise ValueError("invalid openMAINT profile shape")
        if type(raw["version"]) is not int or raw["version"] != 1 or raw["api_contract"] != CONTRACT:
            raise ValueError("unsupported openMAINT API contract")
        connection = load_config(json.dumps(raw["connection"], allow_nan=False).encode())
        if connection.plugin not in ADAPTERS or connection.bearer_env is not None:
            raise ValueError("select a supported openMAINT adapter with session authentication")
        if not _name(raw["class_name"]) or connection.resources != (raw["class_name"],):
            raise ValueError("select exactly one concrete resource per profile")
        path = urlsplit(connection.base_url).path
        if not path.endswith("/services/rest/v3/") or any(part in (".", "..") for part in path.split("/")) or "%" in path:
            raise ValueError("base URL must explicitly end in /services/rest/v3/")
        if not isinstance(raw["session_env"], str) or re.fullmatch(r"[A-Z_][A-Z0-9_]{0,127}", raw["session_env"]) is None:
            raise ValueError("invalid session secret reference")
        if type(raw["page_size"]) is not int or not 1 <= raw["page_size"] <= 200:
            raise ValueError("page size must be 1..200")
        canonical = json.dumps(raw, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode()
        return cls(connection, raw["class_name"], raw["session_env"], raw["page_size"], hashlib.sha256(canonical).hexdigest())

    def reader(self, *, environment=None, allow_loopback_http=False, cancel=None):
        """Use a separately provisioned session; expiry fails visibly with no loop."""
        environment = os.environ if environment is None else environment
        token = environment.get(self.session_env)
        if not isinstance(token, str) or not 1 <= len(token) <= 4096 or any(not 33 <= ord(c) <= 126 for c in token):
            raise ValueError("missing or invalid openMAINT session")
        return HttpReader(self.connection.base_url, headers={"CMDBuild-Authorization": token},
                          limits=self.connection.limits, allow_loopback_http=allow_loopback_http, cancel=cancel)


class _Snapshot:
    """Snapshot-only offset adapter. No native revisions or deletion inference.

    Subclasses specify the route, cursor namespace and entity kind.
    """
    query_options = {}
    capabilities = dict(changes="snapshot", pagination="offset", native_revisions=False,
                        explicit_deletions=False, stable_order=False)

    def __init__(self, profile):
        if ADAPTERS.get(profile.connection.plugin) is not type(self):
            raise ValueError("openMAINT profile selects a different adapter")
        self.profile = profile

    def _offset(self, token):
        if token is None:
            return 0
        try:
            value = json.loads(token, object_pairs_hook=_object_pairs)
        except (ValueError, TypeError):
            raise ConnectorError("invalid openMAINT continuation") from None
        if (not isinstance(value, dict) or set(value) != {self.cursor_key, "limit", "offset"}
                or value[self.cursor_key] != self.profile.class_name or type(value["limit"]) is not int
                or value["limit"] != self.profile.page_size or type(value["offset"]) is not int
                or not 0 < value["offset"] <= 2**63-1):
            raise ConnectorError("continuation does not match openMAINT resource/page size")
        return value["offset"]

    def _entity(self, value):
        if (not isinstance(value, dict) or type(value.get("_id")) is not int
                or not 1 <= value["_id"] <= 2**63-1 or value.get("_type") != self.profile.class_name):
            raise ConnectorError("invalid openMAINT entity identity/type")
        return value

    def plan_read(self, token):
        """Pure vendor GET components; the host owns HTTP and credentials."""
        offset = self._offset(token)
        return {"path": self.route.format(self.profile.class_name).split("/"),
                "query": [{"name": name, "value": str(value)} for name, value in
                          {"start": offset, "limit": self.profile.page_size, **self.query_options}.items()]}

    def read_page(self, reader, token):
        """Compatibility runner using the same pure plan and decoder."""
        plan = self.plan_read(token)
        path = "/".join(plan["path"]) + "?" + urlencode([(field["name"], field["value"]) for field in plan["query"]])
        return self.decode_page(reader.get_json(path), token)

    def decode_page(self, body, token):
        """Interpret a supplied response; no HTTP/outbox/WAL ownership."""
        offset = self._offset(token)
        if not isinstance(body, dict) or body.get("success") is not True or not isinstance(body.get("data"), list):
            raise ConnectorError("openMAINT resource response failed or changed schema")
        values = body["data"]
        if len(values) > self.profile.page_size:
            raise ConnectorError("openMAINT page exceeds requested limit")
        for value in values:
            self._entity(value)
        if len({value["_id"] for value in values}) != len(values):
            raise ConnectorError("duplicate openMAINT entity identity within page")
        metadata = body.get("meta", {})
        if not isinstance(metadata, dict):
            raise ConnectorError("invalid openMAINT page metadata")
        total = metadata.get("total")
        next_offset = offset + len(values)
        if total is not None and (type(total) is not int or not 0 <= total <= 2**63-1
                                  or next_offset > total or (not values and offset < total)):
            raise ConnectorError("openMAINT count changed or pagination made no progress")
        if next_offset > 2**63-1:
            raise ConnectorError("openMAINT offset exhausted")
        next_token = None
        # A server may cap page size below our request: short does not mean done.
        # With no count, require an actual empty page before ending traversal.
        if values and (total is None or next_offset < total):
            next_token = json.dumps({self.cursor_key: self.profile.class_name, "limit": self.profile.page_size, "offset": next_offset}, separators=(",", ":"))
        return Page(tuple(values), next_token)

    def encode(self, value):
        """Keep every returned field, with explicit deterministic JSON reserialization.

        This is submitted entity JSON, not the original HTTP response bytes.
        Permission/display metadata changes may also produce a new snapshot.
        """
        self._entity(value)
        try:
            payload = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode("utf-8")
            return submission(scope=self.profile.connection.scope, instance=self.profile.connection.instance,
                              entity_kind=self.entity_prefix + self.profile.class_name, external_id=str(value["_id"]),
                              payload=payload, config_digest=self.profile.digest)
        except (ValueError, TypeError, UnicodeError):
            raise ConnectorError("invalid openMAINT entity encoding") from None


class Cards(_Snapshot):
    """Read concrete card classes."""
    route = "classes/{}/cards"
    cursor_key = "class"
    entity_prefix = "cmdbuild.card."


class ProcessInstances(_Snapshot):
    """Read workflow instances with their vendor status and other returned fields."""
    route = "processes/{}/instances"
    query_options = {"sort": json.dumps([{"property": "_id", "direction": "ASC"}])}
    cursor_key = "process"
    entity_prefix = "cmdbuild.process."


ADAPTERS = {
    "openmaint_v3_cards": Cards,
    "openmaint_v3_process_instances": ProcessInstances,
}
