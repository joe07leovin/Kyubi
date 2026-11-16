# Stress cases for more readers: MELSEC MC (polled PLC) and DNP3
Status: BRIEF

Branch: main-work/stress-more-protocols, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/stress-more-protocols.md and build it.`

## Brief
Goal: WANT 2a3b2, "the same for every package": the stress tool (task 026, tools/stress) so
far covers only OPC UA and a template pair. Add two readers that behave differently from OPC
UA: MELSEC MC (a PLC that Kyubi polls; no server-side queue) and DNP3 (events and polling).
Covers: case data and the readers' simulators only. Does not cover: the stress tool's code
(another task is changing how gaps are counted: do not edit tools/stress), the readers'
product code, Modbus (needs Java; later).
Build on: tools/stress (run.py, settings.toml, the sent-witness format in
tools/stress/ledger.schema.json and witness.py), connectors/native-kafka/stress.toml and
connectors/template-sink/stress.toml as the shape of a case, the existing simulators
connectors/native-melsec-mc/simulate.py and connectors/native-dnp3/simulate.py, the passive
witness already added to the OPC UA rehearsal (connectors/native-opcua/tests/sent_witness.py).
Change:
1. Each simulator gains the same passive, bounded, append-only sent witness (the shared
   format, not a copy of the code: reuse the existing witness module), changing nothing it
   sends or how it answers.
2. A stress.toml per reader with a short and a long form: a small point count and a large
   one (sizes are data), outages of the destination, kills of Kyubi, each with the template
   sink and with Kafka loopback as destinations.
3. The tool's own negative checks pass for these readers too: a simulator told to under-claim
   what it sent, and a dropped receipt, are caught.
What breaks (each a case or a test):
- load: the large size: values per second sustained, written in Result.
- kill: 5 kills in each phase: counts explained (sealed, declared, silent).
- far side: the PLC slow to answer, or refusing connections for a while.
- a month: the witness stays bounded.
Settings, not code: sizes, rates, durations, kills.
Don't: edit tools/stress or any reader's product code; add per-protocol code to the tool.
Check: the simulators' own tests; `python -m unittest` for anything you add; fmt/clippy if any
Rust is touched (it should not be). The cloud machine cannot run the stress cases themselves
(the log refuses overlay storage): say so; the reviewer runs them on the laptop.

## Result
