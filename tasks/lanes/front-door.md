# Front door: one entrance for the command line, the web app and the cloud
Status: BUILT (real-engine integration excluded)

Branch: main-work/front-door, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/front-door.md and build it.`

## Brief
Goal: the "Kyubi API" of ADR 0040 exists as its own piece: every caller goes through one door
that knows who is asking, what they may do, and writes it down (owner decision 2026-11-14).
Covers: the contract between door and engine for all six groups, the door with its shared
jobs, and group 1 (look) working end to end against a fake engine. Does not cover: wiring to
the real engine (it is still inside kyubi-bin; the laptop lane moves it), Kyubi as a service,
switching the command line over, the web app, rules and Ask, the cloud proxy.
Build on: docs/adr/0040 (API, roles, signing), 0041 (rate limiting), 0042 (commands);
kyubi-core operations.rs (Snapshot, SourceStatus: the status shapes that exist), command.rs
and kyubi-command (the safety a command already has), kyubi-security (credentials), axum as
kyubi-push-source already uses it, kyubi-http-authorization. Do not start a second of any.

Change:
1. New crate `kyubi-engine-api`: traits and plain types only, no I/O, no HTTP, no protocol or
   vendor. Six small traits, one per group, so a caller holding one cannot use another:
   Look (status, health, lag, alarms, read log), Run (start, stop, reload), SetUp
   (connections, adapters, settings, certificates), Context (names, mapping, model), Act
   (send a command), MoveData (export, import, verify). Rules of the contract: every call
   carries the caller's identity; Look never changes anything; every change is two calls,
   review then apply, and apply names the reviewed digest; long jobs return a handle with
   progress; errors are typed, never strings.
2. New crate `kyubi-front-door`: an HTTP + JSON server over those traits. Its jobs, each a
   separate piece taking its numbers from settings: identity (token to person and role),
   rights (a role is a list of groups), encryption (loopback only by default; any other
   address refuses to start without TLS and login), rate limit per caller, time limit per
   call, an audit record for every change and every refusal handed to the engine through
   the contract, a health answer.
3. Group 1 end to end against an in-crate fake engine, plus a contract test suite any real
   engine must pass unchanged (the laptop lane will run it against the real one).
4. ADR 0043: the contract, the six groups, the rules above, what is not decided. One page.

What breaks (each needs a test):
- load: 1,000 look requests a second from one caller: bounded memory, excess refused with
  "try later", other callers still served.
- engine slow or hung: the call ends at its time limit with a plain cause; the door stays up.
- door killed: the fake engine's work is untouched (the engine never waits on the door).
- hostile: no token, forged token, role without the group, 10 MB body, broken JSON, a path
  with `..`, a header with a line break, apply with a digest that was never reviewed: each
  refused, each audited, none crashes.
- a month of running: no session, limiter or audit buffer grows without a limit.
Settings, not code: addresses, limits, time limits, roles and their groups.
Don't: touch kyubi-bin, kyubi-wal or the hosts; add a way to act that skips the command
safety; keep any state the engine does not own; name a protocol or vendor.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings; cargo test for
the two crates. Say exactly which tests you could not run and why.

## Result
(builder: commit per part; per "What breaks" line, what happens and the test that proves it;
"assumed" is not accepted.)

### Part 1 — contract
Built the six capability traits plus separate engine-owned audit/progress ports.
Look reuses Snapshot and Alarm; log replies preserve canonical envelope bytes.
All calls carry Caller; every mutation has review/apply, and apply must atomically
revalidate caller/group/version/expiry and existing approvals. Act accepts the
existing validated CommandRequest and exposes no driver; review is not approval.
Long reviews and applies return engine-owned handles. Errors are fixed enums.
Three contract tests and the compile-fail capability-segregation test pass. The
transport-independent conformance helpers are public for the later real-engine lane.
No engine, host, log or existing caller was changed. No unrun part-1 checks.

### Part 2 — HTTP boundary
Built the HTTP/JSON library with separate identity, rights, encryption, caller-rate,
deadline, audit-handoff and health pieces. Grants/addresses/budgets come from
`config/front-door.toml`; credentials use the existing injected resolver and header
validation, and public certificates use the existing bounded material reader.
Only token hashes and fixed person limiter slots are retained. Remote binding
requires both TLS and login. Socket, header, body, call, output and shutdown bounds
are captured settings; completed connection tasks are reaped before new admission.
The public entrance is the guarded listener, not an unguarded exported router.
Reviews, jobs, approval checks and audits remain engine-owned; absent capabilities
return typed Unsupported. Unknown-review refusal is enforced by engine apply.
The parser's malformed framing also produces a token-free audit handoff. Failed
audit admission blocks change submission; no audit queue or automatic retry exists
in the door. Generic timeout/audit messages do not claim an uncertain change failed.
Unit checks cover remote security refusal, unchanged invalid limits, 1,000 calls
with independent caller admission, 31 days without new limiter slots, and hung-work
deadline. Formatting and scoped all-target Clippy pass. Network, TLS, hostile input
and engine lifetime checks follow in part 3; no real-engine wiring is claimed.

### Part 3 — executable evidence
Built the opt-in in-crate fake, simulator example, and `docs/tutorials/front-door.md`.
The public conformance suite runs unchanged against its five known observations;
real-listener tests compare status, caller identity, log continuation and canonical
log bytes. The engine-api cursor is engine-owned, not door pagination state.
Tests exposed and fixed per-person concurrency isolation, idle completed-task
reaping, strict request/reply matching and bounded whole-call output handling.

| What breaks | Evidence and result |
| --- | --- |
| 1,000 reads in one second | `thousand_http_look_requests_throttle_one_person_while_another_is_served`: 100 accepted, 900 typed TryLater refusals, other person accepted; two fixed person slots. `a_slow_flood_cannot_take_the_other_callers_engine_slots` also preserves capacity during hung reads. Multiple tokens share person budgets. |
| Slow/hung engine | `a_hung_engine_call_times_out_and_another_caller_still_works`: bounded 504, slots released, other caller succeeds. Deadline unit check covers configured timing. |
| Door killed | `aborting_the_door_does_not_stop_engine_owned_work_or_expose_a_foreign_job`: abort the complete server task, engine-owned job completes, foreign caller gets NotFound. This is component cancellation, not an OS process-kill deployment test. |
| Hostile requests | `every_hostile_request_is_refused_and_audited_without_submitted_secrets` covers missing/forged tokens, denied group, broken/extra JSON, dot paths, 10 MB body and unreviewed apply. Raw-listener tests cover newline header, dot path and actual 10 MB upload; listener remains usable. No command driver is connected. |
| Long-running bounds | Limiter unit check advances 31 days without slot growth. `completed_http_tasks_are_reaped_under_sustained_connections` opens 1,000 connections and observes zero retained tasks afterward. `unavailable_or_full_audit_capture_refuses_changes_and_never_grows_a_buffer` fills the bounded engine capture and fails closed. No real month-long soak was run. |

Additional live TLS tests verify certificate trust and login, with remote insecure
start refused before binding. Wrong-shaped and oversized engine replies are refused
without partial output. The fake's audit capture proves bounded handoff, not durable
engine sealing; that remains an engine contract obligation.

Validation: both crates with all features: 18 door tests, 3 contract tests and one
compile-fail documentation test pass; no ignored tests. Scoped all-target/all-feature
Clippy with `-D warnings` and `python tools/build_setup.py -- cargo fmt --check` pass.
The documented simulator commands were run against the live listener: health/status
matched and missing login returned 401; Ctrl+C stopped the example cleanly.
Could not run: Windows execution (Linux environment), real-engine conformance or
process/service deployment checks (real-engine/service wiring explicitly excluded).
No crate test was skipped. The 31-day clock test is simulated, not elapsed wall time.

### Part 4 — decision record
Added `docs/adr/0043-engine-front-door.md`: the six capabilities, caller-qualified
review/apply and command safety obligations, engine ownership, bounded boundary,
audit handoff, and decisions left to integration/deployment. This is one page of
contract direction, not a claim of a connected engine. Documentation-only part;
no additional execution check applies. Validation limits remain those listed above.

Delivered as four implementation commits on main-work/front-door. No changes to
kyubi-bin, kyubi-wal, hosts, existing callers or real machine state; main not pushed.
