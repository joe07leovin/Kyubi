# Configurable JSON flows

Kyubi keeps two connection choices: generic endpoints configured without plugin
code, and vendor plugins for specialized protocols, schemas or SDKs. Both use
the same Rust host. HTTP listeners/polling, plugin hosting, delivery migration,
flow activation and TUI editing are still being built.

## Implemented first slice

`kyubi-ingest-json::mapping::JsonMapping` compiles a pure version-one projection.
It has no HTTP calls, scripting, credential access, scheduling or WAL writer.
The host can reuse it for reviewed inbound projections and outbound formatting.
It does not itself enforce sealed-source provenance or activate a flow.

```json
{
  "version": 1,
  "fields": [
    {"from": "/customer/number", "to": "/identity/id", "required": true, "kind": "string"},
    {"from": "/lines/0/quantity", "to": "/quantity", "required": true, "kind": "number"},
    {"from": "/description", "to": "/details/description", "required": false, "kind": "string"}
  ]
}
```

Input paths are JSON pointers: an empty pointer selects the whole document;
`~0` means a literal tilde and `~1` a literal slash. Array selection is supported
on input. Output pointers build nested objects; array construction is not yet
supported. Output root replacement and overlapping destinations are refused.

Kinds are any, string, number, boolean, object, array and null. Missing required
values fail the projection; missing optional values are omitted. Explicit null
is present and must satisfy its declared kind. There are no implicit string /
number conversions. Duplicate keys, including inside nested objects, are refused.

Deployment composition supplies nonzero document-byte, rule-count and path-depth
budgets. Document bytes are also capped by the existing business payload ceiling.
Repeated selections are charged before copying values; final output serialization
is bounded as well. Diagnostics do not echo source fields or credentials.

Integer values retain signed/unsigned 64-bit precision. Decimal numbers currently
use serde_json's floating representation; exact-decimal transformation is not
qualified. Submitted source bytes remain unchanged. Projection output is a
derived document, not replacement source evidence or a new authoritative revision.

The compiled mapping exposes SHA-256 of its exact configuration bytes. This
identifies the mapping revision, not an authorization capability. Future flow
activation must also bind limits, connection/plugin revisions and reviewed
identity/ontology mappings. Inbound identity extraction is a separate pending
contract; it must preserve the original submitted payload and revision semantics.

Publishing transformed JSON does not authorize a business mutation. Work-order
and other business actions still require the audited command path, independent
approval, resource ownership, expiry and normal-source readback.
