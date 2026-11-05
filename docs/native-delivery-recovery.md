# Native business delivery and recovery

Status: receipt validation implemented; native persistent outbox and delivery
composition remain planned. The active Python runner and its database format
are unchanged. This document tracks the migration required by ADR 0029.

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

1. Implement native persistent page storage and the same cross-process owner
   fencing. Validate binding, retained bodies, keys, receipts and budgets on
   recovery. Preserve the old database or use a reviewed atomic migration;
   never discard pending entries to make migration succeed.
2. Recover delivery before polling. Retain a full validated page atomically,
   send original bytes, persist exact authenticated receipts, then atomically
   advance its cursor only when all items are acknowledged. Lost replies and
   cancellation leave unchanged bytes available for retry. Do not retry content
   conflicts automatically or weaken durable-ingress dedupe guarantees.
3. Compose native GET, vendor decoding, durable delivery and bounded traversal.
   Align HTTP/RPC/outbox budgets, secret provisioning and cancellation. Empty
   pages, repeated cursors, capacity exhaustion and partial delivery must remain
   explicit. Keep all WAL writes behind the existing sole writer.
4. Prove Python-to-Rust and Rust-to-Python recovery of pending/partially ACKed
   pages with immutable byte/hash/cursor known answers, competing owners,
   interrupted transactions, lost ACKs and duplicate ingress receipts. Switch
   TUI composition only after those checks pass.

No new write-back, remote service or public listener is enabled by this work.
