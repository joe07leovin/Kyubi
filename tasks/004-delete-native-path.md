# 004 — Delete the native adapter path; kyubi-bin knows no protocol
Status: BRIEF

## Brief
Goal: finish WANT.md Next #1b. 003 built the package host, traits, OPC UA package, package-owned
browse and existing-connection Setup. This task removes everything native that is left, so the
only way any adapter is configured, started, browsed, set up or reloaded is the installed package.
Dev phase: configs may break; no aliases/legacy (WANT "Never break" still applies).
The 003 work is still uncommitted in the working tree; build on it. Commit it together with 004.

Change:
1. New-connection setup in the workspace (workspace.rs, workspace_ui.rs, setup_security.rs) goes
   through the package `Setup` session, the same way existing connections already do (003).
2. Delete the native code paths: `[opcua]` config, channels.rs native Channels/Collection, the
   native branches in run.rs/run_reload.rs/run_sources.rs, adapter_names.rs `PROVIDERS`, any
   protocol bit left in browse.rs, cert.rs, adapter_settings.rs (incl. write-settings declaration).
   What is still needed moves into the OPC UA package crate (kyubi-connectors).
3. Remove `kyubi-connectors` and `kyubi-opcua-common` from crates/kyubi-bin/Cargo.toml
   (dev-deps too). Only entry.rs (composition root) may name a package id, as data.
4. Guard test (crates/kyubi-core/tests/adapter_agnostic.rs line 41): add `kyubi-bin` and
   `kyubi-source-process`. No allowlist.
5. Convert remaining native fixtures, testdata, docs and tools/ (except tools/local-demo.ps1)
   to the `[[source]]` package shape. Delete tests that only test the deleted native path.

Don't: change WAL/seal order, write-gateway behaviour, credentials (WANT #2), UI look. Add no
checks this Brief does not list. Don't stop to report a partial slice: keep going until every
Check passes, or set STUCK (rules.md #6).

Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace` (no ignored tests)
- `cargo test -p kyubi-core --test adapter_agnostic` passes with the two new crates listed
- `cargo tree -p kyubi-bin -e normal,dev | findstr /i "kyubi-connectors kyubi-opcua-common"` empty
- `rg -n -i "opcua|plc4x" crates/kyubi-bin/src` shows only entry.rs package-id data
- Contract suite (kyubi-source-process conformance) passes for fake, PLC4X and OPC UA packages

## Result
Commit: pending; implementation in progress. Acceptance is the complete Brief/Check list above; no partial BUILT claim.
Current: remove native config/overlays/dispatch and dependencies; retain neutral package sessions, existing revision/audit writer, unchanged gateway and WAL sealing. New-connection form adds host identity/runtime fields to exact pinned package declarations; preparation and validation use owned Setup sessions.
Verification: final workspace gates, expanded guard, empty dependency/name scans and unchanged three-package conformance still required. Native-only SDK/in-process reader tests are retired; neutral tests and adapter-side architecture coverage remain.

## Review
