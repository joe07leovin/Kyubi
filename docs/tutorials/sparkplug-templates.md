# Sparkplug templates: the plant model arrives typed

Think of a cookie cutter. With `shape = "templates"`, Kyubi tells a Sparkplug host
the shape of each kind of machine once (a tank has a level and a temperature), then
sends every tank as a cookie cut from that shape. A host such as Ignition's MQTT
Engine turns the shape into a UDT and each machine into a UDT instance, with no hand
work. The default stays `shape = "flat"`: one metric per signal, byte for byte as
before.

The shape, the kinds and the members come from your context model: each thing's
kind and each point's measure, as you confirmed them in the mapping. A point with
no kind or no measure stays a flat metric beside the instance, so nothing is lost.
Each member also carries what its mapping row says: `engUnit` (the unit's display
name from the dictionary and its UCUM code, e.g. `°C (Cel)`), `engLow`/`engHigh`
(Range low/high) and `Documentation` (the measure and its dictionary meaning, e.g.
`Level: How full a tank or vessel is.`). The template definition carries a fact only
when every thing of that kind agrees on it.

A host that joins late (or restarts) asks for a rebirth with `Node Control/Rebirth`
on NCMD; the edge node answers with NBIRTH and every DBIRTH, no more than once per
pacing window however many requests arrive.

## Try it

Run from the repository in PowerShell, with the supported Python. Nothing here
connects to your plant.

```powershell
$py = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $py tools/build_setup.py -- cargo test -p kyubi-mqtt --test kokonoe_sparkplug templates:: -- --nocapture
```

Expect `test result: ok. 16 passed` and these lines from the load and flood cases
(20,000 points over 500 things of 20 kinds; your numbers will vary a little):

```text
NBIRTH 25721 bytes (20 definitions), largest DBIRTH 3422 bytes, limit 1048576
DDATA 27388/s (20000 messages, 4537379 bytes)
2440 requests in 600 ms gave 6 rebirths
```

The request count varies with your machine; the rebirths stay at about one per
100 ms window of that test (the shipped window is 2 s).

The DDATA rate must stay at or above 20,000 per second (the stress tool's rate);
the test fails below it.

Now check what Kokonoe publishes with a decoder that shares no code with it,
generated from the Eclipse Tahu `sparkplug_b.proto`:

```powershell
$env:KYUBI_SPARKPLUG_TRANSCRIPT = "$env:TEMP\sparkplug-templates.jsonl"
& $py tools/build_setup.py -- cargo test -p kyubi-mqtt --test kokonoe_sparkplug templates_follow -- --nocapture
& $py -m pip install -q protobuf grpcio-tools
& $py tools/kokonoe-sparkplug-check/check.py --file $env:KYUBI_SPARKPLUG_TRANSCRIPT --expect-templates
Remove-Item Env:KYUBI_SPARKPLUG_TRANSCRIPT
```

Expect `transcript of 8 messages in ...`, then:

```text
messages: {'DBIRTH': 4, 'DDATA': 3, 'NBIRTH': 1, 'backfill-or-operator': 1, 'definitions': 2, 'historical': 1, 'instances': 3, 'metrics': 3}; ...
0 failures, 0 warnings
```

Two definitions (`tank`, `pump`), three instances (two tanks, one pump), one thing
with no kind left flat. The checker fails if a definition comes after its use, an
instance names a definition the birth did not carry, or a member's type differs
from its definition.

The installed package passes the same delivery and context contracts (kill,
broker down, restart, replica, a context change) with templates switched on:

```powershell
& $py tools/build_setup.py -- cargo test -p kyubi-mqtt --test installed installed_sparkplug_contracts_pass_with_templates_on -- --nocapture
```

Expect `test result: ok. 1 passed`.

## Switch it on at a site

Templates are a layout setting. Replace the publisher's `layout.toml` the way
"Use your own published names" shows, changing one line of the shipped
`config/publication-layout.toml`:

```toml
[sparkplug]
shape = "templates"
```

The same section holds only the session: the pacing (`rebirth_pace_ms`), the
broker's packet limit (`max_birth_bytes`, also the publisher's packet budget) and
how many rebirth requests are kept (`rebirth_requests_kept`).

What the template model is belongs to the output's format, `sparkplug-b@3`
(`context/formats/sparkplug-b.toml`, section `[templates]`), and Kyubi's writer
builds it: `max_members`, `max_name_bytes`, the definition name prefix (`_types_/`),
which context types and attributes hold thing, kind, member and measure
(`[templates.model]`), which mapping facts give the unit, its display name, the low
and high limits, the role and the meaning (`[templates.facts]`), the property names
(`semanticRole`, `engUnit`, `engLow`, `engHigh`, `Documentation`,
`[templates.properties]`), and the properties of a point with no value yet (`unit`,
`mappingVersion`, `pointId`, `[templates.unrecorded]`). A connection saved with
`sparkplug-b@2` is carried to `sparkplug-b@3` when you upgrade; the bytes on the
wire are the same.

## What a Sparkplug host shows (Ignition with MQTT Engine)

1. Under MQTT Engine's tag provider, *Data Types* holds one UDT per kind (`tank`,
   `pump`), each member typed from its measure (Double, Int16, Boolean, ...), with
   the engineering unit where every thing of that kind agrees on it.
2. Under *Edge Nodes / your group / your edge node*, each device (the thing's path,
   e.g. `gis-pbg-salts-u200-tk-201`) holds one UDT instance named after its kind;
   its members update live. A member the thing does not have is not there (never 0).
3. Each member carries Kyubi's proof as tag properties: quality, record reference,
   seal number, source. A gap shows the member null with bad quality.
4. Members show the unit, range and documentation from the mapping (tag properties
   Engineering Units, Engineering Low/High Limit, Documentation).
5. Add a measure to a kind in the mapping and approve it: within the pacing window
   (2 s by default) the edge node rebirths once; the UDT gains the member and its
   version changes.
6. In MQTT Engine, *Request Rebirth* on the edge node: a new NBIRTH and every DBIRTH
   arrive within the pacing window. The request is kept in the destination's state
   folder, in `confirmed.position.rebirths` (when Kokonoe read it and the host's own
   timestamp; MQTT does not say which host sent it), newest 100 by default.

## When it goes wrong

- A kind or measure name with `/`, `+`, `#`, a control character, longer than
  `max_name_bytes`, or with nothing left when folded: the destination does not open,
  and says which, e.g. `Sparkplug kind name "a/b" refused: holds '/', '+', '#' or a
  control character`. The name is never changed silently.
- More members on one kind than the format's `max_members`: `Sparkplug kind "tank"
  has 10000 members; the layout allows 1000`.
- One measure with two value types on one kind: `Sparkplug kind "tank" member
  "level" has two datatypes`.
- A birth over the broker's limit: `Sparkplug DBIRTH gis-k0-t0 for kind "kind0" is
  ... bytes; the broker limit is ...`. Raise `max_birth_bytes` if your broker
  allows it.
- The same problems arriving with a mapping change while running: the edge node keeps
  the templates it announced, logs `kokonoe sparkplug keeps its announced templates`
  once with the cause, and goes on publishing.
- A host that missed a rebirth asks for one and gets it, paced.
- Anything else on NCMD or DCMD (another Node Control metric, a write, a payload
  that does not decode, `Rebirth` false) is not acted on: the log says
  `kokonoe sparkplug refused a command` once per cause, and nothing is published in
  answer. Writes go through the command gateway, not this destination.
