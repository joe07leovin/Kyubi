"""Pure openMAINT read plugin for the Rust one-shot process host.

Only vendor planning/decoding and the unchanged submission encoder are used.
HTTP, session values, polling, outbox delivery and WAL ownership stay outside.
"""
from importlib.metadata import PackageNotFoundError, version
import json
import sys

from kyubi_connector.contract import _digest, _identity
from .plugin import ADAPTERS, Profile, _object_pairs

# Published process-v1 ceiling and existing connector cursor contract.
PROTOCOL_VERSION = 1
MAX_PROCESS_BYTES = 2_100_000
MAX_CONTINUATION_BYTES = 8192
MAX_PROFILE_BYTES = 65536


def _invalid_constant(_):
    raise ValueError("non-JSON constant")


def _json(body):
    return json.loads(body.decode("utf-8"), object_pairs_hook=_object_pairs,
                      parse_constant=_invalid_constant)


def _hex(value, maximum):
    if (not isinstance(value, str) or len(value) > maximum * 2 or len(value) % 2
            or any(c not in "0123456789abcdef" for c in value)):
        raise ValueError("invalid plugin byte frame")
    return bytes.fromhex(value)


def _profile(params):
    profile = Profile.load(_hex(params["profile_hex"], MAX_PROFILE_BYTES))
    if _digest(params["expected_profile_digest"]) != profile.digest:
        raise ValueError("openMAINT profile changed after review")
    token = params["token"]
    if token is not None and (not isinstance(token, str) or not 1 <= len(token.encode()) <= MAX_CONTINUATION_BYTES
                              or any(ord(c) < 32 or 127 <= ord(c) <= 159 for c in token)):
        raise ValueError("invalid plugin continuation")
    return ADAPTERS[profile.connection.plugin](profile)


def exchange(request):
    """Pure request evaluation. Capability discovery grants no authorization."""
    if (not isinstance(request, dict) or set(request) != {"version", "request_id", "operation", "params"}
            or type(request["version"]) is not int or request["version"] != PROTOCOL_VERSION
            or not isinstance(request["params"], dict)):
        raise ValueError("invalid plugin request")
    _identity(request["request_id"])
    operation, params = request["operation"], request["params"]
    if operation == "describe":
        if params:
            raise ValueError("describe takes no parameters")
        try:
            installed_version = version("kyubi-openmaint")
        except PackageNotFoundError:
            installed_version = "checkout"
        result = {"plugin_id": "openmaint-rest-v3", "plugin_version": installed_version,
                  "capabilities": ["plan_read", "decode_page"]}
    elif operation in ("plan_read", "decode_page"):
        fields = {"profile_hex", "expected_profile_digest", "token"}
        if operation == "decode_page":
            fields.add("response_hex")
        if set(params) != fields:
            raise ValueError("invalid openMAINT read parameters")
        plugin = _profile(params)
        if operation == "plan_read":
            result = plugin.plan_read(params["token"])
        else:
            body = _json(_hex(params["response_hex"], plugin.profile.connection.limits.response_bytes))
            page = plugin.decode_page(body, params["token"])
            result = {"submissions": [plugin.encode(entity) for entity in page.entities],
                      "next_token": page.next_token}
    else:
        raise ValueError("unsupported read plugin operation")
    return {"version": PROTOCOL_VERSION, "request_id": request["request_id"],
            "operation": operation, "result": result}


def main(input_stream=None, output_stream=None, error_stream=None):
    """One bounded exchange. Fixed failure text contains no source/secret data."""
    input_stream = sys.stdin.buffer if input_stream is None else input_stream
    output_stream = sys.stdout.buffer if output_stream is None else output_stream
    error_stream = sys.stderr if error_stream is None else error_stream
    try:
        body = input_stream.read(MAX_PROCESS_BYTES + 1)
        if len(body) > MAX_PROCESS_BYTES:
            raise ValueError("plugin request exceeds wire ceiling")
        reply = exchange(_json(body))
        encoded = json.dumps(reply, sort_keys=True, separators=(",", ":"),
                             ensure_ascii=False, allow_nan=False).encode("utf-8")
        if len(encoded) > MAX_PROCESS_BYTES:
            raise ValueError("plugin reply exceeds wire ceiling")
        output_stream.write(encoded)
        output_stream.flush()
        return 0
    except Exception:
        error_stream.write("openMAINT read plugin failed\n")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
