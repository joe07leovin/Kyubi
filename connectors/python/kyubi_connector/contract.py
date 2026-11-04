"""Language-neutral v1 submission producer. Does not claim durable acceptance."""
import hashlib
import json
import struct
import unicodedata

MAX_PAYLOAD = 1_048_576


def _frame(value):
    return struct.pack(">Q", len(value)) + value


def _identity(value):
    if not isinstance(value, str) or not 1 <= len(value.encode("utf-8")) <= 512:
        raise ValueError("invalid identity length")
    if any(unicodedata.category(c) == "Cc" for c in value):
        raise ValueError("control character in identity")
    return value


def _digest(value):
    if not isinstance(value, str) or len(value) != 64 or any(c not in "0123456789abcdef" for c in value):
        raise ValueError("invalid lowercase digest")
    return value


def submission(*, scope, instance, entity_kind, external_id, payload,
               config_digest, revision=None, source_updated_at_ms=None,
               operation="upsert", payload_kind="json"):
    """Native revision or explicit content fallback; preserve submitted bytes.

    Source timestamps and configuration are attribution, not source revisions.
    Use operation='deleted' only with explicit vendor deletion evidence.
    """
    if not isinstance(payload, bytes) or len(payload) > MAX_PAYLOAD:
        raise ValueError("invalid or oversized payload")
    if operation not in ("upsert", "deleted") or payload_kind not in ("json", "bytes"):
        raise ValueError("unsupported vocabulary")
    if source_updated_at_ms is not None and (type(source_updated_at_ms) is not int or not -(2**63) <= source_updated_at_ms < 2**63):
        raise ValueError("invalid source timestamp")
    if payload_kind == "json":
        json.loads(payload.decode("utf-8"), parse_constant=lambda _: (_ for _ in ()).throw(ValueError("non-JSON constant")))
    fields = dict(scope=_identity(scope), instance=_identity(instance),
                  entity_kind=_identity(entity_kind), external_id=_identity(external_id))
    source_revision = ({"strategy": "content_sha256", "value": hashlib.sha256(payload).hexdigest()}
                       if revision is None else {"strategy": "native", "value": _identity(revision)})
    content = hashlib.sha256(b"\x73elvedge/business-content/v1\0" +
                            bytes([int(operation == "deleted"), int(payload_kind == "bytes")]) + _frame(payload)).hexdigest()
    return dict(version=1, **fields, revision=source_revision,
                config_digest=_digest(config_digest), source_updated_at_ms=source_updated_at_ms,
                operation=operation, payload_kind=payload_kind,
                payload_hex=payload.hex(), content_digest=content)


def identity_digest(value):
    """Reference identity encoding for conformance, not WAL canonical encoding."""
    framed = b"".join(_frame(_identity(value[key]).encode("utf-8"))
                      for key in ("scope", "instance", "entity_kind", "external_id"))
    revision = value["revision"]
    if revision["strategy"] == "native":
        tail = b"\0" + _frame(_identity(revision["value"]).encode("utf-8"))
    elif revision["strategy"] == "content_sha256":
        tail = b"\1" + _frame(bytes.fromhex(_digest(revision["value"])))
    else:
        raise ValueError("unsupported revision")
    return hashlib.sha256(b"\x73elvedge/business-identity/v1\0" + framed + tail).hexdigest()
