# Move the readers onto the CLR core
Status: BRIEF (owner 2026-11-19: next after the CLR core; design agreed in tasks/lanes/clr-core.md)

Branch: main-work/clr-readers, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/clr-core.md and tasks/lanes/clr-readers.md on branch main-work/clr-readers, then build it.`

## Brief
Goal: every existing reader speaks through the CLR core (crates/kyubi-clr): its wire language
behind the Language port, its vendor or device variants as profile files, its translation
through the compiled tables, its proof through the shared proof kit. Today only native-http-in
(and the new MQTT source) use it.
Order (most used first), one reader per commit, each finished before the next starts:
1. OPC UA (kyubi-connectors opcua): node-id and namespace mapping as a profile.
2. MELSEC MC (native-melsec-mc): device and word layouts as profiles.
3. DNP3 (native-dnp3): point lists and classes as profiles.
4. BACnet (native-bacnet), 5. FINS (kyubi-fins), 6. IEC 104 (kyubi-iec104),
7. MTConnect (native-mtconnect), 8. Telegraf in (native-telegraf-in), 9. the plant and
template sources.
Per reader:
- Golden proof first: before changing it, record what it seals today for its existing
  simulator runs (records, channels, values, qualities, times, gaps) as a golden file; after
  the move the same runs must seal byte-identical records. A difference is a fault, or an
  owner decision written in Result, never silently accepted.
- Binary protocols implement the Language port in code; anything that is a table (register
  maps, device lists, point lists, node mappings, scaling) becomes a profile file. No vendor,
  device or tag name in code (rules.md 13).
- Call the shared proof kit (round trip where lossless, per-message cost reported beside the
  reader's measured rate, swap under load, hostile profiles).
- Its existing tests, conformance suite and stress cases still pass unchanged.
Don't: change the reading record or log format; change a reader's external settings without
saying so in Result; add features.
Check per reader: fmt; clippy -D warnings; its crate's tests; its smoke cases; the golden
comparison. Whole workspace once at the end (name refused tests). Result: a table per reader
(golden equal, cost per message, rate, anything not moved and why).

## Result
