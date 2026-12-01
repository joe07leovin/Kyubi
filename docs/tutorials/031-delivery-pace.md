# Delivery that finds its own pace

Think of a waiter carrying plates from the kitchen. While every table is served on time,
the waiter takes one more plate per trip. When a table is slow to clear, or a plate comes
back, the waiter halves the load at once, then builds it up again. Nobody tells the waiter
"always carry six"; the tray (how much fits) is the only fixed limit.

Kyubi delivers to every destination (database, broker, webhook) the same way. Two sizes
adjust themselves from each confirmation the destination sends back:

- the **batch**: how many records go in one delivery;
- the **in-flight window**: how many messages a package keeps on the wire before it waits
  for answers (Kafka and MQTT; the others answer one batch at a time).

While confirmations come back steadily, both grow one step. A timeout, a refused record, an
error, or a confirmation that takes clearly longer per record than usual cuts them sharply.
They never go past the host's ceilings (`config/sink-process-defaults.toml`), past what fits
in one request, or past the memory all destinations together may hold for unconfirmed
batches. A package's own numbers are only where it starts. Order, bookmarks and "each
record once" work exactly as before: only how many records travel together changes.

## Try it

Open Windows PowerShell in the checkout, with the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
$env:KYUBI_TEST_PLUGIN_PYTHON = $python
& $python tools/build_setup.py -- cargo test -p kyubi-sink-process --lib adapt
```

These check the rules themselves. Expect:

```text
test adapt::tests::a_batch_cut_by_bytes_holds_at_what_fits ... ok
test adapt::tests::a_destination_that_uses_a_smaller_window_sets_the_window_ceiling ... ok
test adapt::tests::a_slow_first_batch_does_not_hide_a_later_slowdown ... ok
test adapt::tests::flapping_latency_changes_the_sizes_within_a_stated_bound ... ok
test adapt::tests::growth_stops_at_the_latency_target ... ok
test adapt::tests::rising_latency_timeouts_and_errors_cut_sharply_to_the_floor_at_most ... ok
test adapt::tests::settings_that_cannot_work_are_refused_by_name ... ok
test adapt::tests::steady_confirmations_grow_additively_up_to_the_ceiling_not_past_it ... ok
test result: ok. 8 passed; 0 failed
```

Now a real destination package, run as its own process, behind a far side the test speeds
up and slows down:

```powershell
& $python tools/build_setup.py -- cargo test -p kyubi-sink-process --test main installed::unregistered_installed_package_delivery_contract
```

Expect `test result: ok. 1 passed` after about a minute. In that run, 4,000 records go
through five stages:

1. Another destination holds nearly all of the host's delivery memory: every batch stays
   within the bytes that are left.
2. The memory is free again and the far side is fast: batches grow one step at a time and
   stop at the host's ceiling.
3. The far side becomes four times slower per record: the batch is cut.
4. The far side flaps between fast and slow on every batch: at most one cut per few
   confirmations, never a slide down to one record.
5. The destination is started again: it starts from the package's own starting numbers.

Every record arrives exactly once, in order. The same stages run unchanged for every
destination package, for example Kafka against its loopback broker:

```powershell
& $python tools/build_setup.py -- cargo test -p kyubi-kafka --test conformance installed_kafka_delivery_contract
```

Expect `test result: ok. 1 passed`.

## What you see on a running Kyubi

`kyubi status` shows, for each destination, the sizes it settled on, the smoothed time one
batch takes to be confirmed, and the records per second it delivers:

```text
  my-kafka: batch 1024 records | in flight 1024 | latency 52.105 ms | 7236 records/s
  my-database: batch 288 records | in flight the package's own | latency 41.000 ms | 4012 records/s
```

The line appears after the first confirmed batch. After a restart of Kyubi the sizes start
again from the package's starting numbers and find their pace within a few seconds.

## The settings

They are in `config/destination-host.toml`, beside the other bad-day settings, and a site
replaces them the same way (see the destination host tutorial):

```toml
min_batch_records = 1       # sizes are never cut below these
min_in_flight = 1
grow_after = 2              # steady confirmations before one growth step
grow_batch_records = 32     # one growth step
grow_in_flight = 8
keep_percent = 50           # a cut keeps half
latency_rise_percent = 50   # 50 % slower per record than usual (plus its usual spread) is "rising"
smoothing_percent = 20      # weight of the newest confirmation
ack_target_percent = 20     # no growth once one batch takes a fifth of its deadline
delivery_memory_bytes = 268435456  # unconfirmed batches, all destinations together
```

## When it goes wrong

- A setting that cannot work stops `kyubi kokonoe run` before anything is sent, naming it,
  for example `keep_percent must be 1..=99` or `delivery_memory_bytes is smaller than one
  request`.
- `delivery_memory_bytes` under `[destinations.<id>]` is refused (`destination-host
  settings are invalid`): it is one budget for the whole host.
- A destination that answers ever more slowly ends with batches of `min_batch_records`; one
  record that still cannot be confirmed in time stops it with one alarm, as before.
