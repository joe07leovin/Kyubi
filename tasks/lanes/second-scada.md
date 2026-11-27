# Second SCADA proof

Status: STUCK at the live subscription binding.

## Result on the mini

FUXA 1.3.6 installed in the seed lane's proof directory. Its native project has SVG views, a gauge dictionary and a navigation menu. Its MQTT device subscribes to each tag's exact address and can extract a top-level JSON property. The existing Kyubi JSON publisher supplies that wire. No Rust changed.

The generator drops the site's resolved publication topic. Two supported schema configurations need different FUXA subscriptions for the same evidence. A pure output pack receives identical inputs for both. Copying the hierarchy into the subscription works only for schemas whose topic template happens to follow the hierarchy.

| Active ISA-88 topic template in a copy of the proof site | Required native MQTT JSON state address for tank level |
|---|---|
| `{unit}/{equipment}/{signal}` | `kokonoe/proof/tank01/level/state` |
| `{equipment}/{unit}/{signal}` | `kokonoe/tank01/proof/level/state` |

The addresses above follow the publisher's state-topic constructor and shipped publication layout. They are not broker captures.

### Reproduction

On the mini, select the same synthetic four-machine mapping and dictionary as KyubiScreenProof. Copy the selected schema folder and point a copy of channels.toml at it. In a diagnostic pack, declare all eleven v1 views in generator view order or another fixed order. Emit each with `{{json VIEW}}` as a separately named property in one JSON object. Supply a grid and the drives/feeds connection widths. Generate once for each template above, changing only the selected schema's topic_template. Compare the view contents, excluding the generated manifest.

Both runs returned one Transfer Station area, four machines and three edges. In this probe the complete projection was 13,039 bytes both times, SHA-256 `df37c03bb7aa68053e46a35817ba4aba9a8deba4cfeb0e63972c8887cc18a7b3`. The pack therefore cannot distinguish the two required addresses. The mini evidence is under `~/kyubi-seed/.live-15c/fuxa-proof/topic-projection-7yf29e7w/{ordinary1,reordered1}/all.json`.

### Where the binding disappears

- The [schema resolver](../../crates/kyubi-context/src/schema_pack.rs) renders the selected topic template into `ResolvedContext.topic`. The [JSON publisher](../../crates/kyubi-mqtt/src/kokonoe_topic.rs) uses this field for mapped addresses.
- The [generator composition root](../../crates/kyubi-role-generate/src/lib.rs) populates `Signal.name` from `p.path.to_string()`. The [Signal projection](../../crates/kyubi-generator/src/views.rs) carries the hierarchy, source address, unit and meaning. It omits the resolved publication topic. The device's source address identifies the input channel, not the output subscription.
- FUXA subscribes to `tag.address` and matches received topic strings against its address map. Its JSON tag selects the value field via `memaddress`. [FUXA 1.3.6 MQTT device](https://github.com/frangoteam/FUXA/blob/v1.3.6/server/runtime/devices/mqtt/index.js)

| Screen concern | Ignition | FUXA format examined |
|---|---|---|
| Page | Perspective coordinate-container view | SVG markup in the project's view.svgcontent |
| Symbols | Gateway-native symbol component IDs | SVG elements and per-ID gauge settings |
| Binding | Perspective tag binding to MQTT Engine | MQTT tag address, JSON member and gauge variable ID |
| Menu | Site shell and view routes | hmi.layout.navigation.items and view IDs |
| Links | Coordinate-container pipe geometry | SVG paths from the same generated area edges |

[FUXA project example](https://github.com/frangoteam/FUXA/blob/v1.3.6/server/project.demo.fuxap) and [view model](https://github.com/frangoteam/FUXA/blob/v1.3.6/client/src/app/_models/hmi.ts).

The architect's decision is whether to expose the existing resolved publication path as an additive, protocol-neutral signal field. The FUXA pack could then supply the MQTT root, state suffix, payload key and presentation. The live page, changing values and two screenshots remain outstanding. No second-SCADA acceptance is claimed.
