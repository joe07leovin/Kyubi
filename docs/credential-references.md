# Installed-source credential references

Credential-aware installed packages use opt-in manifest-v2/source-v4. Existing
source-v3 PLC4X packages and business-v1 remain unchanged. This provides bounded
username/password/token delivery, not certificate preparation, a vault, a sandbox or new
device-write permission. See [ADR0039](adr/0039-installed-source-credential-delivery.md)
and task 006.

## Operator workflow

Install a reviewed package using `kyubi adapters`. Generate or export a complete
candidate using `kyubi connections template` / `export`; enter `env:NAME` in each
declared credential field. Configure that variable in the environment of the
collector session/service using your deployment's secret-management process.
Do not put the value in the candidate, endpoint, runtime arguments or package.

```text
kyubi connections review sources.toml
kyubi connections test sources.toml --trust-runtime
kyubi connections apply sources.toml --confirm <review-digest> --trust-runtime
kyubi run
kyubi read --last 20
kyubi verify
```

Review displays the reference, purpose and bound with the value hidden. Review
does not resolve a secret or start code; it rejects unregistered providers before
accepting the candidate. Test/apply capture only declared values;
missing, empty, unsupported-provider or oversized values fail with reference-named errors that never include the resolved value.
Failed readiness preserves the stored revision. Apply uses the existing exact
candidate/package/runtime checks and bundle CAS/audit. Configured is not live.

Collector startup captures a snapshot. Reconnect reuses it; a new explicit
test/apply operation or collector restart captures provider rotation. Changing
an endpoint's accepted credential can therefore produce a visible authentication
failure until restart. There is no silent provider fallback or retry with another
credential. `env:` names are nonempty ASCII letters/digits/underscores; your shell
may impose further naming rules. File, keychain and vault providers are not supported
by this initial implementation.

```mermaid
flowchart LR
    CONFIG[Reviewed settings: references only] --> HOST[Verified Rust source host]
    ENV[Parent environment] --> RESOLVER[Shared bounded credential resolver]
    RESOLVER --> SNAPSHOT[Transient startup snapshot]
    SNAPSHOT --> HOST
    HOST -->|verify describe then private bounded open frame| ADAPTER[Trusted source-v4 adapter]
    ADAPTER -->|adapter-owned authentication| ENDPOINT[Source endpoint]
    HOST --> WAL[Existing observations and lifecycle evidence]
    RESOLVER --> NATIVE[Business ingress token reference]
    RESOLVER --> MQTT[Kokonoe username/password references]
    RESOLVER --> GATEWAY[Gateway broker username/password references]
```

The pipe is private local IPC, not network encryption. The adapter owns protocol
authentication and transport validation. Certificate trust actions, mTLS and
private-key handoff are outside this credential feature. Nothing auto-trusts a
peer or changes the existing certificate profiles.

## Package author contract

Use `format_version = 2`, `contract = "source-v4"` and signal resources. Add a
credential requirement for every Reference setup field. Each requirement names
`field`, `purpose` (`username`, `password` or `token`) and required positive `value_max_bytes`.
The matching setup field owns required/optional behavior and reference-input size.
No resolved-value default is supplied by the host. The value allowance must fit
the source's captured request-frame budget; the complete escaped frame is checked
independently before any pipe write. Manifest document limits bound metadata.

All correlated source-v4 requests/replies use wire version four. Describe returns
the exact ordered `credentials` declarations in addition to the pinned identity,
version, capabilities and protocol list. A mismatch ends the session before any
credential is sent. Open preserves reference-only settings/channels and adds a
separate `credentials` map keyed by declared field ID. Absent optional references
produce no value entry. No credential is sent in describe, browse, read, close,
argv or the child's environment. Reject unknown fields/versions, keep stdout
protocol-only and return fixed authentication/failure classes without echoing values.

Existing v1 serialized manifests/replies omit the new empty declaration field.
Old packages are not upgraded, rewritten or given a different open shape. Old
readers explicitly reject unsupported v2 packages. Collection bundle and raw WAL
encodings, native source origins and business-v1 representation are unchanged.

## Security and evidence limits

References/package identity/policy bind the review and source origin; plaintext
values and unkeyed password hashes do not. Environment lookup cannot prove a
durable credential version or rotation history. Kokonoe and gateway broker login and native JSON ingress use the injected provider too. Ingress uses `token = "env:NAME"`; token format, authorization and durable receipts are unchanged. Retired secret-file and environment-variable-name fields have no aliases.

Rust-owned secret values, partial encoded output, replaced growth allocations and
private frames clear on drop using the existing locked zeroize primitive. This
does not guarantee erasure of OS/runtime copies or prevent explicitly trusted
local adapter code from disclosing a secret. No credential store or service is
introduced. Source ingress remains read-only; commands retain their separate
approval, ownership, expiry and independent-readback path.

The scoped native rehearsal and failure evidence are in story R401–R408. Its
HTTP endpoint and credential-aware package are disposable loopback conformance
fixtures, not production TLS/PLC authentication qualification. Diagram source and
relative links checked; rendered preview not inspected.

## Resolver registration

Composition constructs `kyubi_security::credentials::Resolver::environment()` and
injects the `CredentialProvider` port into callers. The resolver validates the
reference scheme and provider-specific name without resolving during validation;
unknown schemes, empty names and plaintext are refused. A registered provider
adds a scheme without a consumer change. Only the environment provider ships;
there is no file, vault, keychain or cloud provider and no fallback.

The native OPC UA package also uses source-v4 private Open. Its login fields are
optional as a pair; plaintext is never substituted into its settings. Certificate
and private-key paths keep their existing certificate-specific semantics.

| Consumer | Reference fields |
|---|---|
| Kokonoe `[kokonoe.credentials]` | `username = "env:MQTT_USER"`, `password = "env:MQTT_PASSWORD"` |
| Gateway broker configuration | `username = "env:GATEWAY_USER"`, `password = "env:GATEWAY_PASSWORD"` |
| Business ingress JSON profile | `"token": "env:BUSINESS_TOKEN"` |
| Installed source | Fields declared in the pinned package manifest; native OPC UA declares `username` and `password` |

The gateway's separate `gateway_user` remains its policy/ACL principal name,
not the broker credential value. Review and describe retain references; they do
not resolve or expose the login values.
