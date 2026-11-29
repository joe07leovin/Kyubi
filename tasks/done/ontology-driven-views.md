# Ontology-driven Perspective views

## Result on the mini

### Stage 3 review after the scan

The same live Perspective session in KyubiScreenProof showed the following on the area canvas. The captures were taken ten seconds apart with a 0–4 m level range. The native vessel's liquid spans its 67 px interior width. Its visible height grew from about 7 px to 96 px. The synthetic publisher supplied a separate pump running Boolean and valve state.

| Capture | Tank level and fill | Transfer pump | Inlet valve |
|---|---|---|---|
| [Low level](ontology-driven-views-proof/redo-level-a.png) | 0.26 m, 6.5% | 7.9 L/s, stopped | Closed |
| [High level](ontology-driven-views-proof/redo-level-b.png) | 3.72 m, 93% | 7.1 L/s, running | Open |
| [Publisher paused](ontology-driven-views-proof/redo-level-stale.png) | Last value 3.72 m, 20 s old | Flow 20 s old, run feedback 22 s old | Open feedback 22 s old |

The browser reported native pump and valve state classes changing from stopped/closed to running/open. After pausing the synthetic publisher, its sequence stayed at 836. At the 15 s freshness threshold the canvas marks readings stale. At capture all four symbols and five readouts had opacity 0.45. After resuming the publisher its sequence reached 851 and numeric readings updated. State feedback retains its own timestamp. Zero lane browser processes remained.

The fifth-machine regression models one drive, one pump, two tanks fed by the pump and a downstream valve. The generator orders machines by their links, resolves equal choices by identity, and assigns each a column from the pack grid. Adjacent links run straight. A link spanning a column takes the overhead route. Reversing input order produces the same layout.

Hardcoding: architecture test passed at `2caa755a` (`generator_source_has_no_pack_vocabulary_literals`). Native appearance, precision by meaning and unit, stale threshold and muted opacity live in the Perspective pack. The live project used the mini's cached renderer with the area projection and typed template values materialised for compatibility. The branch generator was checked independently by its pack tests. The exact-head mini result is recorded on coord.

### Stage 3 · Area process canvas

On the mini, the installed Ignition 8.3.10 Perspective module contains all five native symbol identifiers below. Its Designer includes the pipe drawing tool and the runtime includes coordinate-container pipe configuration. The pack references the components supplied by the Gateway. Inductive Automation licences the runtime and artwork under its [Master Software License Agreement](https://inductiveautomation.com/ignition/license). The proof runs under an evaluation licence. See the [8.3 symbols palette](https://www.docs.inductiveautomation.com/docs/8.3/appendix/components/perspective-components/perspective-symbols-palette) and [coordinate pipes](https://www.docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/working-with-perspective-components/perspective-pipes).

| Installed component | Animation available | Proof mapping |
|---|---|---|
| `ia.symbol.vessel` | Fill, agitator, running/stopped/faulted | Normalise the confirmed level within its engineering range and bind the fill in the vessel. |
| `ia.symbol.pump` | Running, stopped, faulted | Display flow beside the pump. A confirmed running signal can drive animation. |
| `ia.symbol.valve` | Open, closed, partially closed and failed transitions | Map the proof Boolean state to open or closed. |
| `ia.symbol.motor` | Running, stopped, faulted | Use measured shaft speed for motion. |
| `ia.symbol.sensor` | Running, stopped, faulted | The pack supports a state binding. The fixture contains no standalone sensor. |
| Coordinate-container pipes | Connection geometry, appearance, width and colour | Draw confirmed feed links as pipes and drive links as thinner couplings. |

Desktop area pages use upstream-first machine order and show linked external machines at area boundaries. Equipment and reading bindings, line styles, spacing and typography are pack settings. Narrow screens use cards. On the mini, a fresh Perspective session opened the Transfer Station area at 1366 × 768. It painted four native equipment symbols and three native pipe segments on first load. Its pipe mask measured 869 × 225.5 pixels. The two captures below used the running synthetic proof publisher and the same viewport, 10.003 seconds apart.

| Confirmed signal | First capture | Second capture |
|---|---:|---:|
| Pump Drive speed | 11.999 rpm | 10.947 rpm |
| Transfer Pump flow | 7.999 L/s | 7.298 L/s |
| Tank Inlet Valve state | Closed | Open |
| Balance Tank level | 4.000 m | 3.649 m |

![Transfer Station process canvas at the first reading](ontology-driven-views-proof/canvas-a.png)

![Transfer Station process canvas ten seconds later](ontology-driven-views-proof/canvas-b.png)

The 760-pixel-wide area route displayed the four live cards. On desktop the menu opened Balance Tank detail with its single filled vessel, trend caption and linked inlet valve. The area and detail routes have separate generated primary resources so that a machine selection can be discarded on the return trip. Zero lane-owned headless browser processes remained after capture.

Hardcoding: architecture test passed at `06d6f65b`; new pack keys include `process_areas`, `grid`, the kind-to-component and component-to-property maps, `animation`, `connections`, and canvas dimensions and typography. The current generator's pack tests verify emitted area structure, equipment ordering and vessel bindings. The mini's cached renderer predates the area projection, so staging materialised the synthetic area's coordinates from its four confirmed machine paths and three relations before rendering. The full exact-head affected check is queued separately.

### Stage 2 review · KyubiScreenProof

The site-project pack now uses Perspective Menu Tree. The site's optional `display-names.json` beside `channels.toml` maps a site ID or hierarchy path to its operator-facing label. Routes and MQTT device IDs still use the original model identities. The [proof model's names](ontology-driven-views-proof/display-names.json) identify Water Demonstration Works, its Transfer Station, and four machines.

Home and detail embed the same overview resource. Selecting a device expands its card, with the symbol, reading, engineering unit, age, range when present, a longer numeric trend and links to related machines. The proof publisher uses synthetic records with Kyubi's native Sparkplug adapter. The mini captured both screens at 1366 × 768. Home showed 9.766 rpm, 6.511 L/s, an open inlet valve and 3.255 m in the balance tank. The tank detail subsequently changed from 2.125 m to 2.217 m. It displayed the 0–4 m range, fill, reading age, and 15 samples over 28 seconds. Clicking **Fed by Tank Inlet Valve** navigated to `/machines/proof-valve01`. The proof publisher used its own fresh delivery bookmark. Zero lane-owned headless browser processes remained after the capture.

![Live home showing the Transfer Station menu and readings for all four machines](ontology-driven-views-proof/review-home.png)

![Balance Tank with the active menu item, live reading, age, fill, trend, range and relation link](ontology-driven-views-proof/review-detail.png)

For this session the mini's cached renderer consumed the proof model's display names and typed pack settings as resolved template inputs. The staged overview received its forward and reverse relation words from the fixture's context schema because that renderer predates those fields. The regression check renders both packs through the current generator.

Hardcoding: architecture test passed at `27fa3d10`; new pack keys: `display_names` view, `integers` section, `menu_text`, `menu_active`, `menu_padding`, `menu_heading`, `detail_samples`, `detail_trend_height` and `links_height`. The generator architecture test and all 15 pack tests passed locally. The full affected run belongs to the mini queue.

### Previous stage 2 capture · KyubiScreenProof

The mini rendered seven project files from the synthetic model. The site page shares one left menu between Home and the machine pages. Home embeds the existing process overview. The mounted route `/machines/:device` resolves the selected device against the generated model and passes its instance path into the existing kind view.

| Site | Area | Machine | Generated page |
|---|---|---|---|
| screen-demo | proof | motor01 | `/machines/proof-motor01` |
| screen-demo | proof | pump01 | `/machines/proof-pump01` |
| screen-demo | proof | tank01 | `/machines/proof-tank01` |
| screen-demo | proof | valve01 | `/machines/proof-valve01` |

**Verified after the second project scan.** A fresh 1366 × 768 Perspective session on the mini showed the site, area and four machine labels. The motor button measured 212 pixels wide, and the browser hit test at the centre of its label landed on the button. Clicking each of the four menu controls opened its registered route and showed the matching instance heading and signal. The same menu stayed visible on every detail page.

![Home showing the site, area, four machine links and their process overview](ontology-driven-views-proof/stage2-home.png)

[Motor speed](ontology-driven-views-proof/stage2-motor01.png) · [Pump flow](ontology-driven-views-proof/stage2-pump01.png) · [Tank level](ontology-driven-views-proof/stage2-tank01.png) · [Valve state](ontology-driven-views-proof/stage2-valve01.png)

The synthetic publisher had stopped after an MQTT connection reset. Home and all four detail pages displayed **No reading**. The valve showed the unavailable indicator. This session verified navigation and unavailable-data rendering. Zero lane-owned headless browser processes remained after capture.

The installed proof resources use the branch's templates. For the mini's cached renderer, numeric pack settings were resolved to their declared numbers when staging view dimensions and trend capacity. Rendering with the exact branch build remains part of the queued check.

Hardcoding gate pending the exact-head mini run. New site-project settings are `node_path`, `menu_width`, `menu_background`, `menu_row_width` and `menu_row_height`.

### Stage 1 product readiness (23:35 rule)

The site output must be added through Site → Out so the running collector delivers original sealed records with its delivery bookmark and retries. The temporary presentation relay has been stopped. Its bindings were removed from the staged site project. No live-plant output has been added or approved. The site view defaults to No reading without a configured source.

| Prerequisite | Status |
|---|---|
| Merge the Sparkplug template and generator changes to main | Pending exact-head mini checks, architecture gate and reviewer acceptance. The branch still differs from main in the Sparkplug writer and template code. |
| Update the plant to reviewed main | Assigned to Claude. This update restarts the live plant. |
| Add and approve the site output | Pending the update and owner approval. The [package setup](../../connectors/native-mqtt/sparkplug-setup.toml) declares broker host, port, group, edge node, and username/password references. It accepts a reviewed package-data key for the publication layout. The [shipped layout](../../config/publication-layout.toml) defaults to flat. The setup manifest has no direct template-shape selector. Templates need a reviewed, installed template-layout key selectable through Out; its availability in the updated installation remains to be verified. |

### Withdrawn diagnostic using the native adapter

The site has its own Sparkplug group and node on the mini's Gateway broker, separate from the synthetic proof. A temporary mini-local presentation relay read sealed records with the site's read-only Kyubi CLI and passed the latest confirmed numeric samples to the native Kyubi Sparkplug adapter. The relay uses its own delivery sequence. It does not send commands or configuration to the plant source. There is one device per machine. All five kinds are unconfirmed, so the adapter exposes the confirmed members without assigning a machine-kind template.

| Verification on the mini | Count |
|---|---:|
| Confirmed channels matched by device and address | 8 |
| Devices found by their generated MQTT Engine tag paths | 5 |
| Numeric tags found | 8 |
| Tag values equal to the corresponding latest Kyubi readings from one comparison snapshot | 8 |
| Tags observed changing during comparison | 8 |
| Explicit source quality flags supplied | 0 |

The comparison took two sampling rounds. The second round matched all eight point values from the same Kyubi snapshot. Plant readings, tag names and addresses stayed on the mini. Source quality is absent throughout this snapshot. The site view is configured to show **quality not reported** alongside the readings. Gateway tag transport quality is a separate signal. This experiment used its own presentation envelopes. The relay is stopped and these values do not establish stage 1 product delivery.

The temporary, relay-bound view digest was `674cd7c7c9d334d4a78aaa1aa256f1c03675e3b937216c521d08a8793a38ce58`. At the last check the site client returned HTTP 404 pending owner activation. The diagnostic tag comparison succeeded, but it bypassed Site → Out, native collector delivery, retries and bookmarks. It cannot satisfy the product-path requirement. The site Perspective screenshot remains pending.

### Generator architecture gate

The architecture test reads representation packs, common context link declarations and generate-pack templates and checks string literals in the sources of both generator crates. New settings include allowed symbol states, the site image path prefix, the two kind-ID naming fields, indicator flag, page dimensions, trend capacity, palette and tag-provider settings. The exact-head architecture test result is pending the mini run.

### Site project, stage 1

The mini generated a separate Perspective project with its name derived from the confirmed site. It combines [site project resources](../../generate/packs/perspective-site-project) and the existing [overview pack](../../generate/packs/perspective-process-overview). The root page is the five-machine overview. Installation created a new directory and refused to overwrite any existing project. KyubiScreenProof was left as it was. The site-specific resources and identities are kept on the mini.

The site has eight confirmed channels and no approved connections. A read-only check of the running plant log matched **8 of 8 channels** by source device and address. All eight had numeric samples and collector timestamps. None supplied explicit source quality. The local engine was still collecting new records. This verifies the source side. Live values in the site Perspective project still need delivery and session proof.

The generator obtains its edge list from the approved context link store. Each emitted edge now also carries the selected context schema's forward and reverse wording. The Perspective pack uses those words for its captions and supplies neutral wording for unlabeled edges. The synthetic fixture contains test data in the normal confirmed-link format, not a second diagram edge list. The root of the accepted proof remains available separately for review.

### Live plant model and proof-screen handoff

The mini generated the plant overview from the active plant mapping bundle (revision 0005). It contains **5 machines, 8 confirmed points, 5 unconfirmed kinds and 0 confirmed connections**. Generation used an isolated, read-only copy of the active mapping and its installed channel catalogue, the ISA-95 hierarchy and the installed ONT-001 representations. The synthetic fixture uses ISA-88. The online plant configuration and mapping were not edited.

The generated plant resources are installed under `KyubiScreenProof/com.inductiveautomation.perspective/views/plant/`. Its separate route is `/data/perspective/client/KyubiScreenProof/plant`. Each machine has the fallback symbol. The overview can show a reading only when its source is bound. No matching device paths were found for these machines under MQTT Engine's Edge Nodes, so the plant view has no configured MQTT node. For this installation the unbound tag subscriptions were removed so an empty path cannot resolve against an unrelated default provider. The readout defaults to No reading. Once a site node is verified, reinstall the generated view with that node as its input. The installed plant view digest is `f4d09e2226360a067ec272114175daadeaabc6707e59991830bfda9edfe90c2d`. The plant manifest digest is `165603a7b092cc90599ae6ad7fff8a39d6165e14604bfba5bd145c482635c37f`. To remove this addition, remove the plant page route and the plant view folder in KyubiScreenProof.

The root route continues to serve the synthetic proof. The revised relation captions use separate incoming and outgoing labels supplied by the Perspective pack and show one fact per line. Its new generated manifest digest is `7b04764ab49f65777f7a6b3be0746b5b62d5673a11c949ddffb0db0ba496491e`.

The accepted synthetic captures below precede the wording edit. The same session shows the coupling and both pipes, the changing tank fill and the timestamped pump and motor traces. The first capture includes 18 samples over 34 seconds for each trace.

![Accepted synthetic overview](ontology-driven-views-proof/connected-a.png)

![Same connected overview ten seconds later](ontology-driven-views-proof/connected-b.png)

#### Live reading delivery options for owner decision

| Path | What the site would need |
|---|---|
| Read the site's PostgreSQL readings with a Perspective named query | A Gateway database connection with read-only access, a parameterized latest-reading query for confirmed channel IDs, timestamps and quality, a polling interval, and a licensed Perspective runtime. [Ignition query bindings](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/working-with-perspective-components/bindings-in-perspective/query-bindings-in-perspective) |
| Subscribe to an OPC UA source | A site OPC UA server that exposes the points with timestamps and quality, a trusted Gateway OPC connection, read-only credentials, a mapping from confirmed channels to nodes, and the appropriate licensed Gateway modules. [Ignition OPC UA connections](https://www.docs.inductiveautomation.com/docs/8.3/ignition-modules/opc-ua) |

Neither option requires the MQTT Engine or MQTT Distributor trial. Each would require separate site configuration.

### Connected overview revision

The mini generator read the three declared links from the confirmed store and emitted the order motor, pump, valve, tank. Its generated manifest SHA-256 is `5c9c7cb8d4bc25f2dd2a741c85f23f8653b2560b4b51d6526ee406b1c42cd9fa`. The installed overview, including the proof node path, has SHA-256 `40fd0435b137a643bb2ef9fdd103fa892775d6d5bbd3dddc999371526ad89703`.

The vessel uses the good sample and confirmed range to draw a clipped liquid fill. Speed and flow retain up to 64 timestamped samples per session. The trend reports how many samples it has collected, shows their elapsed time once three are available, and plots those values. The cards now take their height from their contents. At the last browser check, the Gateway still served the earlier overview. The two captures below verify moving readings on that earlier revision.

The 21:05 mini train failed in `shape::tests::pack_only_extra_things_relations_and_attributes_project_confirmed_values` at `shape.rs:301:9`. Its assertion reported `left: 8`, `right: 7` after the common schema gained the drive shape. The test now derives the expected total from its two input packs and retains its checks on the projected entities and attributes.

### Moving readings verified in Perspective

The following two screenshots came from the same desktop Perspective session on the mini, ten seconds apart. All four synthetic readings changed in the view.

| Reading | First capture | Ten seconds later |
|---|---:|---:|
| Motor speed | 10.534 rpm | 11.94 rpm |
| Pump flow | 7.023 L/s | 7.96 L/s |
| Tank level | 3.511 m | 3.98 m |
| Valve state | Open | Closed |

![First live Perspective capture](ontology-driven-views-proof/proof-a.png)

![Same Perspective session ten seconds later](ontology-driven-views-proof/proof-b.png)

The tank's numeric level and range rendered. Its fill was hidden. This revision removes the fixed visibility flag that hid the vessel even with good quality. The captures above predate the connection drawing.

### Where the connections come from

| Source | What the current path does | Can it write a confirmed feeds relation? |
|---|---|---|
| Relationships screen | A person selects the relation and named endpoints. Approval records the decision in the hub and writes the confirmed set beside the mapping. The collector uses that set in its context snapshot. | Yes, following approval. See [approval writer](../../crates/kyubi-role-screen/src/front_door_links.rs) and [confirmed-link store](../../crates/kyubi-collector/src/context_links.rs). |
| DEXPI P&ID | The document reader resolves connection endpoints through nozzle ownership and emits a connection finding with a source location. The finding needs verification of endpoints and direction. | The hub records a connection finding as relation evidence with value `connects to:<target>`. Confirming the drawing records a document decision and links the document to its filing targets. It does not persist a machine-to-machine link in `context-links.json`. Today Relationships approval supplies the confirmed directed edge used for the pipe. See the [hub conversion](../../crates/kyubi-role-screen/src/front_door_hub.rs) and [document decision](../../crates/kyubi-role-screen/src/front_door_documents.rs). See [DEXPI reader](../../crates/kyubi-documents/src/dexpi.rs). |
| PLC program | Program references can support a proposed dependency. A control or data dependency alone does not establish material flow. | No direct confirmed feeds writer was found on the PLC import path. A person can confirm a relationship using the evidence. |

The [synthetic fixture](../../fixtures/perspective-process/context-links.json) declares motor01 drives pump01, pump01 feeds valve01 and valve01 feeds tank01. The common context schema already declared feeds. This change adds drives with distinct driver and driven endpoints. Both relation types are data in the [common schema](../../context/schema/common.toml). Generation reads the approved link store, matches endpoint identities to confirmed machine paths, then orders the cards upstream first. The overview renders feeds as a solid pipe and drives as a dashed coupling. The connected drawing still needs live-session verification.

### Active overview after the trial reset

The four-machine overview loaded in a desktop Perspective session with trial time remaining. Two captures of the same session ten seconds apart both showed **No reading** for motor speed, pump flow, tank level and valve state. The range separator was garbled. This is a failed screen verification.

![Active four-machine overview with missing readings](ontology-driven-views-proof/overview-before-binding-fix.png)

The generated indirect bindings contained bare property paths. The corrected templates use numbered substitutions with braced Perspective property references. The overview now formats each value together with its unit. The corrupted text was already present in the source template. A generator regression test checks a non-ASCII engineering unit at the byte level and the range separator in the parsed view. The corrected resources were generated on the mini and installed only in KyubiScreenProof. Manifest SHA-256 is `3da93b1ad6928f6d644d7b9784f49643bef688a1c2bae9fa2ade2e258488a4bf` and installed overview SHA-256 is `8766992861f40d6606234d7eaf9a70b2cfcd59df2c550416b6c3045b36f0fda6`. The last session still showed the earlier revision. Completion requires two session screenshots ten seconds apart showing all four readings change.

### Four-machine retry

Two Gateway tag exports ten seconds apart confirmed that all four synthetic readings changed under `KyubiProof/ScreenDemo`.

| Proof tag | 20:32:41 UTC | 20:32:51 UTC |
|---|---:|---:|
| Tank level (m) | 2.090 | 2.081 |
| Pump flow (L/s) | 4.180 | 4.162 |
| Motor speed (rpm) | 6.270 | 6.243 |
| Valve open indication | true | false |

After the trial reset, all four original detail pages rendered but showed null readings. Their view input `nodePath` had an empty default. A query parameter sent by the browser goes into `page.props.urlParams`. The four installed resources now set their proof node explicitly. [Perspective page parameters](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/pages-in-perspective)

![Tank detail with missing readings](ontology-driven-views-proof/tank.png)

The [pump](ontology-driven-views-proof/pump.png), [motor](ontology-driven-views-proof/motor.png) and [valve](ontology-driven-views-proof/valve.png) captures show the same failed session proof.

The mini generated the new `perspective-process-overview` resources from the four synthetic machines with its existing binary. The proof fixture uses a 0 to 4 m display scale for the tank. The new files are `com.inductiveautomation.perspective/views/overview/{view.json,resource.json}` under KyubiScreenProof. The page configuration maps both `/` and `/overview` to this view. Its generated manifest SHA-256 is `47eaad1cb6316558b877885c381c257598889a62daf756999d6b03005747c51c`. The installed view with the proof node default has SHA-256 `aecb44ae54cd3ef358e4e32b52cc8ff805b36a762a36d990bbc866c91f24fdee`.

Desktop and phone sessions still returned the old tank-only page after installation. Visual review and moving-value verification on the overview await activation. To revert just this addition, restore the root route to tank, remove the overview route and remove the overview view folder from KyubiScreenProof.

### Original project installation

The approved project is `KyubiScreenProof`. Its four generated resources came from `~/kyubi-seed/.live-15c/model-preview/views`. The SHA-256 of `generated-set.json` is `e65c0e13fba9b8acc0c7d6d48f3b9b0fc704e3feb166154a5f9adf4819d42d7e`. All eight generated files matched their manifest digests before installation.

The project files are under `~/ignition/data/projects/KyubiScreenProof/`. The following list is relative to that folder.

- `project.json` declares the dedicated project.
- `com.inductiveautomation.perspective/views/{tank,pump,motor,valve}/` each contains the generated `view.json` and `resource.json`.
- `com.inductiveautomation.perspective/page-config/` contains `config.json` and `resource.json`. The configured paths are `/` and `/tank` for the tank, plus `/pump`, `/motor` and `/valve`.

After the project scan, all four routes in KyubiScreenProof returned HTTP 200. Chromium opened each route in its own Perspective session on the mini. Tank, pump, motor and valve each displayed “Trial Expired” before the machine view rendered. The proof broker also refused the localhost connection on port 1883. Live binding readback remains pending for all four machines.

![Tank route on the mini displaying the Perspective trial expiry screen](ontology-driven-views-proof/perspective-trial.png)

To remove the installation after activation, delete only `KyubiScreenProof` on the Gateway Projects page and verify its client URL is unavailable. If registration is still pending, remove only the above dedicated project folder and have the owner confirm the Projects list. The preview and import ZIP reside separately in the lane's proof folder.

## Runtime selection

A selected dictionary can declare a relative `representation_folder` containing `pack.json`. A child dictionary inherits its parent's folder unless it declares a replacement. Generating machine views reads the selected file within the generator's file byte limit. The pack's policy defines the fallback and boolean roles, boolean encodings, meanings that retain their own widgets, indicator and trend widgets, and allowed site image extensions.
