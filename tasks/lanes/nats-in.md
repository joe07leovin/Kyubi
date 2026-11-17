# NATS as a source (core subjects and JetStream)
Status: BRIEF (owner 2026-11-17)

Branch: adapters/nats-in, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/nats-in.md on branch adapters/nats-in, then build it.`

## Brief
Goal: WANT "Ships with" (In, data: NATS) and 2a3a3d (sealed-through acknowledgement): Kyubi
reads NATS as a source. Earlier work exists on branch adapters/messaging-and-files
(crates/native-nats-in, crates/kyubi-nats-common, connectors/native-nats-in, its smoke broker
and leaf-node fixtures; last commit "Confirm messaging source progress only on sealed-through
receipts"), from an old base (about 125 commits behind main). Port it onto today's main as an
installed source package from the adapter starter kit; reuse what is right, rewrite what no
longer fits; do not merge that branch.
Shape (generic first, rules.md 13): one message-source contract shared with the MQTT source
(tasks/lanes/sparkplug-in.md on adapters/sparkplug-in is built at the same time; agree on the
shared parts through kyubi-core's source ports, never by copying): subject or topic, payload
layout as data (JSON keys, or a Sparkplug-style protobuf profile later), channel address =
subject + key, quality and time from the payload when the layout names them.
- Core NATS: subscribe to configured subjects (never `>` over the whole server unless set);
  messages arriving while Kyubi is down are gone by design, so each disconnect seals a
  declared gap for the subjects' channels (never silent).
- JetStream: a durable pull consumer per configured stream and filter; a message is acked to
  the server only after Kyubi has sealed it (sealed-through acknowledgement, task 023); after
  a crash, unacked messages are redelivered and a record already sealed is not sealed twice
  (dedupe by stream sequence); consumer settings (max ack pending, ack wait) are data.
- Leaf node and hub (the competitor's layout: NATS leaf on site, hub in the cloud): connecting
  to a leaf node works the same; a test uses a leaf node fixture.
- Security: TLS required off loopback; NATS credentials (user/password, token, NKey, creds
  file) only as provider references; refuse plain text unless a person sets it with a reason.
Does not cover: NATS output (WANT 2a3b, separate); RabbitMQ.
Build on: the starter kit (018), sealed-through acknowledgement (023), the shared source
contract suite, the stress tool (026), the old branch's fixtures.
What breaks (each needs a test or stress case):
- JetStream crash between read and seal: nothing lost, nothing sealed twice, nothing acked
  before sealed (the shared source suite proves it).
- core NATS disconnect and server restart: declared gaps, recovery on reconnect.
- slow Kyubi: JetStream holds the backlog, max ack pending bounds memory; catch-up paced.
- load: 20,000 subjects or channels at the stress tool's rate; one burst of 100,000 messages.
- hostile: malformed JSON, a huge message, a subject with odd characters, a stream deleted
  while running: refused or declared, counted, never a crash.
- stress: a stress.toml case, short and long, core and JetStream.
Code rules: as rules.md and the audit. Data rule: no real plant data in the repo or given to
a cloud builder.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name refused tests); the shared
source suite; the stress cases; docs/tutorials/nats-in.md.

## Result
