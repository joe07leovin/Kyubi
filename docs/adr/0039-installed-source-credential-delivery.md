# ADR 0039 — Explicit credential delivery for installed read sources

Status: Accepted for implementation by Joe Leovin, 2026-11-09: “approved” in response to the explicit r4 + ADR0039 question at 74d9feb. Approved r4 scope implemented and verified; evidence and qualification limits are in story R401–R408.
Amends [0037](0037-installed-adapters-and-context-models.md) only for opt-in
manifest/source contract versions and [0031](0031-shared-certificate-preparation.md)
for shared credential-provider ownership; does not replace certificate semantics.
Story: 014 r4.
Technical design: 014 r4.
This proposal authorizes no implementation by itself.

## Context

At a59ae46, installed source-v1 packages collect through the normal collector,
but Reference settings/preparation are explicitly refused. Source-v1 Open has
reference-only settings and channels; substituting plaintext into those settings
breaks schema validation and risks persistent disclosure. Existing child argv is
reviewable and its environment deliberately cleared. Environment secret lookup
exists in native adapters but is not a shared installed-source provider.

## Decision

1. Keep source-v1/business-v1 and existing package identities/bytes unchanged.
   Add opt-in manifest-v2/source-v2 for credential-aware read sources. The new
   manifest declares bounded password/token fields referring to existing Reference
   setup fields. Source-v2 Open carries a separate transient credential map.
   Version, identity and declarations are verified before any delivery; mismatches
   terminate the child, never downgrade or inject secrets into an old open shape.
2. Core owns protocol-neutral reference/provider/value contracts; kyubi-security
   owns the initial bounded environment provider. Only explicit env:NAME references
   are supported initially. Do not introduce a vault, keychain service or arbitrary
   secret-file provider. Native JSON ingress uses the same resolver through a
   compatibility adapter preserving token_env and existing limits.
3. Resolve only declared references after package/runtime admission, capture once
   per test/apply/startup, and reuse on reconnect. New explicit operations/restarts
   pick up provider rotation. Configuration/review/origin/audit bind reference
   identities and policy, not plaintext or an unkeyed hash of low-entropy secrets.
   Environment lookup does not establish a durable credential-version history.
4. Use the existing bounded pipe, deadlines, process admission and reaping. No
   secret in argv, inherited child environment, describe/browse/read messages,
   persisted configuration, review output or host logs. Rust-owned transient values
   and encoded frames use the already locked zeroize primitive. Do not claim OS,
   managed-runtime or hostile-plugin memory erasure/exfiltration prevention.
5. Retain sole-writer WAL, raw encodings, native origins and command separation.
   Credential support grants no write operation or approval bypass. Missing,
   oversized or incompatible credentials fail visibly before storing/activating a
   candidate. Adapters retain their own authentication and transport validation.
6. Certificates remain separate. Reuse existing CertificateProfile orchestration
   in later trust-preparation work; no generic auto-trust, HTTPS-to-other-protocol
   semantic substitution, private-key export, disabled TLS checks or implied mTLS.

```mermaid
flowchart LR
    BUNDLE[Reviewed references / exact package and runtime] --> HOST[Rust source host]
    ENV[Explicit environment provider] --> SECURITY[Shared bounded resolver]
    SECURITY -->|transient values only| HOST
    HOST -->|verify identity then private open frame| CHILD[Trusted source-v2 adapter]
    CHILD -->|adapter-owned authentication| ENDPOINT[Source endpoint]
    HOST -->|metadata and received observations only| WAL[Existing sealed WAL]
    SECURITY --> INGRESS[Existing native JSON ingress compatibility adapter]
```

All nodes and arrows above are proposed extensions except the existing host,
WAL and native ingress. No new service or credential store is introduced.

## Consequences, alternatives and acceptance

A clearly versioned extension costs compatibility tests but avoids silent secret
delivery to old packages. Plaintext settings and argv/environment delivery are
rejected. Environment references are deployment-neutral and simple, but rotation
requires a new capture and they provide no vault-grade version/access audit.
Alternative providers remain behind the same port, subject to explicit design.
Older binaries refuse unsupported v2 packages explicitly; existing v1 registries
and bundles remain readable without migration or altered hashes.

Approval must cover r4 and this ADR before production edits. Strict acceptance,
scoped tests, real native workflow, failure/cancellation/redaction checks and
remaining parent scope are in story R401–R408. The diagram and relative links
were checked as source; rendering and implementation are not verified.

## Task 003 development migration

The approved task 003 (one adapter path, brief removed; see git history) supersedes the
source-v1/v2 compatibility requirement above for the development checkout.
Its capability/session messages use source-v3 and credential-aware source-v4;
the host accepts no source-v1/v2 aliases. Manifest representation versions
remain 1/2 and business-v1 is unchanged. Credentials still travel only in the
private Open frame after identity/declaration verification. The RPC version
change does not change stored source-epoch or reading hash formats.

Task 003 remains in progress; its Result records verified behavior and the
remaining native-package, configuration, reload and qualification work.
