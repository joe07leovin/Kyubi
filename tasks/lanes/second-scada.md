# Second SCADA proof

Status: BUILT for architect review.

## Result on the mini

FUXA 1.3.6 drew the same Transfer Station as KyubiScreenProof from the confirmed four-machine model. The site's three relationships produced one motor–pump coupling and two feed pipes. The mini ran FUXA and a separate loopback broker. Kyubi's native JSON output delivered the five synthetic readings to that broker. The client displayed their values through FUXA's MQTT device and native value gauges.

| Live capture | Pump drive | Transfer pump | Inlet valve | Balance tank |
|---|---:|---:|---:|---:|
| [First capture](second-scada-proof/screen-a.png) | 6.314 rpm | 4.209 L/s, running = 0 | 0 | 0.315 m |
| [10.05 s later](second-scada-proof/screen-b.png) | 6.205 rpm | 4.137 L/s, running = 1 | 1 | 3.668 m |

The four glyphs show equipment identity. Flow, motion feedback, valve state and tank level appear as live readouts. The installation used the pack's broker setting to select localhost port 21883. All four installed source files matched their SHA-256 entries in generated-set.json. The manifest digest was `76c568c1d6b3a347fa056f00f63874341c5d6c09f7d2358432e376db850efb38`.

### The generic change

The second SCADA needed **one generic Rust change**. The Signal view now exposes `publication_path` from the existing schema resolver's `ResolvedContext.topic`. A signal without a resolved context carries no publication path. The pack constructs subscriptions for resolved signals. All FUXA-specific work is pack data. The existing Perspective packs and transport adapters are unchanged.

With the old projection, changing the schema's topic template gave identical bytes for all eleven generator views. The new regression generates with both templates through the role's normal entry point. On the mini both generated sets were also loaded into fresh FUXA databases. All five subscription addresses changed and every other view, gauge, device and navigation property compared equal.

| ISA-88 template | Generated subscription for tank level |
|---|---|
| `{unit}/{equipment}/{signal}` | `kokonoe/proof/tank01/level/state` |
| `{equipment}/{unit}/{signal}` | `kokonoe/tank01/proof/level/state` |

Hardcoding: `generator_source_has_no_pack_vocabulary_literals ... ok` at implementation commit `8535f5b6`. The architecture test scans both changed crates. The two-template regression and existing Perspective pack tests passed. The mini queue receipt for the final documentation and screenshots is in the seed inbox on coord.

### What differs between the systems

| Screen concern | Ignition Perspective pack | FUXA process pack |
|---|---|---|
| Page | Site-project shell and coordinate-container canvas | area.svg and area.json per process area, installed as a FUXA view by project.sql |
| Symbols | Component IDs selected in pack.toml | SVG glyphs in area.svg selected by the kind map in pack.toml |
| Binding | Perspective tag bindings to MQTT Engine's Sparkplug namespace | wire settings in pack.toml select the broker, root, suffix and JSON property. project.sql builds the native device tags and connects their IDs to the gauges. |
| Menu | The generated shell routes to process and machine views | The native FUXA navigation entries in project.sql use confirmed area IDs and site display names. |
| Links | Native coordinate-container pipes | SVG paths consume the same computed endpoints and detour lane. Relation widths come from pack.toml. |

### Reproduce the import

Select the desired broker in a copy of fuxa-process/pack.toml. From the proof site's normal working directory, generate a new set with the site's channel configuration and the selected pack. From inside that generated set, use the SQLite CLI with a new database destination. The import uses the generated relative paths, and the transaction refuses an existing project schema.

```sh
kyubi --config channels.toml generate set --pack /path/to/fuxa-process --out /path/to/new-set
cd /path/to/new-set
sqlite3 /path/to/new-proof-user-dir/_appdata/project.fuxap.db ".read project.sql"
```

Create the new proof user's _appdata directory first. Start FUXA with that user directory and open its home view. The proof instance listened on 127.0.0.1:21881. Its native database is assembled by SQLite at import time. No middleware transforms readings between Kyubi and FUXA.

[FUXA project storage](https://github.com/frangoteam/FUXA/blob/v1.3.6/server/runtime/project/prjstorage.js) · [FUXA MQTT device](https://github.com/frangoteam/FUXA/blob/v1.3.6/server/runtime/devices/mqtt/index.js) · [FUXA example project](https://github.com/frangoteam/FUXA/blob/v1.3.6/server/project.demo.fuxap)

### Manifest path regression

The mini imported a two-page manifest using directories named west and north/secondary-treatment-and-recirculation. SQLite returned both full page IDs and the distinct SVG title from each page's own directory. The importer strips the /area.json suffix to locate sibling artwork.

### Native FUXA checkpoint, 28 November 2026

The Windows generator built from merge d2e8d8c4. It generated the synthetic Transfer Station project from confirmed mappings for four machines and five signals. The proof used the mini's FUXA 1.3.6 runtime on loopback, with a separate project database subscribed to the running synthetic MQTT publisher. The generated database contents matched the captured project after the final SQL template change.

| Native session | Observed result |
| --- | --- |
| [390 × 844](second-scada-proof/merged-390.png) | All four symbols fit between x=21 and x=337. The unmodified FUXA host reserved 640 px and previously placed the tank at x=506. The SVG now scales proportionally. Labels are small at whole-diagram scale. |
| [1366 × 768](second-scada-proof/merged-1366.png) | All four symbols fit between x=50 and x=807. Tank level was 3.74 m and the fill was 57.97 of 62 SVG units on its 0–4 m scale. |
| [Publisher paused](second-scada-proof/merged-stale.png) | All five readings showed “Stale: 18 s ago”. Nine overlays dimmed the readings and symbols. After resuming the publisher, all five showed “Updated 2 s ago” and all nine overlays cleared. |

The generator's simulated clock check also passed for all five signals. The proof publisher resumed and the proof browser and temporary FUXA listener exited. This capture shows **Automatic layout** on the four-machine proof site. The filed DEXPI drawing with a branch, return and instrument still needs a separate native capture.

### Filed DEXPI branch and return, 28 November 2026

The synthetic site received [branched-return.dexpi.xml](../../testdata/documents/branched-return.dexpi.xml) through document upload. Adding a trailing newline for a fresh upload produced document version 47e8f8a7a17957c36838e157600e17464ee33a834be7b2832138dd3c5212a479. The filing review offered five item-to-machine matches. The proof confirmed the document and applied five separate relationship reviews through the running engine.

| From | Reviewed relationship | To |
| --- | --- | --- |
| T-10 | feeds | P-10 |
| P-10 | feeds | T-12 |
| P-10 | feeds | V-11 |
| V-11 | feeds | T-10 |
| LT-12 | attached to | T-12 |

The generator read the sealed document log with the shipped document settings. The area references the filed frame **area-drawing** and contains five placed items, five edges and zero unplaced items. The pump, feed tank and receiver share one row, the recycle valve sits below the pump, and the instrument sits above the receiver. The diagram supplies the equipment positions and connection endpoints. The viewer draws the pipe segments between those endpoints.

| Native FUXA capture | Readback |
| --- | --- |
| [Desktop, 1366 × 768](second-scada-proof/filed-1366.png) | Five symbols and five paths. The lower return reaches the feed tank and the thinner instrument connection reaches the receiver. |
| [Phone, 390 × 844](second-scada-proof/filed-390.png) | The same five paths and five symbols fit within the viewport. Labels are small at whole-diagram scale. |

Both captures are from FUXA 1.3.6 on the mini. These fixture tags have no publisher, so their readouts show “Awaiting reading”. The previous Transfer Station captures document live values and pause/resume behavior separately. The same filed model also generated a Perspective project; these screenshots show FUXA.
