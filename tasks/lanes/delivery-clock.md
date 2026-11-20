# Delivery contract on a test clock
Status: BRIEF (owner 2026-11-20: "we are testing from yesterday night")

Branch: main-work/delivery-clock, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/delivery-clock.md on branch main-work/delivery-clock, then build it.`

## Why
The shared delivery contract (kit in crates/kyubi-sink-process/src/conformance.rs and
conformance-load.toml) runs in about 12 places: installed_sink_shared_contract and
data_profiles_contract in native-influxdb, native-mysql, native-postgres, native-sqlserver,
native-webhook; kyubi-kafka; installed_sparkplug_delivery_contract (MQTT); template-sink
copied_sink_passes_unchanged_delivery_suite; the unregistered, link, JSON and site-key delivery
contracts. Each copy took 17-20 minutes on the laptop on 2026-11-20 (logs: "has been running
for over 60 seconds", "finished in 1,100-1,220 s"), because outages, reconnect backoff and
timers are real waits. Most of every night run is these copies.

## Build
1. The kit takes a clock it is given (the same port the production code already uses for
   backoff and timers, kyubi_core::retry and the runtime's time source; add one only if none
   exists, in the place the design rules allow). Every outage, backoff and timeout in the
   contract runs on a test clock that is advanced, not waited.
2. Same cases, same checks, same counts; nothing dropped or weakened. Each case still proves
   its outcome from what the destination received, not from the clock.
3. One real-time run of the whole contract stays, in one place only, run by the nightly full
   run (not by the affected run).
4. Any test over 10 s in the affected run after this is listed in Result with its reason.

Not in this lane: kyubi-core (the core split runs at the same time and owns it). If a clock port
must be added in kyubi-core, stop and write it in Result instead.

## Load and security (rules 14)
The contract's load and outage cases keep their sizes; only waiting changes. A race that the
real clock hid must show on the test clock: run the contract 20 times in a row, all pass.

## Done when
Every copy of the contract runs in under 60 s on the laptop (paste the times), the real-time run
passes once, 20 runs in a row pass, and the affected run passes.

## Result
(builder fills in)
