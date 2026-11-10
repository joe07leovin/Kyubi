# 002 — Shared core knows no adapter; weft becomes Kokonoe
Status: DONE

## Brief
Goal: WANT.md Next #1. Shared code is adapter-agnostic, enforced by a test. Dev phase: old logs,
configs and IDs may break; leave no compatibility code, aliases or "legacy" paths.

Change:
1. Guard test `crates/kyubi-core/tests/adapter_agnostic.rs`: scans the source, tests and toml of
   kyubi-core, kyubi-wal, kyubi-mqtt and kyubi-checks; fails on `(?i)opc.?ua|modbus|plc4x|\bs7\b|weft`.
   It also fails if "weft" appears anywhere under crates/. Later tasks only ADD crates to its list.
2. kyubi-core channel: delete `enum Protocol`. `SourceChannel` = device + `adapter` (new text id,
   e.g. "opcua", "plc4x") + `address` (adapter-owned text) + encoding. `ChannelId` and origins hash
   adapter id text instead of a protocol code. Delete the "External" address envelope in
   adapter_source.rs (external_address/split_external_address); every adapter is just an adapter id.
3. Delete `PayloadEncoding::OpcUaBinary`. The OPC UA adapter (kyubi-connectors) converts values
   itself into the neutral encodings (scalars, Utf8, Json, Bytes) before they reach the core. Move
   `log_view::opcua_scalar` decoding into the adapter for that.
4. Rename weft → Kokonoe everywhere: modules (`weft_*.rs` → `kokonoe_*.rs`), types, `[weft]`
   config section → `[kokonoe]`, run_weft, tests, docs/weft → docs/kokonoe. No alias for the old
   names.
5. Fix every caller across the workspace (about 51 files use Protocol::, 17 use OpcUaBinary).
   Protocol knowledge that was in shared code moves into the adapter that owns it.

Don't: change engine structure (config/start/reload is task 003), write gateway behaviour, UI.
Don't add allowlists or exceptions to the guard test. Protocol logic found in shared code: follow
rules.md #8 (move it into the adapter), don't stop to ask.

Check (rules.md env vars):
- `cargo fmt --check`
- `cargo clippy --workspace --all-targets -- -D warnings`  (whole workspace: the change touches it all)
- `cargo test --workspace`  (KYUBI_SKIP_DOCKER_TESTS=1; no ignored tests)
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `git grep -niE "weft" -- crates docs` prints nothing

## Result
Commit: the task-002 commit containing this file (git log -1 -- tasks/002-adapter-agnostic-core.md); BUILT for Claude review.
Changed: open adapter-text identity/origins, neutral payloads, adapter-owned native names/quality, Kokonoe rename and independent hash vectors; intentional development-format break, no aliases.
Metadata: optional tag_name stays separate from display_name. Import enriches its diagnostic/diff view without changing submitted CSV metadata; absent/supplied names round-trip identically through review/apply/import with equal audit records.
PASS: cargo fmt --check; cargo clippy --workspace --all-targets -- -D warnings.
PASS: cargo test --workspace (all targets completed; no failures). Log: %TEMP%/kyubi-002-resume-workspace.log.
PASS: cargo test -p kyubi-core --test adapter_agnostic; git grep -niE "weft" -- crates docs is empty; diff --check.
Regression: reviewed_answers_apply_import_show_and_save_agree passes for absent and supplied adapter names and a distinct human browse label; original byte/audit equality assertions retained.
Limits: Docker disabled and ignored tests not executed; POSIX SIGTERM scenarios Unix-only; Python fixtures use 3.13. Linux and live Java bridge not verified here.
Delivery: verified private main/origin; SSH authentication returns Permission denied (publickey), including outside sandbox, so local delivery only. Existing WANT.md/rules.md/task 001 edits, local-demo.ps1, data, WALs and credentials preserved.

## Review
Decision (user, 2026-11-10): the adapter gives the tag name. Delete `tag_of_address` from
kyubi-core. Each adapter exposes a tag name for its own addresses (OPC UA: its `s=` rule moves
into kyubi-connectors). Shared mapping code (guess, propose_rules, mapping_diff TagRef, exports)
takes that name as input; when an adapter gives none, the name is the whole address. Callers
in kyubi-bin / kyubi-mapping-xlsx ask the row's adapter. No protocol parsing left in core.
Verdict: REDO — build the Brief with this decision.
Fixes: 1. Finish the retained draft (fix kyubi-mapping-xlsx/src/lib.rs:1052 first). 2. Still in core:
`Mapping::topic` (kyubi-core/src/mapping.rs:267) parses `s=` — take the adapter's tag name instead.
3. Run every Brief Check; commit; set BUILT.

Review of b9b7e01:
Verdict: DONE
All Checks pass (fmt, workspace clippy -D warnings, workspace tests 162 suites ok, guard test,
weft grep empty). Protocol enum, OpcUaBinary, external envelope, opcua_scalar, tag_of_address gone.
Mapping::topic takes the adapter's name, falls back to the full address; `s=` rule is in
kyubi-connectors. Carried to 003: kyubi-bin/src/adapter_names.rs hardcodes a PROVIDERS table
with "opcua" — must go; adapters supply their own name through the one adapter path.
