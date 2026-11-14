# Sources and writes that cannot hurt a machine or get stuck
Status: BRIEF

Branch: main-work/source-safety, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/source-safety.md and build it.`

## Brief
Goal: Kyubi cannot be set to read a machine controller too often, a source that sent rubbish
once is read again without a person, and a write with no clear answer does not hold its
target forever (WANT 2a3c health, never-break list).
Covers: the shared source host, source policy, the command coordinator. Does not cover: any
protocol package's own code, destinations, the log.
Build on: crates/kyubi-core/src/installed_sources.rs (SourcePolicy: interval_ms, reconnect_ms;
admission.max_input_poll_ms is today an upper bound only), config/host-defaults.toml,
crates/kyubi-source-process (error classes near source.rs:65-88, retry near :520-540),
crates/kyubi-bin/src/run_sources.rs:386-411, the OPC UA backoff as the model for backoff,
crates/kyubi-command (coordinator.rs, ledger.rs: the "uncertain" state).

Change, part 1, reading rate:
1. A lowest allowed read interval per device, a setting in host defaults that a package
   profile may raise but never lower; a configuration below it is refused at load with a
   plain cause. One budget per device address across all its connections, not per connection.
Change, part 2, coming back:
2. Reconnect waits grow (backoff with a ceiling, both settings) in the shared host, for every
   package; the fixed interval goes.
3. A terminal error (rubbish, wrong protocol) seals one Failed record, then the source is tried
   again after a long wait (a setting) instead of never; `status` shows the cause and next try.
   A limit on restarts per hour (a setting) turns a crash loop into one alarm.
Change, part 3, writes:
4. An uncertain or awaiting-readback command releases its target after a stated time (a
   setting): the outcome stays "uncertain" in the ledger, is never resent, and one record
   says a person must check the machine.

What breaks (each needs a test through the shared source suite or the command tests):
- load: 50 connections to one device address: total reads per second stay under the budget.
- far side: down for 100 tries: waits grow to the ceiling, one outage record, no lost readings
  after it returns (history backfill as today).
- far side: rubbish once, then healthy: read again without a restart by hand.
- far side: package crashes at every start: restarts stop at the limit, one alarm.
- hostile: interval 0, 1 ms, a negative or huge number, a device address written two ways:
  refused or counted as one device.
- write: no answer ever arrives: target free after the timeout, command never sent twice,
  also after a kill and restart in the middle.
- a month of running: no counter, list or record here grows without a limit.
Settings, not code: every interval, ceiling, limit and timeout named above.
Don't: put protocol knowledge in shared code, resend a write, weaken an existing check.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings; cargo test for
the crates touched, with KYUBI_TEST_PLUGIN_PYTHON set so process tests do not skip. Say
exactly which tests you could not run and why.

## Added 2026-11-14 16:15 (reviewer)
One place for waiting and retrying. The growing-wait logic of part 2 goes into one shared
piece that takes its numbers from settings and its time from an injected clock, with no
knowledge of sources, so the destination host can use the same piece next. Promote the
OPC UA backoff to that piece and make OPC UA use it; do not write a second one. Leave the
destination host itself alone (another branch is changing it).
"Reading-rate floor" means a lowest allowed interval between reads, never a minimum number
of readings. A configuration below it is refused at load, not silently slowed.

## Result
(builder: commit per part; per "What breaks" line, what happens and the test that proves it;
"assumed" is not accepted.)

### Part 1 result
Implemented shared read-start admission by explicit `policy.device_address`, with
canonical host/IP identity across connection IDs, ports and URI spellings. Active
profiles share their slowest interval; cancelled waits create no burst. Missing
physical identity and below-floor intervals fail before live-source launch. The
old upper poll-interval bound no longer prevents a profile choosing a slower read.
Host controls are captured settings, included in the runtime digest; only the read
floor is active in this part (the remaining settings support the following parts).
Proof: real-process shared-host cases cover fifty connections and unchanged rejected
profiles; paused-clock gate tests cover fifty aliases, slower-profile removal,
reconnect and cancellation; hostile intervals cover zero/negative/1 ms/overflow.
Configuration library: 30 passed; core address test passed. Tutorial:
`docs/tutorials/source-safety.md`. Full WAL checks still require trusted storage;
this environment's overlay is refused, with no unsafe override. No Windows run.

### Part 2 result
Promoted the existing transport Backoff and Jitter into protocol-neutral
`kyubi_core::retry`; OPC UA now uses that exact shared implementation. Scheduling
takes an injected monotonic Clock and policy numbers. No destination host was edited.
The source host uses it for growing waits, capped at `max_fault_wait_ms`; successful
Open alone does not reset the wait. The bounded rolling-hour restart budget is not
reset by recovery. At exhaustion the source stops with one terminal error, handled
by the existing single-alarm feeder path.
Malformed data and wrong-protocol/configuration failures during a running source
now emit one retryable `ReadFailed` lifecycle record per fault episode, then retry
after `malformed_retry_ms`. This record does not falsely close the ownership epoch.
The feeder waits for its sealing receipt before polling the source again. Status
cache, CLI and source details show the fixed cause and next try; recovery clears it.
Load-time invalid settings still fail at load. Sealing/foreign-ownership failures
are not converted into retries.
Proof: six shared-host real-process tests pass, covering the fifty-connection
budget, hostile settings, malformed-then-good AND wrong-protocol-then-good,
100 far-side failures with one gap and all resumed payload bytes, and a child
which crashes every time (initial child + exactly two allowed restarts, then stop).
Injected-clock tests prove 100 waits grow to the ceiling, the rolling-hour boundary
and recovery behavior. The shared window holds at most its configured count during
31 simulated days. Feeder test proves sealing blocks further polling and its
crash-limit terminal route raises exactly one alarm. Status cache roundtrip passes.
Core: 138 library, 2 source encoding, 1 adapter-agnostic guard pass. Connectors:
116 library tests pass, retaining the promoted jitter tests in core. TUI: 10 library
and 5 operate tests pass. All-target Clippy and formatting pass for touched crates.
Full source suite was attempted: 11 library and 35 session cases pass; the outage
library test and WAL-backed installed qualification both fail solely because the
real storage guard refuses overlay (`UnsafeStorage`). Existing ignored conformance
entry was not run. Docker and Windows were not run; no durability override used.
Hourly-accounting follow-up: restart slots are charged when reconnect begins,
after its scheduled wait, rather than when its preceding fault was detected. An
injected-clock regression distinguishes an hour since the fault from an hour since
the actual restart. Three source retry unit tests and all six real-process host
cases pass after this correction; the stopped state remains latched.
