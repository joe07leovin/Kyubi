# A restart never makes a destination see time run backwards
Status: BUILT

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
Cause: at every start the MQTT publisher rebuilt its "latest per topic" view from all the
evidence it held, including records it had taken but the broker had not confirmed, and published
that view retained on the same `state` topic before the backlog, so the newest reading went out
first (the first batch after any start did the same, not only a restart).

Decision (step 2): the latest value waits until the stream reaches it. The view is rebuilt only
up to the confirmed position, so a start announces only what was already sent; each backlog
record becomes the retained latest as it goes out in log order. A separate "latest" topic was not
chosen: it would be a new customer-visible name, and every reader of the state topic would still
need the rule. Sparkplug gets the same bound; its birth is DBIRTH, a separate message type from
the DDATA stream, and now backlog DDATA is no longer marked historical against a view that ran
ahead. The cache keeps the latest *confirmed* record per channel so the bounded rebuild still has
it. Nothing about when a latest is published is left to decide, so no new setting: the existing
`view_rebuild_records` batch is the only knob. The latest-state feature stays (birth still
republishes the confirmed view retained, then `_status`). The log is unchanged; the smoke check is
unchanged.

The rule as built and checked (`conformance::forward_only`): on one topic or key a record arrives
for the first time only after every earlier record, and a record that arrives again is
byte-identical to its first copy. This is looser than "an exact repeat of the *last* thing sent":
after a kill, QoS 1 resumes from the confirmed position and resends records the broker took but
Kyubi never saw confirmed (e.g. 391..400 after 400). Making that stricter needs a position per
publish, i.e. changing the log/position, which the Brief rules out. Repeats are what the smoke
check already accepts ("identical-state").

Changed: kyubi-mqtt publisher.rs (`read_confirmed`, used by both rebuilds), sparkplug.rs,
package.rs (compaction); kyubi-sink-process conformance.rs (`Received`, `Fixture::received`,
`forward_only`, the restart-with-backlog scenario inside `contract`, so every package runs it
unchanged); far-side recorders for MQTT (fake broker), Kafka (independent consumer on the mock
cluster) and the sink template (its receipts file). Five old birth/gap/sparkplug tests asserted
the old order (state topic `3, 1, 2, 3`) and now give the publisher a confirmed position or
expect log order.

What breaks, and the test (all in crates/kyubi-mqtt/tests/installed.rs unless named):
- Contract scenario: stop with a staged unconfirmed batch (broker gone, no clean close), new
  readings, start, run to the head; far side checked per topic/key. `contract` in
  conformance.rs; passes for MQTT JSON and Sparkplug, Kafka, sink template, the sink-host
  fixture. Before the fix the MQTT JSON contract failed ("sequence 1 arrived after 2").
  Database and webhook destinations (Docker) keep no arrival order: `received` is `None` and
  the scenario checks every record is confirmed.
- load: 10,200 records over 4 channels, 200 confirmed, a staged batch, then 10,000 behind at
  the restart: order per channel holds, nothing missing, broker keeps the newest per channel;
  caught up in ~2.5 s here. `load_ten_thousand_behind_at_a_restart_keeps_order_per_channel`.
- kill: five cuts at random moments (seeded, seed printed) while delivering 4,000 records over
  3 channels, session dropped unclosed each time: order holds, nothing missing.
  `five_kills_at_random_moments_keep_order_and_lose_nothing`.
- far side: the broker drops twice during catch-up and comes back with a new session and its
  retained messages kept; Kyubi re-announces only the confirmed view: order holds, retained
  ends at the newest. `the_broker_restarting_while_kyubi_catches_up_keeps_order_and_retained_state`.
- hostile: retained messages already on Kyubi's topics claiming a sequence far past the log,
  an older one, and non-JSON bytes on another topic: Kyubi never subscribes to its topics, so
  they cannot steer it; what it publishes is in order and complete and its own retained state
  replaces theirs. `a_foreign_retained_message_newer_or_older_than_the_log_is_never_read_and_is_replaced`.
- a month: 30,000 records, six restarts: the evidence kept across a restart stays at one
  record per channel (plus unresolved gaps and the last context; capped by `cache_records` /
  `cache_bytes`); the in-memory view is one entry per mapped topic.
  `a_month_of_running_keeps_what_is_remembered_per_topic_bounded`.
- the rule itself: `order_rule` unit tests in conformance.rs (newer ahead of older refused,
  identical repeat allowed, changed repeat refused, missing named).
All six order tests above failed on the old code and pass now.

Ran here (Linux, not the Windows laptop): cargo fmt --check; clippy -D warnings --all-targets
on kyubi-mqtt, kyubi-sink-process, kyubi-kafka, template-sink; cargo test for those four
crates (KYUBI_SKIP_DOCKER_TESTS=1, KYUBI_TEST_PLUGIN_PYTHON=python3). Smoke run
`python tools/smoke/run.py --case mqtt-json-loopback` and `--case mqtt-sparkplug-loopback`:
short and deep PASS (real binaries, loopback broker, kill and resume). Here the run first
stopped with "cannot tell who is importing: pass --by <name>" because the container has no
USER set; with USER set it passed. That is the environment, not this change.
Not run: the Docker cases (database/webhook contracts, mqtt-own-names on a real broker); the
deep real-broker run that found this is owed on the laptop. Tutorial: nothing new a user can
do; the existing smoke cases show it (`python tools/smoke/run.py --case mqtt-own-names`).
Does not cover: the destination host's waits, batches and restarts (other branch).
