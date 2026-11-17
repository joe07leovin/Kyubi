# Sparkplug B and MQTT as sources (read-only host)
Status: BRIEF (owner 2026-11-17: a real plant publishes Sparkplug B; we must read it)

Branch: adapters/sparkplug-in, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/sparkplug-in.md on branch adapters/sparkplug-in, then build it.`

## Brief
Goal: WANT "Ships with": MQTT / Sparkplug B subscribe (devices that already publish). Kyubi
can send Sparkplug B and MQTT but cannot read them as a source on main. Earlier work exists on
branch adapters/messaging (crates/native-mqtt-in, crates/native-sparkplug-in,
crates/kyubi-mqtt-subscribe, connectors/native-mqtt-in, connectors/native-sparkplug-in) from an
old base that no longer builds. Port it onto today's main as installed source packages, built
from the adapter starter kit, generic first (rules.md 13): one MQTT subscribe reader; Sparkplug
B is a profile over it (topic namespace, protobuf payload, births, aliases, sequence), not a
second copy of the transport.
Sparkplug host behaviour, read-only by default:
- subscribes `spBv1.0/<group>/#` for the configured groups (data, never a wildcard over the
  whole broker unless configured); never publishes anything by default: no NCMD, no DCMD, no
  rebirth request, no STATE message. A setting `send_rebirth_requests` (off) may allow only
  `Node Control/Rebirth` NCMD, paced, and only when the broker owner agreed.
- NBIRTH/DBIRTH: learns metrics, aliases, datatypes, units and templates (definitions and
  instances, as our Sparkplug output writes them); each metric becomes a channel whose address
  is group/edge node/device/metric (stable, never the alias). Template instances become
  channels per member, keeping the template name as the source's kind hint for the context.
- NDATA/DDATA: values by alias; `seq` checked per edge node: a gap in seq, a missing birth, an
  NDEATH/DDEATH or a broker disconnect is sealed as a declared gap for the affected channels,
  never silent; values without a known birth: when the data message names each metric and
  its datatype (seen on the real plant: DDATA with full names, no birth ever received after
  joining, because the broker does not keep births), the values are sealed under those names
  with "no birth seen" in their quality and status, and the metadata is filled in when a birth
  arrives; when it carries aliases only, values are held until a birth arrives (bounded) or
  declared lost with the cause.
- Partly compliant nodes are normal in the field (plant engineer, 2026-11-17: the HMI that
  publishes is "not 100% compliant", no store and forward; the adapter must still use every
  tag in DDATA). Profile settings, all data, per edge node: births optional (data-only mode
  above); store and forward absent, so no `is_historical` backfill is expected and every
  disconnect or death is sealed as a gap with cause "source keeps no history" (never waited
  on as a backfill); each departure from the spec seen at run time (data before birth, seq
  missing or reset, unknown datatype) is counted per node in status, never a crash or silence.
  Test each with a local node that behaves that way. `is_historical` values are sealed as late (backfill) data.
- Quality from the Sparkplug quality property when present; null values are unknown, never 0.
- Names the source already has (metric names, template names, properties such as engUnit,
  engLow/engHigh, Documentation) are offered to the context as source-authored names, like
  the other name readers (WANT 2a3a3c).
MQTT JSON source (same reader): topics and payload keys are a layout (data), like the output.
Security: TLS required for any broker not on loopback (refuse plain text unless a person sets
`allow_plain_text` with a reason); credentials only as provider references; client id unique;
a hostile or huge payload is refused with a count, never a crash.
Does not cover: commands (writes stay with the gateway); Sparkplug host application STATE.
Build on: the starter kit (018), source packages' sealed-through acknowledgement (023), the
Sparkplug encoding in kyubi-mqtt (sparkplug_proto.rs, the templates branch's decoder rules),
tools/kokonoe-sparkplug-check (decoder), the stress tool (026).
What breaks (each needs a test or stress case):
- correctness: our own Sparkplug output (flat and templates) read back by this source gives
  the same channels, values, units and names (round trip through a local broker).
- seq gap, missing birth, NDEATH, broker restart, client kicked off: declared gaps; nothing
  silent; recovery on the next birth.
- load: 20,000 metrics over 500 devices at the stress tool's rate; a birth of 10,000 metrics.
- hostile: malformed protobuf, a metric name with / + #, an alias collision, a 100 MB message:
  refused and counted.
- read-only: a test proves no PUBLISH leaves the client in the default setting.
- stress: a stress.toml case per package, short and long.
Real plant first (owner 2026-11-17: development is built around the real plant now):
- Recorder: `kyubi mqtt record` subscribes read-only and writes every message as received
  (topic, payload bytes, QoS, retain, receive time) to a file with a hash per message and a
  seal at the end; size and duration bounded by flags; refuses to write inside the repo.
- Replay: a source mode (and a stress-tool input) that plays a recording into a local broker
  at 1x, Nx or as fast as possible, keeping order and per-node seq; the reader's counts must
  equal the recording's message count exactly.
- Shape: `kyubi mqtt shape` reads a recording and writes a look-alike plan: same counts of
  groups, nodes, devices, metrics, datatypes, templates, rates, gaps, rebirths and deaths,
  with every name and value replaced (seeded, no source text survives; a test proves no
  source string appears in the output). The stress tool generates a plant from that plan.
- Broker behaviour seen in the field: usernames carrying a virtual-host prefix; QoS 2
  downgraded to 1; retained messages limited; a refused subscription that closes the
  connection or returns a failure code. Each is a setting or a declared condition with a test
  against a local broker, never a silent empty stream (an empty subscription for longer than a
  configured time is reported in status with the topic filter).
Data rule: real plant data is never put in the repo or given to a cloud builder; build and test
only on simulators, local brokers and look-alike plans. The reviewer records, replays and tests
against the real plant on the laptop.
Code rules: as rules.md and the audit (typed errors, # Errors docs, no blocking on async
workers, no vendor names in code).
Check: fmt; clippy -D warnings; `cargo test --workspace` (name refused tests); the round-trip
test; the stress cases; docs/tutorials/sparkplug-in.md.

## Result
