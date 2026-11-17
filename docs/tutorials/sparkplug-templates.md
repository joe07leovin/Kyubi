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

## Try it

Run from the repository in PowerShell, with the supported Python. Nothing here
connects to your plant.

```powershell
$py = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $py tools/build_setup.py -- cargo test -p kyubi-mqtt --test kokonoe_sparkplug templates:: -- --nocapture
```

Expect `test result: ok. 10 passed` and three lines from the load case
(20,000 points over 500 things of 20 kinds; your numbers will vary a little):

```text
NBIRTH 25721 bytes (20 definitions), largest DBIRTH 3422 bytes, limit 1048576
DDATA 27388/s (20000 messages, 4537379 bytes)
```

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

The same section holds the pacing (`rebirth_pace_ms`), the broker's packet limit
(`max_birth_bytes`, also the publisher's packet budget), `max_members`,
`max_name_bytes`, the definition name prefix (`_types_/`), which context types and
attributes hold thing, kind, member, measure and unit (and, if your schema pack
projects them, unit name, low and high limits and meaning), and the property names
(`engUnit`, `engLow`, `engHigh`, `Documentation`).

## What a Sparkplug host shows (Ignition with MQTT Engine)

1. Under MQTT Engine's tag provider, *Data Types* holds one UDT per kind (`tank`,
   `pump`), each member typed from its measure (Double, Int16, Boolean, ...), with
   the engineering unit where every thing of that kind agrees on it.
2. Under *Edge Nodes / your group / your edge node*, each device (the thing's path,
   e.g. `gis-pbg-salts-u200-tk-201`) holds one UDT instance named after its kind;
   its members update live. A member the thing does not have is not there (never 0).
3. Each member carries Kyubi's proof as tag properties: quality, record reference,
   seal number, source. A gap shows the member null with bad quality.
4. Add a measure to a kind in the mapping and approve it: within the pacing window
   (2 s by default) the edge node rebirths once; the UDT gains the member and its
   version changes.

## When it goes wrong

- A kind or measure name with `/`, `+`, `#`, a control character, longer than
  `max_name_bytes`, or with nothing left when folded: the destination does not open,
  and says which, e.g. `Sparkplug kind name "a/b" refused: holds '/', '+', '#' or a
  control character`. The name is never changed silently.
- More members on one kind than `max_members`: `Sparkplug kind "tank" has 10000
  members; the layout allows 1000`.
- One measure with two value types on one kind: `Sparkplug kind "tank" member
  "level" has two datatypes`.
- A birth over the broker's limit: `Sparkplug DBIRTH gis-k0-t0 for kind "kind0" is
  ... bytes; the broker limit is ...`. Raise `max_birth_bytes` if your broker
  allows it.
- The same problems arriving with a mapping change while running: the edge node keeps
  the templates it announced, logs `kokonoe sparkplug keeps its announced templates`
  once with the cause, and goes on publishing.
- A host that missed a rebirth sees the new templates at the next birth (the next
  connection). Host rebirth requests are still not answered: Sparkplug commands stay
  off.
