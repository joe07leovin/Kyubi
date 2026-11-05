# Native business delivery and recovery

Status: receipt validation, native v1 SQLite outbox storage and
[retained-page delivery](native-page-delivery.md) plus
[generic JSON/shared traversal](generic-json-snapshots.md) implemented; live
instance/runtime composition remains planned. The active Python runner and its database
format are unchanged. This document tracks the migration required by ADR 0029.

## Implemented acknowledgement boundary

`kyubi-ingest-json::receipt::AcceptedReceipt` decodes the existing v1 durable
receipt against an exact retained identity/content key and an explicit byte
budget. It rejects duplicate/missing/unknown fields, unsupported versions,
non-durable replies, invalid lowercase hashes, non-raw log references and zero
sequence IDs. Repeated acknowledgements must preserve the original RecordRef
and envelope hash. Receipt errors omit source bodies and credentials.

The wire receipt has no duplicate flag; the decoder does not invent one.
Validation is not a durability attestation. Only a trusted authenticated ingress
reply may enter this boundary; plugin output cannot acknowledge a submission.
The decoder changes neither pending state nor a checkpoint and is not yet
wired into the active runner.

Focused tests include a disposable existing Python SQLite outbox: stage a page,
close/reopen before ACK, accept the same native-validated receipt, close/reopen
before finish, verify the checkpoint has not advanced, repeat the unchanged ACK,
finish, and reopen to verify cursor advancement. The process case requires
`KYUBI_TEST_PLUGIN_PYTHON`; the scoped Windows gate sets it explicitly. This is
receipt-format/recovery interoperability, not proof that Rust opens or migrates
the SQLite database.

## Remaining implementation order

1. Native persistent page storage now retains the existing format and owner
   fencing; see [ADR 0032](adr/0032-native-business-outbox.md). Continue qualification
   before switching an active instance. Never discard pending entries to make
   migration succeed.
2. Native retained-page recovery and authenticated ingress sending are now
   implemented and exercised through the sole WAL writer. Require the composed
   runtime to recover before polling. Lost replies/cancellation retain state;
   content conflicts never trigger automatic retries.
3. Shared bounded traversal now bridges both native JSON and language-plugin
   decoded pages into the same retention/recovery action. Compose it into live
   instances with endpoint/auth/trust settings, aligned HTTP/RPC/outbox budgets,
   ownership, health and cancellation. Keep all WAL writes behind the sole writer.
4. Prove Python-to-Rust and Rust-to-Python recovery of pending/partially ACKed
   pages with immutable byte/hash/cursor known answers, competing owners,
   interrupted transactions, lost ACKs and duplicate ingress receipts. Switch
   TUI composition only after those checks pass.

No new write-back, remote service or public listener is enabled by this work.

## Native storage acceptance

Validated locally on Windows x64 and unprivileged Docker Linux x86-64 with
Rust 1.99.1: formatting, affected Clippy with warnings denied and focused tests
passed. The native architecture suite passed all 11 tests. Cargo's normal test
command could not republish `kyubi.exe` because the operator's TUI was running;
the newly compiled architecture test executable was run directly instead. Its
first metadata download attempt lacked network access; rerunning with access
passed. The operator's executable/process and live databases were left intact.

Review gates: private main/origin and local edit ownership PASS; inward adapter
dependencies and reuse of existing decoders/filesystem PASS; exact state/receipt
and concurrent-owner compatibility PASS; explicit resource budgets/redacted
errors PASS; scoped verification/document links PASS. Operator UI/activation is
NOT APPLICABLE to this storage-only slice, and remains unfinished in the larger
wizard workflow. No claim of a fully manual repository/security audit is made.

Disposable native tests exercise exact wire-byte recovery before ACK, recovery
after ACK but before cursor commit, repeated unchanged ACK and changed-evidence
refusal, empty-page completion, stale staging, duplicate scan/byte budgets,
unrelated CRM identities, invalid binding/corrupted retained content, and SQLite
full-database rollback without partial page or cursor advancement. Child-process
exits after committed staging/ACK prove OS release of ownership without Rust
destructors. These are process-exit tests, not power-cut qualification.

With `KYUBI_TEST_PLUGIN_PYTHON` set, the native tests require actual subprocess
proof of Python-to-Rust and Rust-to-Python pending/ACKed recovery, exact bytes,
unchanged receipt encoding, and owner fencing in both directions. Without that
setting the interoperability case reports that it was not configured. Use the
[Linux runner](platform-checks.md) or explicitly set the native Python path.

The storage adapter itself does not poll or send HTTP. The shared delivery
action supplies the sender/recovery loop; the next application slice must
compose source polling after recovery and retain ambiguous sends for reconciliation.
The wizard must consume that complete
application action rather than advertising this storage primitive as a running
connection. GMP/CFR, physical storage/power loss, soaks and other platform claims
remain on the verification track.
