# Store changes while accounting for every input

Reporting by exception is like keeping a meter reading when it changes, plus a sealed
receipt counting the times it stayed within its allowed band. It reduces history rows;
it does not pretend that discarded intermediate values can be reconstructed. Independent
compressed blocks make the retained evidence smaller before optional encryption.

## Try it

Use a disposable simulator, never a plant connection. On the Mac mini (or another build
machine), open this checkout and run:

```text
python3 tools/build_setup.py -- python3 tools/smoke/store_changes.py
```

On Windows use your installed Python 3.11+ command instead of `python3`. To use binaries
already built by the scoped gate, append `--no-build`. The existing source harness creates
its own temporary workspace, starts the loopback simulator, reviews/installs its package,
configures a connection through `connections template/review/apply`, then runs the normal
collector. It stops only its own processes and removes successful disposable evidence.

The simulator increases a counter by one. This example's `reporting.toml` allows an absolute
band of ten fixture counts, so within each context revision successive full history readings differ by more than ten.
`read` also shows `unchanged xN since ...` receipts, each accounting for its batch's repeats.
Expect an aggregate line (the counts depend on scheduling), followed by:

```text
REPORTING CLI: ... changes; ... count receipts; chain verified
STORE CHANGES CHECK PASSED
```

## Use your own reporting policy

Place `reporting.toml` beside your site configuration before restarting the collector:

```toml
[defaults]
absolute = 0.0
percent = 0.0
heartbeat_ms = 60000

[[point]]
device = "connection-id"
adapter = "installed-adapter-id"
address = "exact-point-address"
absolute = 0.5
unit = "source-unit"
percent = 1.0
```

The shipped `config/reporting.toml` owns defaults and capacity/decode bounds. Absolute and
percent bands combine as the larger threshold. With both zero every value change is kept;
quality/status changes and incoming heartbeat values are always full readings. To convert
units select `[units] directory/packs` and a point's `measure` from an existing unit pack.
No selected pack invents unit conversions. Effective policy evidence is sealed at run start.
Compression level belongs to `storage.compression_level` in the reviewed host settings.
Data that does not become smaller stays in its original form, including a valid record
near the frame limit. Compression does not reduce the accepted raw-record capacity.

## When something goes wrong

Invalid/unknown policy fields, zero heartbeat, invalid units or oversized settings refuse
startup with a cause. Capacity or conversion uncertainty retains full inputs and warns once.
Gaps, restarts, context revisions and receive-clock regression start new baselines. Failed appends do not commit
counts or source positions; malformed compressed data or missing encryption keys refuse.

Current values and independent command readback use the exact latest received observation
carried by a receipt, with that receipt's own evidence reference. History contains changes
and heartbeats. Evidence retains every receipt. A legacy SQL profile without an explicit
history-statement classification refuses receipts until reviewed; it never silently adds
them as history. Small batches and retained sender identities limit storage savings.
