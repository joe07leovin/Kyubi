# Business writes: an openMAINT work order through approval
Status: BUILT 2026-11-22 (write path part (c), owner via the reviewer 2026-11-22)

Branch: main-work/business-write, from main-work/write-path (it uses that lane's queue, inbox
intake and Writes screen). Never push to main.

## Goal
A person, or a rule, asks Kyubi to open a work order in openMAINT ("pump P-101 vibration high,
inspect"); a second person approves it on the Writes screen; the gateway sends it once through
a business write package, reads it back from openMAINT through the normal reader, and seals
how it ended. Same rules as device writes: never late, never twice, uncertain stays uncertain.

## What exists (library only, nothing wired)
kyubi-command: `BusinessWrite`, `BusinessWriteDriver`, `BusinessReadbackVerifier`,
`BusinessCoordinator`; kyubi-gateway: `BusinessWorker`; kyubi-business: action requests and
targets. The reader side: `native-http-json` with the openMAINT profile (cards, workflow
instances). No business write package, no pipe for one, no gateway or screen wiring.

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | The business write pipe (write-process): a package that writes business records, beside the device write pipe; its declaration says which actions it offers |
| 2 | Generic HTTP JSON business write in `native-http-json`: actions as data (method, path, body from parameters, the revision guard, where the new id is); no vendor in code |
| 3 | openMAINT profile: "open a corrective work order" (`POST processes/{class}/instances`), cited from CMDBuild REST v3; read back as an instance by the existing reader |
| 4 | Gateway: business targets as data; request, approve, refuse, queue, expiry, restart as for device writes; read-back verified against the reader's record |
| 5 | Writes screen and rules: business requests shown and decided like device writes; a rule's `suggest_work_order` |
| 6 | Simulator end to end (a loopback openMAINT stand-in), tutorial, proof |

## What breaks (rule 14)
| Case | Expected |
| --- | --- |
| The record changed since it was read (revision) | refused before sending, sealed |
| An action the profile does not offer, or a hostile field | refused, sealed as refused input |
| openMAINT answers an error | rejected, with its status |
| No answer after sending | uncertain; never resent |
| The same request after a restart | the same receipt |

## Reviewer's conditions (2026-11-22)
Reuse the write path's queue, limits, two-person approval, expiry, exactly-once and read-back
(no second approval system); one generic business write contract with vendors as data profiles
(openMAINT first; Maximo, eMaint later as profiles, no vendor code path); "reached" for a work
order = the system reports it created and the id is read back.

## Design (decisions, the safer option)
| # | Decision |
| --- | --- |
| 1 | A business write is a command like any other, on the same coordinator, queue and approval: its target is a business point (device = the business system, address = the profile's action, e.g. `open-work-order`, encoding JSON) and it carries its parameters (a bounded JSON object) sealed with the request. The existing `BusinessCoordinator` is not used (it would be a second approval system). |
| 2 | Limits for a business point are data in the profile: which parameter fields an action takes, each field's kind and length; range and step do not apply. No device reading is needed before sending; the approval is checked against the parameters shown. |
| 3 | The package answers "created" with the far side's id; the gateway seals it with the result. Read-back: the business reader's next record with that id seals `Reached` ("created, id read back"); none before the settle time seals `NotReached`. |
| 5 | A business request is sealed in the same command audit under its own tag (4): the request, then its parameters. A device request keeps tag 1 and exactly its old bytes, so the known-answer tests and old logs read as before; an older reader refuses a business request rather than misread it. |
| 6 | The write side is its own package crate, `native-http-json-write`, not a second binary inside the reader: one manifest per package (resource Write vs Read) and packages never depend on each other. Generic like the reader: actions, fields, body, id pointer and revision guard are profile data; openMAINT's is `connectors/native-openmaint/write.json`. |
| 7 | The pipe carries a business write's parameters as JSON text in the write frame (absent for a device write, so device frames are unchanged) and a new `created` outcome with the id. A device write answered `created`, a business write answered `accepted` with no id, or an id that is empty, over 128 bytes or holds control characters, is sealed `Uncertain`: never claimed, never resent. |
| 8 | openMAINT's field names (`CI`, `ShortDescr`, `Priority`) and the `_advance` flag follow the CMDBuild REST v3 manual cited by the reader profile; they were not re-checked against a live server from this sandbox. A site with other attribute names changes the profile, not code. |
| 9 | A gateway names its business package beside its device driver (`business_driver`, its own settings file naming the write profile); a business point is `datatype = "json"` with a `record` binding (the reader's scope, instance, kind) and a settle time, never a process value. One point per system and action. |
| 10 | A package runs with an empty environment, so the profile's credential (`env:OPENMAINT_SESSION`) is resolved by the gateway from the pin's `credentials` and handed over in the open frame only (`secrets`, printed by reference, never by value). |
| 11 | A request names a device point's `value` or a business point's `parameters`, never both: either the other way is refused before it is taken (a missing value is never read as 0). |
| 12 | Read-back: the gateway keeps the reader's created ids for business points (bounded by `business_limits.created_ids`); one lost to the bound ends as not reached, never as reached. |
| 16 | Review on Windows (2026-11-22): the business limits are settings, not constants: the gateway's `[business_limits]` (`parameters_bytes`, `external_id_bytes`, `created_ids`), required with a business point; the contract takes the limit from its caller. The HTTP write tells "not sent" from "uncertain" by stage: a `connect_timeout_ms` setting (below `timeout_ms`) bounds reaching the system, and the client's connect stage, not an OS error kind, decides `NotConnected` (Windows retries a refused connect for seconds, which ran into the whole answer's time). |
| 13 | Writes screen: a business request shows "Create in <system>: <action>" and its fields, and is approved or refused like a device write; a business point lists what it does instead of limits and is left out of the "ask for a value" form (a business record is asked for by a rule or a requester's system with its fields). A form for fields from the profile is not built yet. |
| 14 | A rule suggests a work order with `suggest_work_order` (`point`, `fields`, `reason`) through the same write-suggest output as `suggest_write`: one request per action, asked by the rule, never approved by it; fields and a value together, or no fields, are unusable. |
| 15 | The approval's reading became optional and a request carries its parameters: old logs keep their exact bytes (re-encoding checks pass); only the debug text in the old-log fixture shows `Some(…)` and `parameters: []`, updated. |
| 4 | The business write package is the generic `native-http-json` (actions as data: method, path, body from the parameters, where the id is in the answer); openMAINT is its first profile; nothing names a vendor in code. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| A command can carry a business point's parameters (a bounded JSON object), sealed with the request (audit tag 4); device requests unchanged | contract `a_business_request_seals_its_parameters…`, known-answer and old-layout tests unchanged | step 1 |
| Business review needs no reading (approval tag 5), keeps two-person approval and rate limit; dispatch seals `Sending` (tag 9), never `Attempt`; `Created(id)` (code 5) → Confirmed; `Found` (tag 10) with the same id → Reached, once; no read-back in the settle time → NotReached | `a_work_order_is_approved_without_a_reading…`, `a_work_order_whose_id_is_never_read_back…`; screen-reads, role-screen, engine-api, web vitest 197 ok | step 2 |
| Generic HTTP JSON write package (`native-http-json-write`), openMAINT write profile; parameters and `created` on the pipe; fields outside the profile never sent; error → Rejected(status); down → NotConnected; silent / no id → Uncertain, sent once; revision 412 → Rejected; open refuses unknown action, plain HTTP off loopback, wrong API directory, missing credential | `native-http-json-write/tests/loopback.rs` (5), architecture 34 ok, write-process, command, gateway, modbus-write ok | step 3 |
| Gateway business points: own package pin and credentials, `json` points with a record binding; request with fields, second-person approval, created once, Reached when the reader's record has the id, NotReached (and its alarm) when not, a field outside the profile never sent (Failed), a value on a business point refused, the same request again the same receipt | `kyubi-gateway/tests/business_write.rs` (gateway process, installed packages, openMAINT stand-in); gateway, contract, packages, architecture, clippy ok | step 4 |
| Writes screen shows a work order's fields, decided like a write; business points not offered for a value; rule `suggest_work_order` → one request with fields, no value | web vitest 198 ok (new work-order case), web contract regenerated, write-suggest 6 ok, screen-reads, role-screen, engine-api, front-door, clippy ok | step 5 |
| Tutorial `042-business-write.md`; proof `tools/affected.py --base origin/main` (94 crates): fmt, clippy, architecture ok; tests all ok except the known `run_kokonoe::collector_delivery_follows_synced_appends…` and the old-log fixture text (fixed, rerun ok); web check needs `docs/designs/kyubi-ui-v26.html`, which main removed in a175335a while `check_web.py` and `review-layout.cy.ts` still use it: run with that file restored locally (not committed), 203 vitest and 23/23 Cypress ok | `affected.py` log; `checks.py web` | step 6 |
| Windows review fix: limits as settings (`business_limits`), connect stage with its own setting-bound time; open refuses connect ≥ answer time | loopback 5 ok, contract (limit from caller), command, gateway (business_write end to end) ok; clippy Linux and Windows target clean | review fix |
