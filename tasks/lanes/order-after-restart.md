# A restart never makes a destination see time run backwards
Status: BRIEF

Branch: main-work/order-after-restart, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/order-after-restart.md and build it.`

## Brief
Goal: store and forward keeps order through a restart (WANT 2a3, "Never break"). Found on a
real broker on 2026-11-15: after Kyubi was stopped with readings still to send and started
again, the MQTT destination with its own names published the newest reading first, then the
older ones, then the newest again.
Evidence (the reviewer holds the files): case `mqtt-own-names`, deep run. Log head was 414
when Kyubi stopped; the destination had confirmed less. Messages received by the collector
on one topic `plant-data/_raw/iec104/1%2F1/state`, in arrival order by `seq`:
... 373, 374, 375, 414, 376, 377, ... 413, 414, 417 ...  (the two 414 payloads identical,
`"source":"live"`). Nothing was lost. The smoke check said "consumed sequence is missing or
reordered". The short run passed; it only shows when a restart meets a backlog.
Covers: every destination package, through the shared contract; the fix where the cause
is. Does not cover: the destination host's waits, batches and restarts (another branch).
Build on: crates/kyubi-mqtt (kokonoe_payload.rs `replaces_latest`, the projection and the
state/latest publishing, kokonoe_position tests), kyubi-sink-process conformance.rs, the
loopback brokers that already exist for MQTT and Kafka.
Change:
1. Find why a reading ahead of the confirmed position reaches the broker before the ones
   behind it after a start, and say the cause in one sentence in Result. Suspect first: the
   "latest state" of a channel being published from the log head at start-up while the
   backlog is still to send.
2. Fix it at the cause. Rule to hold for every destination: on any one topic or key, what is
   published never goes back in log order, except an exact repeat of the last thing sent.
   If a "latest value" must be shown early, it is not sent on the stream that carries the
   backlog, or it waits until the backlog reaches it. Decide, and say why in Result.
3. The shared contract gains the scenario, run unchanged by every package: stop with a
   backlog, start, record everything the far side receives per topic or key, assert the
   rule in 2 and that nothing is missing. The MQTT loopback cases run it without Docker.
What breaks (each needs a test):
- load: 10,000 records behind at the restart, several channels: order holds per channel.
- kill, not a clean stop, at a random moment, five times: order holds, nothing missing.
- far side: the broker also restarts while Kyubi catches up; retained messages on it.
- hostile: a retained message already on the topic that is newer or older than the log.
- a month of running: whatever remembers "last sent per topic" has a limit.
Settings, not code: anything about when a latest value may be published.
Don't: loosen the smoke check; drop the latest-state feature silently; change the log.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings; cargo test for
the crates touched. Say exactly what you could not run.

## Result
(builder: cause in one sentence; per "What breaks" line, what happens and the test.)
