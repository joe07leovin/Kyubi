# Side task — finding devices on the plant network, safely
Status: BUILT

Branch: `main-work/finding-devices`, made from origin/main. WANT 2a3a3e, whole item. Main-line
work in a side window: shared crates may be edited, only those named under "May edit". The
reviewer re-checks everything on the laptop before it merges.

## Brief
Goal: Kyubi can say which devices exist on a plant network without ever putting that network
at risk, and everything it finds is a proposal a person connects, never a connection.
Today Kyubi lists the points inside a device once it is given the address; it cannot find the
device. A plant network holds old and fragile controllers: one careless scan can stop a line.

Read first: WANT.md 2a3a3e, 2a3a3c and "Never break"; rules.md 8 to 13; how a reader package
declares its capabilities and its setup as data (`crates/template-source`,
`connectors/template-source`); tasks/lanes/finding-files.md (a sister task: do not build the
file walker here, take addresses from what it and names-from-files already produce).

Three ways of finding, in this order, each one off until a person turns it on:
1. No traffic. Addresses from files the site already has: an asset list, a switch or DHCP
   export, the PLC project files already read as names. Nothing is sent on the network.
2. Listening only. Announcements devices already send. Kyubi receives; it never answers.
3. Asking. Only on a range and at a pace a person approved and signed; one gentle read-only
   question per address; never a port sweep; every question logged as a sealed record; stopped
   at once by one command. A "never ask" list of addresses and ranges is always obeyed, and a
   range that overlaps it is refused with the overlap named.

Change:
1. Contract. How to listen and how to ask are capabilities a reader package declares, as
   data plus one small trait in its own file beside the existing source contract (task 023
   is changing that contract at the same time: add a separate file, do not edit the Read
   path). The engine knows no protocol; a package without the capability finds nothing.
2. What is found is a proposal: address, what answered or was heard, which installed reader
   fits and why, how it was found (file, heard, asked), and the confirmed device it most
   resembles, with the reason. Seen twice is one proposal; a device that stops answering is
   flagged, never removed.
3. Approval. The range, the pace and the never-ask list are a signed site setting with who
   and when; without one, way 3 cannot start. Pace and limits are policy data, none in Rust.
4. Nothing connects. Turning a proposal into a source is the existing setup path and a
   person's action.
5. CLI only: show what was found and how; approve a range; stop asking; edit the never-ask
   list. Plain words.
6. Proof: a simulated network in the smoke run (loopback devices from `template-source`,
   one of them on the never-ask list, one that answers slowly, one that is only in a file).

May edit: `kyubi-core` (a new file for the capability and the proposal type only),
`kyubi-source-process`, `template-source` and its connector, `kyubi-bin` (commands and
composition), `kyubi-config` (the signed setting). No vendor or protocol name in a shared
crate; the adapter-agnostic guard passes.

Don't: scan ports; ask an address outside the approved range or on the never-ask list; ask
faster than the approved pace under any error path; connect to anything; build a screen;
touch WANT.md; change the Read path of the source contract.

Check:
- format, clippy -D warnings, tests of every touched crate; the guard passes.
- Tests that fail if the safety rules break: no question leaves before an approved range
  exists; none goes to a never-ask address; the count of questions over a run never exceeds
  the pace; "stop" ends asking within one interval; every question has its sealed record.
- A reader copied from `template-source` under a new name gains finding with no shared edit.
- Tutorial `docs/tutorials/finding-devices.md` (rules.md 12): find one device from a file,
  hear one, approve a small range and find a third, see the never-ask device skipped, stop.
- Say in Result exactly which checks could not run in this window and why. Do not weaken a
  guard to get a pass.

## Result
Built (Linux window, branch `main-work/finding-devices`; not pushed).
- Contract: `kyubi-core/src/finding.rs` (new, registered in lib.rs): `Finder` trait (declare /
  listen / ask), its own framed exchange (`FindRequest`/`FindReply`, started by `KYUBI_FINDING`
  in the child environment, beside the source exchange; Read path untouched), the declaration
  (plain-words ways), and the proposal `Book` (address, how found file/heard/asked, what
  answered, reader and why, evidence, resembles + reason, seen count, silent flag). Seen twice
  = one proposal; silence only flags an asked device; nothing is ever removed.
- `template-source`: `connectors/template-source/finding.toml` (one port asked, where
  announcements arrive, plain words) read via `kyubi_source_process::data`; `Finding` asks by
  opening that one port and reading the greeting (writes nothing), listens on UDP (sends
  nothing), loopback only; simulator gains `--slow-ms`, `--announce`, and prints one
  `QUESTION from` line per knock. A package without the capability finds nothing.
- Shared host `kyubi-source-process/src/finding.rs`: package `serve`, host `Process`
  (`Factory::finder`, no credentials captured), `listen`, sealed question record `Journal`,
  and `ask`, the only way a question leaves. Signed setting `kyubi-config/src/finding.rs`
  + policy data `crates/kyubi-config/finding.toml` (fastest pace, longest wait, range size,
  list sizes, listen window; a site file `finding/policy.toml` replaces it).
- CLI (`kyubi finding`): show, on/off files|listen, from-names (addresses from files already
  read as names: `names::file_rows`, no new walker), listen, approve (review digest, then
  `--confirm` signs with who/when), ask, stop, never-ask add/remove. Nothing connects.
Safety rules, where enforced and tested (all PASS):
- No question before a signed range: `Setting::gate` (no approval, broken seal, or policy
  no longer met = refusal), checked before launch and before every question.
  `no_question_leaves_before_an_approved_range_exists`, `a_reader_without_the_asking_capability_finds_nothing`.
- Never-ask wins: re-read before each question (also after the pace wait); an approval over
  it is refused naming the overlap; removing an entry withdraws the approval.
  `never_ask_address_gets_no_question_even_when_added_mid_run`, `overlap_with_never_ask_is_refused_naming_the_overlap`.
- Pace: the k-th question never starts before start + (k-1)*every; slot taken before the
  record and the question, one question per address, failures/timeouts/slow answers never
  retried; host wait capped at the pace. `question_count_never_exceeds_the_pace_on_any_error_path`
  (answers, failures, hangs, silence, slow answers; 20 questions all >= pace apart).
- Stop: withdraws the approval; the run ends at the next slot. `stop_ends_asking_within_one_interval`.
- Sealed record before sending: SHA-256 chained, fsynced line per question (and outcome);
  a broken chain refuses asking. `every_question_has_its_sealed_record_written_before_it_is_sent`.
  Mutation check: removing the pace wait fails 3 of these 6 tests.
- Real package over loopback: `simulated_network_found_by_listening_and_approved_asking_only`.
Checks: fmt --check PASS; clippy -D warnings (core, config, source-process, template-source,
bin, all targets) PASS; tests kyubi-core 212, kyubi-config 67, kyubi-source-process 40,
template-source 2, kyubi-bin 245 passed, 0 failed; adapter_agnostic PASS.
Smoke: new case `template-source-finding` (fixture `connectors/template-source/finding_network.py`
via `prepare_commands`, run.py unchanged): devices 127.0.0.2 answers, .3 slow, .4 never-ask
(log proves no knock), .5 announces, .6 only in an asset list, .7 the connected line2; also
mid-run stop (ended 2.0 s after stop at a 2 s pace), silent device flagged and kept, no
connection created. PASS short and deep; `template-source` PASS short and deep.
Copy test: template-source copied as copy-source (rename only inside the copied folders):
its conformance and finding tests PASS, smoke `copy-source-finding` PASS short/deep; copy
removed, Cargo.lock restored.
Tutorial `docs/tutorials/finding-devices.md`: followed end to end on Linux, outputs as stated.
Not run here: the PowerShell lines (no PowerShell in this window); Windows reviewer to follow.
Open points for review: (1) the sealed question record is a chained, fsynced file in the state
folder, not a record kind in the fact log (that needs a new `Record` variant, outside "May
edit"); (2) the fixture's own state uses a short path in both smoke shapes (the deep shape
applies to the normal source part of the case); (3) "signed" = reviewed digest + who/when +
seal, as elsewhere; there is no cryptographic key.

## Review
