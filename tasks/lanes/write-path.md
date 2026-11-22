# Side task: the write path as installed packages
Status: BRIEF
Branch: `main-work/write-packages`, made from origin/main. One pull of main before you start.

This is engine work done beside the main lane (owner decision 2026-11-13: adapters are frozen,
the write path is next and separate enough). It is NOT an adapter batch: the "no engine edits"
lane rule is replaced here by the list of crates below. Everything else in rules.md and
tasks/lanes/README.md still applies (generic first, tutorials, no AI lines in commits, never
merge, never push to main).

You may edit: `crates/kyubi-gateway`, `crates/kyubi-command`, `crates/kyubi-opcua-write`, new
crates and `connectors/` folders you create, `docs/command-gateway.md`, your tutorial, Cargo.lock,
and the workspace Cargo.toml only to register a new shared crate.
You may NOT edit: `kyubi-command-mqtt`, `kyubi-bin`, `kyubi-tui`, `kyubi-core` beyond adding
neutral types for the contract, `kyubi-wal`, anything under `adapters/...` work, tools/, WANT.md,
rules.md. The main lane is changing `kyubi-command-mqtt` and the guard test right now (task 022);
if you need a change there, write it in Result and leave it.

## Brief
Goal: the first half of WANT item 4. A write goes through a write-capable installed package;
the gateway knows no protocol. Read WANT "Never break", docs/command-gateway.md and ADR 0012,
0022, 0042 first. Nothing in this task writes to a real device: simulators only.
Change:
1. A write contract for installed packages, the same model as sources and destinations
   (docs/adapter-starter-kit.md): a package declares that it can write, what it can write to
   and how it reads back. The gateway drives it through the existing `WriteDriver` port and the
   existing package host; no second host, journal or ledger.
2. The OPC UA write code leaves the gateway: `kyubi-gateway` no longer depends on
   `kyubi-opcua-write` or any protocol crate; OPC UA write becomes an installed package behind
   the contract. The fixed `adapter: "opcua"`, the fixed payload encoding and the fixed
   deadline range in the gateway's config become what the package declares or what policy
   data states.
3. A fourth starter template, `template-write`, with its own loopback simulator of a small
   device, and one shared write suite every write package passes unchanged: the intent is
   sealed before anything is sent; sent once; confirmed only when the readback matches; an
   unclear answer stays "uncertain" and is never retried by itself; an expired or already used
   approval is refused; a value outside the declared range is refused before sending; a kill
   between send and readback leaves "uncertain", not "confirmed"; the same request twice
   writes once; a package that was not approved for writing cannot be reached by the gateway.
4. Only the gateway can reach a write package. Show it with a test: the collector process and a
   destination package cannot open one.
5. Business writes (`BusinessWriteDriver`) follow the same contract shape; do not build a real
   business write here, but do not leave two different models: say in Result how they join.
6. Nothing hard-coded, nothing tightly coupled (owner 2026-11-13: "no tight coupling or
   hardcoding anywhere in write as well"; today's audit found exactly this on the read side).
   In the gateway, kyubi-command and every shared crate you touch, none of these may be
   written in Rust outside tests; each is declared by the package or stated in setup, policy
   or layout data, with a shipped default equal to today's behaviour:
   - any vendor, product or protocol name, and any `match` or `if` on one;
   - address or node-id formats, value encodings and type names;
   - deadlines, retry counts, sizes, ranges and every other number that is a choice;
   - topic, path, header, field, table and column names; the words shown for an outcome or
     a refusal that a site may want in its own language;
   - the list of what can be written to: it comes from what the package declares and what a
     person approved, never from a list in code.
   A package compiles in its defaults only; a site's replacement is data. A second write
   package must need zero edits outside its own two folders: prove it by the copy test (copy
   `template-write` under a new name, touch nothing else, suite and smoke PASS) and say so in
   Result. In Result, list every name or number you found fixed in code and did NOT move,
   with its reason; an empty list must be stated as empty.
Reuse (rules.md 11, 13): `WriteDriver`, the coordinator, journal and ledger in kyubi-command,
018's install-and-qualify helper and version labels, the template layout of the other three
templates. No vendor or protocol name in the gateway or in kyubi-command.
Don't: Sparkplug or MQTT command intake (second half of item 4); policies, signatures and
roles (2c); the gate for AI; rules; any real device or real business system; the web app.
Check:
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on what you touch
- `cargo test` for every touched crate; each case of step 3 by name; `template-write` and the
  OPC UA write package pass the unchanged suite; `cargo test -p kyubi-core --test
  adapter_agnostic` passes
- `cargo tree -p kyubi-gateway` shows no protocol crate; a search of the gateway and
  kyubi-command for protocol and vendor names finds none outside tests (show the command)
- Tutorial (rules.md 12): docs/tutorials/write-template.md — approve one write against the
  simulator, see it confirmed by readback; cut the simulator between send and readback, see
  "uncertain"; send the same request twice, see one write
- Your machine's storage may be refused by the sealed log (overlay): run what you can, list
  exactly what could not run. The laptop runs the rest. Claim no PASS you did not see.

## Result

## Review

---

# Part 2: the write path end to end
Status: BUILT, waiting for review (owner, via the reviewer, 2026-11-22)

Branch: main-work/write-path, from origin/main. Never push to main. Simulators only.

## Goal
A person asks for a value on a writable point; Kyubi checks it against the point's limits; a
second person approves or refuses it on the Writes screen; the approved command is sealed, sent
once through the point's write adapter (OPC UA, Sparkplug), read back, and its result sealed:
written, reached, not reached, failed or timed out. Nothing is ever sent late or twice.

## What already existed (origin/main)
The gateway (kyubi-gateway) with a sealed command ledger (kyubi-command): requests and approvals
over MQTT, limits per point (min, max, step, lifetime, reading age), a kill switch, rate limits,
second-person approval, one claim per point, read-back confirmation, uncertain after restart.
Approving sent at once; there was no refuse, no queue, no "cancelled" record, no screen action.

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | Approval is not sending: per-point queue in approval order; Refuse; one request waiting per point (busy, or replace with a fresh approval); an approval not sent before its expiry is cancelled and sealed; after a restart unsent approvals are cancelled and sealed |
| 2 | Gateway end to end against a simulator: request, approve, send, read back; each hostile case |
| 3 | Writes screen: request, approve, refuse (engine API through to the gateway); rule suggestions enter the same queue |
| 4 | Values beyond Int16 in the CLR's value model (the point's datatype as data) |
| 5 | Two outcomes: written (set point read back) and reached (the paired PV within tolerance within the settle time; per tag, as data); not reached sealed, plus an alarm when configured |
| 6 | Tutorial (rule 12), proof (rule 16) |
| later | Modbus TCP and an openMAINT work order as profiles over the same write contract |

## What breaks (rule 14)
| Case | Expected |
| --- | --- |
| Over the limit (range, step) | refused at approval, sealed with the reason |
| A point that is not writable | refused, sealed as refused input |
| A stale approval (expired before sending, or from before a restart) | cancelled and sealed, never sent |
| A silent device | uncertain; the point stays claimed until a person checks; never resent |
| The same command after a restart | the same receipt; never sent twice |
| Two requests at once for one point | one waits for approval, the other is busy (or replaces it, needing a fresh approval) |

## Decisions (taken without asking; the safer option)
| # | Decision |
| --- | --- |
| 1 | "One pending write per point" means one request waiting for approval. Approved commands may queue behind a write in flight; they go in approval order, each only before its own expiry. |
| 2 | Replacing cancels the waiting request (sealed "replaced") and the new one needs its own approval; a command already sent is never replaced. |
| 3 | An approval does not survive a restart: at start the gateway cancels and seals every approval not yet sent ("restarted"). Requests still waiting for approval keep waiting. |
| 4 | Just before sending, every check runs again with fresh evidence (kill switch, reading age, range, step). A failure cancels the command with that reason rather than holding it: holding would make a late send possible. |
| 5 | The approval queue has no setting of its own: it holds sealed ids only and is bounded by the ledger's capacity (`ledger_capacity`). |
| 6 | Refuse is an approver's action (MQTT action `refuse`, the same body as `approve`); it seals a refusal with code 20, "refused by approver". |
| 7 | The end-to-end test uses the in-repo loopback broker, which speaks MQTT 3.1.1; the product command intake speaks MQTT 5. The test's fixture package serves a small 3.1.1 intake behind the same intake pipe (the gateway cannot tell), and the MQTT 5 intake keeps its own tests. No outside broker is needed. |
| 9 | The screens reach the gateway through a folder intake package (`kyubi-command-inbox`), not a port: the front door leaves one file per request, approval or refusal (written whole, then renamed) in a folder only Kyubi may read and write (the package refuses one others can open). No network surface and no new secret. The gateway still runs one intake: a site picks the screen inbox or MQTT. A file is removed only when the gateway asks for the next one, so a crash hands it over again; the gateway knows each command by its id, so that is never a second write. |
| 10 | A request or approval names the gateway policy the person saw: the gateway writes the policy in force to `<write_dir>.policies/current` at start; a change made on another policy is refused (`Conflict`). |
| 11 | Who may ask and who may approve come from the gateway's settings (`requesters`, `approvers`), the same lists the gateway checks; the Writes view says which the person looking is. The screen does not pre-check range or step: the gateway checks them at approval and seals the refusal, so every refusal is on the record. |
| 12 | A request's lifetime is the point's `ttl_ms` (the longest the point allows). |
| 13 | Commands left in the same millisecond keep their order (each inbox name is later than the one before). |
| 14 | Rule suggestions reach the same queue as a destination package (`native-write-suggest`), the way rule notifications do: a rule's `suggest_write` action (`point`, `value`, `reason`) becomes a request in the gateway's inbox, asked by `rule-<id>`, and waits for a person like any other. A rule must be listed among the gateway's requesters; a rule never approves. Its request id is the action id; a ledger (the notify package's, moved to the shared sink host crate) keeps it to once. |
| 15 | "Reached" pairs a set point with its process value as data on the point (`pv`, an address on the same device; `tolerance`; `settle_ms`; `alarm_not_reached`), not yet through a model relation: the gateway reads only its own settings and the raw log. Reading the pair from the model's SP→PV relation is a follow-up. The process value counts when read after the write was sent, Good, within tolerance; none by `settle_ms` after the read-back seals `NotReached`. The alarm is the gateway's alarm line (stderr), as its other alarms. |
| 16 | After a restart, a written command not yet settled is settled from what the gateway reads from then on: with no reading of the process value it is sealed not reached once its settle time is over (the safer report). |
| 17 | Values beyond Int16 without a new record version: the sealed command value stays one signed 64-bit number, its meaning set by the target's payload encoding (the CLR's value model: integers of every width, U64 as its bits, bool 0/1, F32/F64 as exact IEEE bits). A point names its `datatype` (default `i16be`, today's); limits, step and tolerance are numbers. A read-back matches only the very same value. Integers beyond 2^53 cannot be asked for as a number (refused). Text, JSON and bytes are not writable. |
| 18 | The screen does not check whether a number fits the point's datatype (it does not know it): the gateway refuses one that does not fit, sealed as refused input. |
| 19 | The Modbus TCP write driver speaks the reader's address grammar (PLC4X, namespace `modbus-tcp`: `4x00001`, `holding-register:1`, `0x00001`, `coil:1`, 1-based), so a write is read back on the very channel it wrote. Coils by FC05, one register by FC06, more by FC16; 32/64-bit word order is a setting. Loopback only (simulators only, like the OPC UA write demo), with explicit consent: Modbus has no security. |
| 20 | The write pipe's open frame carries the point's encoding (`encoding`, absent = `i16be` for older packages and hosts): before, the package side rebuilt every target as Int16, so a typed value was misread inside an installed write package. Found while wiring business writes; fixed, and the end-to-end test now writes a float point through the whole pipe. |
| 21 | The Sparkplug write package gives each point's process its own broker client id (the configured id plus a short stable tag of the point): with one id, the second point's connection closed the first one's session and its writes went unacknowledged (uncertain). |
| 8 | Approvals per point per second became a point setting, `writes_per_s` (default 4, today's fixed number). The gateway-wide 10 per second and 20 per person per second stay fixed for now (listed under Not moved). |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| Approval is not sending: queue per point in approval order, refuse, busy or replace, sealed cancellation (expired, replaced, restarted, rechecked) | kyubi-command `approval_queue` (incl. 32 concurrent requests and dispatches) | 85d82d36 |
| Gateway end to end: broker, installed Sparkplug package, the test as device; every hostile case; exactly three writes reach the device | kyubi-gateway `write_path` | 4ec48148, f228e1fc |
| Writes screen reaches the gateway: folder intake package, writes port on the policy seen, requesters and approvers from the gateway | kyubi-command-inbox, kyubi-role-screen `writes` | e03d9c15 |
| Writes screen: Approve and write, Refuse, Ask for a value | Vitest "Writes actions"; design-system.cy 22/22 | f228e1fc |
| Rule suggestions through the same queue | native-write-suggest `suggest` | f228e1fc |
| Written and reached: PV within tolerance in time, else not reached plus alarm | kyubi-command `after_the_read_back…`, `write_path` | f228e1fc |
| Values beyond Int16 (every integer width, bool, f32, f64), exact read-back | contract `every_number_encoding_round_trips…`; driver value tests; OPC UA `simulator` (asyncua, `--ignored`) | caa421a2, this commit |
| Tutorial | docs/tutorials/039-write-path.md | 2dc6075b |
| Typed values through the package pipe (encoding in the open frame); one broker session per Sparkplug point | `write_path` (a float point end to end), write-process `the_package_side_target_holds_the_points_encoding` | this commit |
| (c) Modbus TCP write driver: coils, registers, 32/64-bit words, exceptions, uncertain on silence | native-modbus-write `simulator` (a Modbus TCP device in the test) | b53e0e23 |

Proof (rule 16): `python3 tools/affected.py --base origin/main` at caa421a2: 92 crates, 419 `test result: ok`, only the known Windows-only kyubi-base failure; its web check then found one `px` in the new styles (fixed, this commit), after which `tools/checks.py web` passes (Vitest 193, design-system 22/22). OPC UA simulator test run with asyncua: 1 passed.

## Not covered (open)
- openMAINT work-order write (business write) is still to come; Modbus TCP is built.
- PV pairing reads point data, not yet the model's SP→PV relation (decision 15).
- The OPC UA simulator test needs Python with asyncua, so it is `#[ignore]`d by default.
- The gateway runs one intake: screen inbox or MQTT, not both (decision 9).
