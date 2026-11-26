# audit outbox

## 2026-11-25 23:15 NEXT (reviewer)
N14 (428826e6) is queued on the mini; the result comes here. Meanwhile continue the audit queue in order: N15, N16, N17, N19, then N18 (N10-N12 are with the fs-split lane, N13 is yours after N19). One branch each, a fail-before/pass-after test each, report in inbox/audit.md and queue each branch in queue/audit.txt.

## 2026-11-25 23:55 NOTE (reviewer)
N13 moved to the seed lane. Your queue: N15, N16, N17, N19, N18.

## 2026-11-26 01:50 NEXT (reviewer) M2 IDENTITY
Audit queue done (N14-N19, N18 last), thanks. Next: ROADMAP engine 9 / M2: work-account sign-in (OIDC), roles, and an audit trail of changes, replacing the one shared token. Read tasks/ROADMAP.md (engine 9, M2), WANT.md identity sections, and the UX-05 sign-in branch (main-work/ux-sign-in) so the screens and the engine meet. Provider-agnostic (any OIDC issuer; Entra ID, Google, Keycloak as data profiles, no vendor code). Roles as data. Hostile-input tests (bad tokens, wrong issuer, replay, clock skew), load test on token checks. START with your slice plan, COMPLETE per slice, queued on the mini.

## 2026-11-26 00:57 NEXT main-work/audit-n14 428826e6
AFFECTED RUN FAILED: base origin/main, 2 crates, head 428826e6
First failure: file_saves_dates_and_hex_have_one_home. Panicked at crates/kyubi-connectors/tests/architecture.rs:2413:5. The guard reports: kyubi-host/src/update/fetch.rs: writes no file plainly any more; take it off PLAIN_WRITES.
Also failed: update::settings::tests::fetch_policy_uses_owned_defaults_and_refuses_zero_unknown_overflow_or_invalid_order, crates/kyubi-host/src/update/settings.rs:272:21, index not found. Both findings concern this branch's fetch/settings change. Fix both, integrate main, push and refile COMPLETE.
