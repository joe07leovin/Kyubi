# 003 — Every adapter is an installed package; engine depends only on small interfaces
Status: DONE

## Brief
Goal: WANT.md Next #1b. OPC UA, PLC4X and any future adapter are installed packages behind one
contract. Adding an adapter never edits the engine. Dev phase: configs may break; no aliases/legacy.

Design (SOLID): small capability traits in kyubi-core (interface segregation): `Source` (stream
readings), `History` (read a span), `Browse` (list addresses + tag names), `Setup` (declared
settings, validate). A package declares which ones it has, and its limits (e.g. rated values/s),
in its manifest; nothing adapter-specific is a constant in engine code. Each engine module asks
only for the trait it uses. The package host is the ONE implementation; it is built in kyubi-bin's
entry (composition root); the immutable package-host FACTORY is injected as `Arc<dyn …>`
(dependency inversion). Each connection opens its own owned, mutable session from it (`Source`
keeps its current `&mut self` lifecycle); history/browse/setup open separate sessions, so backfill
never blocks collection. No shared session mutex. The engine keeps supervision and WAL/seal
ownership; adapters never touch the WAL. Below entry, nothing builds a concrete adapter or names one.

Change:
1. kyubi-core: add the capability traits (neutral data only). kyubi-source-process: grow the
   process protocol + host to implement them (history, browse, setup), driven by the manifest.
2. OPC UA becomes a package: a binary built from kyubi-connectors speaking the process protocol.
   It owns its certificates/PKI in the package data folder. It is installed by default through the
   package repository (data, not a code list). The native in-process read path is deleted.
3. One config shape: `[[source]]` = `id`, `adapter` (package id), adapter-owned `settings`, channels.
   Delete `[opcua]`, the native/installed split (channels.rs, run.rs, run_reload.rs, run_sources.rs),
   `"opcua"` in run_backfill.rs, and the adapter_names.rs `PROVIDERS` table (names come from `Browse`).
4. Move every protocol bit left in kyubi-bin (workspace setup, browse, cert, setup_security,
   adapter_settings incl. write-settings declaration) behind the traits or into the adapter's crate.
   Write-gateway behaviour unchanged. Remove kyubi-bin deps on kyubi-connectors / kyubi-opcua-common.
5. Liskov: one shared contract test suite (test-support in kyubi-source-process) that every package
   must pass unchanged: a fake fixture package, PLC4X, OPC UA. No per-adapter branches in it.
6. Guard test: add kyubi-bin and kyubi-source-process to the crate list. No allowlist.
7. Update fixtures, tools/ demos and docs to the new config/package shape.

Don't: change WAL/seal order, write-gateway behaviour, credentials (WANT #2), UI.

Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace` (KYUBI_SKIP_DOCKER_TESTS=1; no ignored tests)
- `cargo test -p kyubi-core --test adapter_agnostic` passes with the new crates listed
- Contract suite passes for the fake, PLC4X and OPC UA packages
- Open/closed test: a fake package installed from a fixture runs with zero engine code changes
- End to end: OPC UA + PLC4X packages in one `[[source]]` list start, seal into the WAL; a settings
  change to one restarts only that one on reload
- Throughput: each package declares its rated values/s in its manifest (read at install, never a
  constant in engine or tests); the contract suite checks every package sustains its own declared
  rate into the WAL locally and prints declared vs measured

## Result
Commit: carried by task-004-installed-sources with task 004. Task 003 was closed by the user-approved split; remaining implementation and full final gates are completed and recorded in task 004. The scoped evidence below is historical task 003 evidence.
Changed: entry supplies BrowseFactory and SetupFactory from one immutable host; existing package editors use exact pinned connection/channel declarations and owned Setup sessions. Tests/review/confirm and declared preparation use neutral data, no vendor or field-name dispatcher. Preserve fixed owner, other sources/runtimes, selected/disabled channels and exact opaque options. Show adapter validation evidence honestly; review does not claim settings are already stored.
Safety: require exact successful validation before settings review/confirmation; reject stale config/head/policy, unknown fields, wrong owner and pending drafts. Policy writers and settings commits share the workspace lock; captured policy is rechecked inside the commit boundary before staging/sealing this proposal. Existing transactions still reconcile prior work. Already-applied retained drafts can rebase only read-option changes; pending engineer edits remain protected.
Preparation: explicit action review/confirmation binds actor, source, draft, pin, policy and adapter evidence; invalidates validation. A disposable local effect with a lost response is independently read back, visibly uncertain and never automatically retried; stale approval cannot repeat it. No source outage/recovery experiment, PLC write, live trust change or collector WAL was introduced.
PASS scoped gates: cargo fmt --check and direct included-module rustfmt checks; bin + source-process all-targets Clippy -D warnings; 36 affected workspace/catalogue/browse/settings/transaction tests, 4 package CLI tests, source-process lib 5 + session 23 (68 distinct tests). Final wording-only change rechecked by fmt, bin all-targets Clippy and all 7 package-settings tests. One initial fixture omitted declared read options; corrected fixture, final checks pass. Logs: %TEMP%/kyubi-003-package-settings-{fmt,direct-fmt,clippy,regression,cli,process,final-clippy,final-tests}.log.
Actual path: real installed Python fixture through normal WorkspaceIo callbacks and entry-built host, with audit verification and independent stored config/catalogue/material readback. Disabled selection, pending-draft refusal, post-apply reopen, stale bytes/policy and owner/value approval binding verified. No hardware or visual UI qualification. docs/adapter-connection-setup.md records current behavior and remaining native callbacks.
Earlier retained evidence: generic bounded workspace Browse preserves edits/options and omitted/partial evidence after reopen; previous scoped browse closure 39 tests, catalogue closure 21 tests PASS. Portable cert preparation and package-only Source/History/reload remain. Unchanged fake/Java/native WAL suite declared 5 values/s each, measured 63.20/8.89/9.07 (shared-contract-1ezd6kw7, cert-conformance.log); mixed CLI selective reload + independent WAL head/acked 822 PASS (shared-contract-a_dzmn83, cert-mixed.log). Rate/mixed checks precede this settings/admin slice and were not repeated.
Moved to task 004 (completed there): migrate new-connection chooser and execution/security callbacks together; delete native Channels/Collection/component-settings paths including write declaration; remove bin connector/common/test-SDK dependencies; convert remaining native fixtures/docs/tools; expand guard to bin/source-process without allowlists; run every final Brief Check, then one task commit. Existing package editors do not close native configuration or complete package onboarding.
Preserved private main 3d530ba/origin and existing user-owned work; data/WALs/credentials/global executable/user processes untouched. Writes/failure checks use disposable TEMP fixtures. No ignored/full-workspace/Docker gates or replacement outage experiment; WAL/seal/gateway behavior unchanged.

## Review
Decision (architect, 2026-11-10): approved as Codex recommended. Arc-shared immutable factory;
owned per-connection `Source` sessions; separate history/browse/setup sessions; engine owns
lifecycle + sealed handover. Brief Design updated. Build the full Brief and all Checks.
Verdict: REDO (user, 2026-11-10). Not stuck: the two failures were different errors.
Fixes:
1. Add doc comments to `InvocationPurpose::{Collect,Browse,History,Setup}` (capabilities.rs:17-20);
   rerun `cargo test -p kyubi-source-process --lib --test session`.
2. Continue the full Brief from "Resume first" in Result; all Change steps and Checks still apply.
3. One commit at the end, then set BUILT.
Verdict: REDO (user, 2026-11-10, second STUCK). Not stuck: E0277 moved from link() to wait_turn();
same code, new site = progress (rules.md #6 counts identical errors only).
Fixes:
1. run_recovery.rs wait_turn(): before building `wait`, copy into locals only what it needs
   (`&self.live` load handle, `pause_poll`, `last_request`, `min_interval()`); the async block must
   not capture `self`. Do not add Sync, Arc<Mutex>, or change History. Rerun focused recovery tests.
2. Then finish REMAINING in Result: delete legacy native config + protocol-aware workspace/browse/
   cert/settings paths, migrate fixtures/docs/tools, guard test without allowlist, recovery
   paging/cancellation/durability evidence, all Brief Checks.
3. One commit at the end, then set BUILT.
Verdict: REDO (user, 2026-11-10, third STUCK). Not stuck on the Brief: the failing outage fixture
is not a Brief Check; its precondition (relay cut => data gap) was invalid.
Fixes:
1. Delete the live outage/recovery rehearsal fixture and its sealed-WAL recovery verifier. Do not
   build a replacement. Recovery stays covered by the focused paging/cancellation/durability tests.
2. Run the scoped gate on everything edited since the last pass (bridge regression, admission
   checks, neutral runtime-test fixtures).
3. Finish REMAINING: delete legacy native config + protocol-aware workspace/browse/cert/settings
   paths, migrate fixtures/docs/tools, guard test without allowlist. Run only the Brief's Checks.
   Add no checks the Brief does not list.
4. One commit at the end, then set BUILT.
Verdict: DONE (split, user, 2026-11-10). fmt --check and workspace clippy -D warnings pass on the
uncommitted work. Not committed: the remaining work moves to tasks/004-delete-native-path.md, and
004's one commit carries all of the 003 work too (except tools/local-demo.ps1).
