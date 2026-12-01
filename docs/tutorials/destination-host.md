# How Kyubi treats a destination on a bad day

Think of a courier with a delivery book. The book says which parcel went out last. If the
book is lost or smudged, the courier does not start again from parcel one and deliver
everything twice: they phone the office and ask. If a customer is slow to sign, the courier
brings fewer parcels per trip. If the customer's door stays shut, the courier comes back
later, waiting a little longer each time, and does not flood the doorstep when it opens.

Kyubi does the same for every destination (database, broker, webhook), in one place, so
every destination package gets it without writing any of it.

## What happens

- **A bookmark you can trust.** Each destination keeps a bookmark: the last record the far
  side confirmed. No bookmark means a new destination; it starts at the beginning of the
  log, or at "now", as the settings say. A bookmark that is damaged, unreadable, written for
  another log, or ahead of the log is never read as "start again": the destination stops,
  raises one alarm and waits for a person to choose. If the log itself cannot be read for a
  moment, Kyubi tries again; it never reads that as "empty".
- **A slow far side.** Batch size and in-flight window adjust themselves from every
  confirmation (see "Delivery that finds its own pace"): a timeout, a refusal, an error or
  rising latency cuts them, steady confirmations grow them back. One record that still
  cannot be confirmed in time after the stated tries stops the destination with one alarm.
  It was not refused, so it is not set aside.
- **Waiting and pacing.** After a failure Kyubi waits, a little longer each time up to a
  ceiling, with a random share so destinations that fail together do not retry together.
  After several failures in a row the destination is **down**: one "outage" line in the run
  log, one try per wait, and one "recovered" line when it answers again. The catch-up after
  an outage is held to a ceiling of records per second.
- **A destination that ends is started again.** Whatever ends a destination's work (an
  error, a crash in the package, an incompatible package version) it is started again
  through the same waits, at most a stated number of times per hour. Then it stops with one
  alarm and waits for a person. The other destinations keep going.
- **The package's own words.** The last few kilobytes a package writes to its error output
  are kept and shown with the cause, with credentials removed. A package that writes without
  end cannot fill memory or block.

## The settings

Shipped defaults are in `config/destination-host.toml` (times in milliseconds):

```toml
start = "beginning"         # or "now": where a destination with no bookmark starts
min_batch_records = 1       # sizes are never cut below these
min_in_flight = 1
grow_after = 2              # steady confirmations before the sizes grow one step
grow_batch_records = 32     # one growth step
grow_in_flight = 8
keep_percent = 50           # share of the sizes a cut keeps
latency_rise_percent = 50   # time per record this far above steady is "rising"
smoothing_percent = 20      # weight of the newest confirmation in steady latency and rate
ack_target_percent = 20     # no growth once a batch takes this share of its deadline
delivery_memory_bytes = 268435456  # bytes of unconfirmed batches, whole host
slow_tries = 5              # timeouts of one record before stop and alarm
wait_initial_ms = 1000      # first wait after a failure
wait_max_ms = 60000         # longest wait
wait_multiplier = 2
wait_spread_percent = 50    # random share added to each wait
down_after = 5              # failures in a row before "down"
records_per_second = 20000  # ceiling for catch-up
restarts_per_hour = 10      # restarts before stop and alarm
kept_output_bytes = 4096    # package error output kept and shown
```

A site replaces them with its own `destination-host.toml` in the delivery state folder
(`kokonoe/` under the state folder), optionally per destination:

```toml
start = "beginning"
[destinations.my-database]
start = "now"
records_per_second = 5000
```

## Try it

Open Windows PowerShell in the checkout, with the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
$env:KYUBI_TEST_PLUGIN_PYTHON = $python
& $python tools/build_setup.py -- cargo test -p kyubi-sink-process --test main -- installed::
```

This installs a small destination package and runs it as a real process. The run takes a
while (the slowest check sends 100,000 records at the package's own batch size, then
4,000 more two at a time). Expect:

```text
test hostile_package_replies_and_error_output_stay_bounded ... ok
test unregistered_installed_package_delivery_contract ... ok
test result: ok. 4 passed; 0 failed
```

What that run checked, in plain words:

1. Bookmark truncated, random bytes, 1 MB, for another log, ahead of the log, or unreadable:
   the destination stops with one alarm and resends nothing; after a person chooses, only
   the records after the chosen one are sent. A new destination set to "now" sends nothing
   old. A log head that cannot be read is retried. A save cut off half way leaves the old
   bookmark or the new one, never a broken one.
2. A far side that takes just under the time limit per record: batches shrink to one and
   stay there, every record arrives once, in order. A record that never finishes in time:
   stop, one alarm, nothing set aside. Sizes that find their own pace: see the delivery
   pace tutorial.
3. A far side down for 500 tries: the waits reach the ceiling, each try is one attempt and
   nothing more, one outage line and one recovery line, nothing lost.
4. Three destinations failing at the same moment: their next tries are spread apart.
5. 100,000 records behind an outage, sent at the package's own batch size, and 4,000 sent
   two at a time: all arrive once, in order, no faster than the pace, each within its
   time limit.
6. A destination that crashes at every start, beside a healthy one: three restarts, then a
   stop with one alarm; the healthy one delivers everything and is never restarted.
7. A month of running: counters stop at their limit instead of wrapping, waits stay under
   the ceiling, causes and the bookmark stay small.
8. A package that sends a huge or a malformed reply, writes 10 MB of error output, or exits
   with its last words: nothing hangs, nothing grows, and its words are shown without the
   credential.

The same checks run unchanged for every destination package, for example PostgreSQL against
its loopback simulator:

```powershell
& $python tools/build_setup.py -- cargo test -p native-postgres --test main conformance::installed_sink_shared_contract
```

Expect `test result: ok. 1 passed`.

## What you see on a running Kyubi

`kyubi status` shows each destination's state, with its cause and next try:

```text
  my-database: down | next try 1763200000000
```

The line above it ends with the cause, for example `| connection refused`. The states are
`delivering`, `waiting`, `down` and `stopped`.

When a bookmark cannot be trusted, the destination shows as stopped, waiting for a person,
with a cause such as:

```text
 | STOPPED, waiting for a person: bookmark ... is not usable: ...; choose where it continues with `kyubi kokonoe bookmark`
```

Choose where it continues: from the beginning (everything is sent again), from now
(nothing old is sent), or after a record number you know the far side has:

```powershell
kyubi kokonoe bookmark my-database 5120
```

```text
my-database: continues after record 5120 (5120)
```

A running Kyubi notices within one wait and continues from there.

## When it goes wrong

- `destination-host settings are invalid` when Kyubi starts: the site's
  `destination-host.toml` has a zero, a typo or an unknown key; the message names the line.
- `record N is after the last sealed record`: the number you chose is not in the log yet.
  Choose a smaller number, or `now`.
- `N is not beginning, now or a record number`: a typo in the last word of the command.
- `restarted 10 times within an hour; last cause: ...`: the package keeps ending. Read the
  cause and the package error output that follows it, fix it (often a package version that
  does not match the far side), then lift the stop with `kyubi kokonoe bookmark <name> now`
  or with `kyubi kokonoe resend <name>`.
- `record N was not confirmed within ... ms in 5 tries`: the far side cannot take even one
  record in time. Make the far side faster, or raise the package's confirmation time, then
  lift the stop the same way.
