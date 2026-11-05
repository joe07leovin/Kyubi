# Native retained-page delivery

The native host now has an authenticated observation sender and a blocking
page-recovery action, in addition to the v1 storage adapter. These remain
library/application primitives; source traversal, scheduled instance supervision
and the generic connection wizard are not switched on by this slice.

`IngressSender` can only address explicit numeric-loopback ingress and the
existing v1 observation route. The host resolves its credential, separately
from source/plugin credentials. It sends original retained bytes, accepts only
the existing new/duplicate receipt statuses, validates identity/content and
sealed reference/hash, and performs no automatic retries. It confers no PLC or
business-system write permission. Remote ingress is not supported here.

GET and host-only POST reuse the same bounded HTTP response, connection, trust,
timeout, cancellation and pool mechanisms. Plugin plans remain GET-only. Route,
receipt status and credential vocabulary are shared with the listener rather
than independently drifting. Headers, bodies and credentials are not in Debug
or failure messages.

`recover_page` runs on a supervised blocking host worker using an injected
trusted sender. It sends pending bytes, stores exact validated receipts and
advances the cursor only after the whole page is accepted. It neither polls nor
spawns detached tasks. The caller must complete recovery before requesting a
new source page. On any error, stop that traversal; preserve/reopen state and
inspect it before retry. In-flight cancellation, transport loss and malformed
success replies remain uncertain. Known refusals/conflicts retain the page too.

## Acceptance and scope

The native Windows end-to-end test stages a disposable page, sends it through
the existing ingress and sole WAL writer, deliberately leaves its reply
unpersisted, reopens the outbox, and resends. Dedupe returns the original sealed
RecordRef/hash; page completion advances its cursor. A detached WalReader
independently checks that one observation exists and verifies its identity,
payload, sequence and envelope hash. The preceding WAL test still proves no
receipt before sync and duplicate recovery after WAL reopen.

Library tests cover exact authenticated request bytes, new/duplicate replies,
wrong/malformed receipts, conflict/authentication/redirect refusal, lost replies,
pre-cancellation, in-flight cancellation/admission release, partial-page restart,
and cancellation after a remote reply but before its local acknowledgement.
These exercise local fixtures, not production CMMS execution.

No active profile, Python runner, pending real database or WAL format is changed.
No user-facing screen is changed in this pass; its TUI gate is not applicable to
this supporting action. The larger operator workflow remains unfinished until
the shared wizard can test, review, activate, reopen and actually collect from
independent generic and vendor connections with visible lifecycle state.

Review gates: private main/origin and user-owned script preservation; inward
adapter dependencies; reuse of existing HTTP/receipt/store/WAL mechanisms;
fixed protocol vocabulary separated from injected budgets; no independent WAL
writer, implicit retry, cursor advance on failure or secret logging. See the
[verification roadmap](verification-roadmap.md) for platform, hardware, soak and
regulated deployment limits.

Validation on 2026-11-05: Windows scoped formatting/Clippy, all ingress-adapter
tests, focused sole-writer tests, 11 architecture tests, native build and CLI
help smoke passed. Unprivileged Docker Linux x86-64 scoped checks passed with
the final delivery/cancellation tests. An earlier Linux run exceeded the
unchanged five-second deadline for the legacy Python reference subprocess,
before constructing the changed native transport; the full rerun did not
reproduce it. No production/test deadline was relaxed. Record reference-startup
timing under load as a remaining test-harness qualification concern rather than
claiming that one successful rerun proves absence of flakiness. These tests do
not establish Linux real-disk WAL power-loss behavior, macOS/ARM64/Pi support,
production authentication or a completed generic wizard.
