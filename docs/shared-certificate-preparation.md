# Shared certificate preparation

The common preparation coordinator now lives in `kyubi-security`. The existing
OPC UA Configure action uses it through its adapter profile. Operators still
review labelled certificate details and an exact fingerprint before approving.
An external PLC owner must separately approve the public client certificate.
Private keys are never displayed or exported.

The installed-package identity CLI (`kyubi cert create --device <source>`)
uses the package's declared Setup action. It reviews without creating files;
`--confirm <review-digest>` approves the exact source, policy, requested lifetime
and current public material. Existing identities require an explicitly reviewed
`--replace`. The package owns generation, application identity and PKI placement;
the CLI does not interpret them. Replacement does not transfer the server owner's
authorization to the new certificate. Collection, server trust and device writes
remain separately authorized.

The HTTPS CA profile demonstrates a different trust model through the same
review/execute service. Native HTTP can load that managed root file with an exact
SHA256 pin. This is a library/transport capability, not an HTTPS setup wizard:
generic business registration in Configure remains unfinished. HTTPS mTLS,
renewal UI and certificate-authority integration are not implemented here.

## Review evidence

| Gate | Evidence |
|---|---|
| Scope and ownership | Private Kyubi main; user-owned local-demo script excluded. |
| Agnosticism and reuse | Shared coordinator has only core/filesystem workspace dependencies; OPC UA DER identity/leaf profile and HTTPS PEM CA profile use it. Architecture test enforces this boundary. |
| Operator outcome | Secured simulator rehearsal through the existing setup backend: create identity, reject unknown peer, compare independently obtained fingerprint, explicitly trust, retest, confirm, reopen, browse, apply collection, acquire and seal a real reading. |
| Safety and compatibility | Existing SDK identity format/store placement, local receipt v1 and WAL unchanged. Existing identities preserved; stale reviews, changed imports and conflicting targets refused. Filesystem lease/durable-directory mechanisms shared with existing export/setup callers. |
| Security and bounds | Bounded X.509 loading, expiry checks, no secret payload logging; Windows private-key no-op replaced with protected DACL. Private directory protected before SDK generation; Unix owner modes retained. HTTPS rejects unknown roots, wrong hostnames and changed pinned files. |
| Verification | Focused shared service/filesystem/HTTP tests, existing setup backend tests and architecture checks; scoped formatting and Clippy gates. |
| Documentation | ADR 0031 records ownership and dependency exception; roadmap distinguishes this extraction from unfinished setup. |

The secure OPC UA fixture used localhost with a matching server certificate,
disposable workspace/WAL and server-side autoaccept only for the rehearsal's
client approval. It did not weaken client validation or change demo state.
HTTPS used a real local TLS server and disposable reviewed CA bundle.

Manual terminal interaction, physical PLCs, other operating systems, Raspberry Pi,
long-running recovery/soak and regulatory qualification remain separate checks.
Local preparation receipts are not command approvals or proof of GMP/CFR compliance.
Completion-receipt failure is reported as uncertain. Other filesystem or profile
failures can also leave partial local effects; inspect them before retrying.
For the explicit create/replace actions, errors after the approved local operation
begins are reported as uncertain as well. A missing process response cannot prove
the action failed: inspect package receipts and public identity material before
retrying.
