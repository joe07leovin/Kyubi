# ADR 0031: Shared certificate preparation

> **Current reading (2026-11-08):** Shared security mechanism used by OPC UA profile and HTTPS
> CA-root profile. Protocol trust rules stay separate; generic HTTPS TUI setup is not implied.
> No automatic trust or encryption-at-rest qualification.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

Status: accepted

Certificate preparation was implemented in OPC UA setup composition even though
bounded loading, inspection, review binding, protected storage and publication
are reusable mechanisms. A second implementation for HTTPS would duplicate
security policy and local durability.

Introduce the in-process `kyubi-security` library. It depends on core and the
leaf filesystem utility, never adapters or runtimes. `CertificateProfile` supplies
identity generation/validation, trust semantics and placement. Composition wires
profiles into the existing structured setup review; it owns no lifecycle engine.
This is a narrow shared-infrastructure exception to ADR 0011's adapter dependency
rule, not permission for adapter-to-adapter dependencies. Architecture tests
enforce the dependency direction. No service or external package version is added;
the already locked X.509 parser becomes a normal shared dependency.

OPC UA retains its SDK generator, application URI validation and exact DER-leaf
trust store. HTTPS imports explicitly reviewed PEM CA roots, retains the original
source, and pins the managed file on production HTTP loading. TLS still verifies
the peer hostname and chain. HTTPS does not inherit OPC UA leaf trust, client
identity generation or certificate capture after failed TLS.

The shared coordinator bounds reads, inspects certificates/expiry, preserves
existing identities, binds review to connection/configuration/material/actor,
serializes setup, refuses conflicting targets and flushes local v1 receipts.
Private storage uses Unix modes or native Windows protected DACLs; unsupported
permission implementations fail closed. Existing WAL and receipt schemas remain.

See [validation and remaining scope](../shared-certificate-preparation.md).
