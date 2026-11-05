# Generic JSON snapshots and native traversal

Status: decoder and shared traversal action implemented; not yet registered in
the TUI or composed as a scheduled business instance. This is the generic source
capability needed by the second working connection workflow, not a finished wizard.

`JsonSnapshot` accepts reviewed RFC 6901 selectors for the records container and
the identity field inside each entity. The container may be one object or an
array, at the root or nested. Identities must be strings or integers; floats,
missing/null identities, duplicate keys and contradictory occurrences of the
same identity are refused. Empty arrays are healthy empty snapshots.

Each entity's exact JSON slice is kept, including whitespace, numeric spelling
and unknown/custom fields. The decoder borrows raw slices using serde_json's
existing `raw_value` feature; no new parser dependency/version is introduced.
It reuses the existing pointer parser and page/submission/content validation.
External IDs are scoped by dataset/instance/kind. Snapshot revisions hash exact
payload bytes: changing formatting can therefore produce a new observation.
No deletion, complete change history, pagination or asset relationship is inferred.
The host must bind the full reviewed source profile, including selectors, in its
configuration digest and supply explicit body/entity/depth budgets.

`Submission::encode` prepares validated wire bytes before staging; it must never
be used to reconstruct an already retained request. `RetainedPage::from_decoded`
gives native and language-plugin decoders the same bounded staging boundary.
The outbox stores those bodies once and all recovery resends their original bytes.

`traverse` recovers pending delivery before reading from the accepted checkpoint,
then stages and acknowledges a whole page before asking for another. It rejects
repeated cursors and explicit page/byte budget exhaustion, and propagates source,
delivery and cancellation errors without starting a fresh poll. Recovering a final
retained page finishes that traversal without accidentally starting it over.
It runs on the supervised blocking host worker using bounded acquisition and
trusted delivery callbacks; there is no new service, runtime, thread or retry loop.

## Acceptance

Generic purchase-order/contact-style fixtures use different record/identity
selectors, nested/custom fields and exact whitespace/numeric payload evidence.
They exercise the real native SQLite store and traversal action. The existing
real Python vendor-plugin/native GET compatibility fixture also feeds its decoded
page through that same store/action, retaining its opaque continuation. Receipt
callbacks in those conformance tests are synthetic; actual authenticated sending
and detached WAL readback have their separate [native delivery test](native-page-delivery.md).

Failure tests cover ambiguous JSON/identities, unsupported shapes, byte/entity
limits, final-page restart, delivery failure before source reads and cursor cycles
before staging. A page budget stops at the last accepted cursor; it does not
reset the cursor or silently start a new traversal.

Review gates: private main/origin and local edit ownership; adapter-owned JSON
selection, existing shared pointer/receipt/store mechanisms, no protocol imports
in core and no changed WAL/outbox encoding. UI/activation qualification is not
applicable to this supporting library slice and remains open for the wizard.
No live source, demo database, pending outbox or configuration authority changes.

Validated 2026-11-05 with pinned Rust 1.99.1: scoped Windows formatting/Clippy
and all ingress-adapter tests passed with Python interoperability enabled;
sole-writer/detached-readback tests, native build and CLI help passed. The scoped
unprivileged Linux x86-64 gate also passed with both decoder consumers enabled.
Other platforms, running-instance activation and the wizard remain unverified.

The next composition must combine endpoint/authentication/trust declarations,
this decoder or a language-plugin decoder, instance ownership, worker health,
reviewed persistence, lifecycle supervision and the existing generic setup UI.
Do not expose an Add connection success state until reopen and actual collection
are verified; label snapshot/history and unsupported capabilities explicitly.
