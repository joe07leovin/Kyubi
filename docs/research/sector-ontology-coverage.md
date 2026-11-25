# Can one Kyubi model describe six sectors?

**Yes for a common observation; only partly for the work around it.** In each sector a point can identify its source, the equipment or place observed, what was measured, its unit, time, quality and evidence. A site can add names through packs. A batch execution, a grid connection, a consignment changing custody and an air handler serving a zone also need identities and relationships of their own. Flattening those facts into equipment classes or signal labels would lose who participated, in what role, and when the assertion was true.

The comparison uses [main ONT-001 v0.1](https://github.com/joe07leovin/Kyubi/blob/4dfd802b/ontology/ont-001.json) and [seed branch ONT-001 v0.2](https://github.com/joe07leovin/Kyubi/blob/b0f0265a/ontology/ont-001.json). Main has 12 equipment classes, 17 signal properties and 39 units. The seed has 147, 74 and 56. It adds considerable process equipment and pump instrumentation. Its one parent per term, unit-to-measure hints and draft component rules have different meanings from instance topology, state transitions and business events. Kyubi already has separate context schema, formula and business-record mechanisms. A sector pack can build on those without treating a proposed relationship as a confirmed site fact. [Inheritance](../adr/0017-ontology-inheritance.md) · [Context levels and roles](../../context/schema/isa95-isa88.toml) · [State formula example](../../config/formulas/pump.toml) · [Business model requirements and implementation caveat](../business-relationships-and-documents.md)

## Coverage of the public models

**Coverage = covered source terms divided by all counted source terms.** Partial matches contribute zero to that percentage. The denominator includes reference-only terms. A count for an open-ended sector exists only after fixing the sources, versions and attribution rules. These results measure vocabulary alignment to ONT-001. They do not measure plant performance or compliance with a normative standard.

| Sector | Public model terms | Main covered / partial / missing | Main coverage | Seed covered / partial / missing | Seed coverage | Proposed missing | QUDT units |
|---|---:|---|---:|---|---:|---:|---:|
| [buildings](public-models/proposed-packs/buildings.jsonl) | 3,737 | 34 / 807 / 2,896 | 0.91% | 51 / 888 / 2,798 | **1.36%** | 2,493 | 206 |
| [manufacturing](public-models/proposed-packs/manufacturing.jsonl) | 21,857 | 30 / 400 / 21,427 | 0.14% | 48 / 563 / 21,246 | **0.22%** | 17,108 | 33 |
| [power-energy](public-models/proposed-packs/power-energy.jsonl) | 14,632 | 48 / 1,034 / 13,550 | 0.33% | 56 / 1,121 / 13,455 | **0.38%** | 10,171 | 25 |
| [process](public-models/proposed-packs/process.jsonl) | 29,110 | 103 / 2,734 / 26,273 | 0.35% | 512 / 3,234 / 25,364 | **1.76%** | 10,894 | 126 |
| [supply-chain](public-models/proposed-packs/supply-chain.jsonl) | 9,880 | 57 / 70 / 9,753 | 0.58% | 93 / 112 / 9,675 | **0.94%** | 8,977 | 1,342 |
| [water](public-models/proposed-packs/water.jsonl) | 10,373 | 49 / 499 / 9,825 | 0.47% | 288 / 430 / 9,655 | **2.78%** | 9,423 | 27 |

Each sector link opens every missing, proposable term in that sector as JSON Lines. Each proposal carries its source, identifier, label and kind. Additional fields preserve source-declared parents, domain/range, transition endpoints, units and QUDT links where available. These are open-ended source records for review. Relations, states, groups and events require a binding outside ONT-001's equipment, property and unit lists. [Complete grade ledgers](public-models/grades/) · [Counts by source, kind and sector](public-models/counts.json) · [QUDT unit IDs and sector evidence](public-models/qudt-by-sector.json) · [Source artifacts and SHA-256](public-models/sources.json) · [Attribution and licences](public-models/NOTICE.md)

## How terms were counted

* **Identity.** Each named RDF term has its IRI. Each OPC declaration has a namespace and NodeId. Schema types, fields and literals retain their owner path. Two occurrences of one source identifier count once. Two fields with the same local name under different types count separately. Shared JSON schema definitions are deduplicated by name. XSD totals include named types, fields, enum literals, groups and constraints. Actual observations, anonymous OWL restrictions, examples, prose and arbitrary strings allowed by an extension pattern are outside the denominator.
* **Scope.** The assigned model contributes its whole public artifact. Pumps contributes to water and process. The cross-sector AAS registry is assigned to manufacturing. Cross-sector sums therefore contain intentional overlap. Imports are separate vocabularies. The manifest pins publisher bytes. Model revisions and exceptions appear below.
* **Covered.** Evidence is an upstream ID in Kyubi provenance, a matching unit code or symbol, a QUDT unit crosswalk, or an exact canonical name or synonym on a compatible equipment or measurement axis. Names ignore case and punctuation. Unit symbols retain case. Distinct source identities can map to the same Kyubi term.
* **Partial.** A generic state carrier, a declared broader class, a name with a different role, an ambiguous unit or a qualified term preserves some meaning. Each positive grade includes its target and basis. A generic temperature point captures one aspect of a temperature alarm. It cannot preserve the alarm condition.
* **Missing.** The declared rules establish no mapping to the pinned ontology. This is a reproducible, conservative crosswalk. The ledgers distinguish source-identity matches from name-based and broader candidates. They have not had independent term-by-term engineering adjudication. A site pack or a separate Kyubi layer may express more than ONT-001.
* **Sector units.** The full QUDT 3.5.4 Units-All catalogue has its own ledger. A sector gets the distinct QUDT units evidenced by explicit unit IRIs, Rec 20 codes or unambiguous case-sensitive symbol/UCUM matches. A free-text unit field by itself cannot identify any particular QUDT unit. A unit declared independently by two publishers counts as one term in each source vocabulary.

## Counts per public model

Each link opens every term, its two grades and its seed eligibility. The counts file breaks each source down by kind. Source totals below describe public models, not normative catalogues.

| Public model | Sector | Terms | Main covered / partial / missing | Seed covered / partial / missing | Missing and proposable | Artifact boundary |
|---|---|---:|---|---|---:|---|
| [AAS](public-models/grades/AAS.jsonl) | manufacturing | 514 | 0 / 1 / 513 | 0 / 1 / 513 | 513 | 3.2 Part 1 XML metamodel. |
| [B2MML](public-models/grades/B2MML.jsonl) | manufacturing | 6,812 | 0 / 37 / 6,775 | 0 / 37 / 6,775 | 6,775 | MESA 0701 B2MML XSDs, including the common schema. |
| [BatchML](public-models/grades/BatchML.jsonl) | manufacturing | 1,237 | 0 / 22 / 1,215 | 0 / 22 / 1,215 | 1,215 | BatchML XSDs. Common B2MML declarations counted once under B2MML. |
| [Brick](public-models/grades/Brick.jsonl) | buildings | 2,380 | 6 / 759 / 1,615 | 10 / 823 / 1,547 | 1,547 | Brick-only 1.4.4, Brick namespaces including named tags and shapes. |
| [CBV](public-models/grades/CBV.jsonl) | supply-chain | 112 | 0 / 0 / 112 | 0 / 0 / 112 | 0 | GS1 CBV Turtle, own IRIs. |
| [CGMES](public-models/grades/CGMES.jsonl) | power-energy | 4,823 | 0 / 93 / 4,730 | 0 / 112 / 4,711 | 4,711 | Union of ENTSO-E CGMES 3.0 RDFS2020 profiles. RDFS2019 header is an alternate encoding. |
| [DEXPI](public-models/grades/DEXPI.jsonl) | process | 1,806 | 46 / 88 / 1,672 | 209 / 76 / 1,521 | 1,521 | 2.0.1 Core, Plant and Process declarations, property templates, enumeration and unit sheets. |
| [EPCIS](public-models/grades/EPCIS.jsonl) | supply-chain | 94 | 0 / 0 / 94 | 0 / 0 / 94 | 0 | GS1 EPCIS Turtle, own IRIs. |
| [Haystack](public-models/grades/Haystack.jsonl) | buildings | 1,151 | 11 / 47 / 1,093 | 15 / 65 / 1,071 | 766 | All library trio definitions, scoped enum keys and declared preferred units. |
| [IDTA-templates](public-models/grades/IDTA-templates.jsonl) | manufacturing | 12,771 | 16 / 314 / 12,441 | 24 / 466 / 12,281 | 8,170 | Published registry, template JSON representations across versions and AASX XML where a directory has no JSON. Qualified elements, concepts, value lists and units. Excludes deprecated trees and standalone example payloads. |
| [Machinery](public-models/grades/Machinery.jsonl) | manufacturing | 192 | 0 / 1 / 191 | 2 / 3 / 187 | 177 | 1.04.2 NodeSet, declarations and base reference types used. |
| [OCPP](public-models/grades/OCPP.jsonl) | power-energy | 2,238 | 10 / 232 / 1,996 | 11 / 246 / 1,981 | 0 | Official 2.0.1 Edition 4, Part 3 schemas and all six Appendix v1.5 CSV tables. Component-variable-instance bindings stay scoped. |
| [OpenADR](public-models/grades/OpenADR.jsonl) | power-energy | 254 | 0 / 3 / 251 | 0 / 3 / 251 | 251 | Alliance 3.1.0 YAML via attributed public mirror. Schemas, fields, literals and named operations. |
| [OpenADR-enumerations](public-models/grades/OpenADR-enumerations.jsonl) | power-energy | 122 | 0 / 12 / 110 | 0 / 12 / 110 | 110 | Alliance enumeration schemas in OpenADR_Alliance. |
| [PCA-RDL](public-models/grades/PCA-RDL.jsonl) | process | 17,199 | 0 / 2,155 / 15,044 | 0 / 2,738 / 14,461 | 0 | PCA public ISO 15926-4 Edition 3 index, 19 discipline pages, unique RDS IDs. Reference only. |
| [PackML](public-models/grades/PackML.jsonl) | manufacturing | 298 | 0 / 25 / 273 | 0 / 34 / 264 | 247 | Pinned NodeSet, including states, transitions and base reference types used. |
| [Pumps](public-models/grades/Pumps.jsonl) | process, water | 9,979 | 34 / 490 / 9,455 | 261 / 420 / 9,298 | 9,289 | 1.0.0 NodeSet. Individually identified variable instances, fields, engineering units and base references count. |
| [QUDT](public-models/grades/QUDT.jsonl) | sector subsets | 2,945 | 26 / 8 / 2,911 | 45 / 11 / 2,889 | 2,889 | 3.5.4 Units-All, named qudt:Unit subjects. Only evidenced subsets enter sector totals. |
| [SAREF4WATR](public-models/grades/SAREF4WATR.jsonl) | water | 144 | 5 / 9 / 130 | 6 / 10 / 128 | 128 | 2.1.1 Turtle, own named resources, one row per IRI. |
| [SAREF4WATR-reused](public-models/grades/SAREF4WATR-reused.jsonl) | water | 17 | 0 / 0 / 17 | 0 / 0 / 17 | 0 | External classes, object/datatype properties and individuals explicitly typed in the same graph. Reference only. |
| [SCL](public-models/grades/SCL.jsonl) | power-energy | 1,309 | 0 / 6 / 1,303 | 0 / 6 / 1,303 | 0 | IEC SCL 2007B4 XSDs distributed by RTE. Named logical node codes and schema constraints included. |
| [SunSpec](public-models/grades/SunSpec.jsonl) | power-energy | 5,861 | 29 / 688 / 5,144 | 34 / 742 / 5,085 | 5,085 | All JSON model definitions, groups, points, symbols and units. SMDX is an alternate serialisation. |
| [UN-CEFACT](public-models/grades/UN-CEFACT.jsonl) | supply-chain | 8,332 | 32 / 67 / 8,233 | 49 / 109 / 8,174 | 7,682 | Buy–Ship–Pay archive. Seven domains plus their Turtle code lists. External lists have separate rights. |
| [WaterML](public-models/grades/WaterML.jsonl) | water | 131 | 0 / 0 / 131 | 0 / 0 / 131 | 0 | Six Timeseries 2.0 XSDs, schema revision 2.0.2. GML, SWE and O&M are distinct dependencies. |
| [WaterML-register](public-models/grades/WaterML-register.jsonl) | water | 75 | 0 / 0 / 75 | 0 / 0 / 75 | 0 | OGC WaterML definitions register, named entries and groupings. |

**Scope of the standards substitutes.** ISA-95/88 use MESA XSDs, IEC 61850 uses SCL, and IEC CIM uses ENTSO-E profiles. PCA's production SPARQL URL returned HTTP 404. The count above uses PCA's independently accessible Edition 3 discipline index. A total for the production endpoint and its additional extensions could not be verified. The underlying restricted normative catalogues are **not countable without licence** here. [PCA public index](https://staging4.data.posccaesar.org/iso/15926-4) · [PCA service directory](https://old.posccaesar.org/rds/endpoints/)

**Source-level checks.** The B2MML EquipmentLevel1Type values are Enterprise, Site, Area, ProcessCell, Unit, ProductionLine, WorkCell, ProductionUnit, StorageZone, StorageUnit, WorkCenter, WorkUnit, EquipmentModule, ControlModule, Other. The PackML NodeSet declares 19 state nodes across its machines and 26 transition nodes. The SCL public model lists 159 system/domain logical-node class declarations. Its extension pattern permits other four-letter identifiers.

**Updated licence decisions.** The ENTSO-E RDFS file headers and NOTICE permit adaptation under Apache-2.0. OpenADR's 3.1.0 YAML declares Apache-2.0, and the Alliance enumerations carry that licence separately. OCPP Edition 4 Part 0 and its v1.5 appendix publication specify CC BY-ND 4.0. The JSON/CSV distribution supplied no broader adaptation grant identified here. IDTA-authored terms carry the repository's CC BY 4.0 grant, with separate treatment for external semantic identifiers. [ENTSO-E](https://github.com/entsoe/CGMES-AP) · [OpenADR YAML](https://github.com/grid-coordination/openadr3-specification/tree/17b91725e0f07203574ddc946e28def31cb11e44/3.1.0) · [Alliance enumerations](https://github.com/oadr3-org/openadr3-schemas) · [OCA distribution](https://openchargealliance.org/my-oca/ocpp/)

## Reading the sector examples

The following tables explain the practical consequences of the term-level results. The counts above come from the full public-model ledgers.

## Manufacturing

| Question and source model | Main | Seed branch | Evidence and proposed treatment |
|---|---|---|---|
| Physical equipment on a packaging line (ISA-95/B2MML, PackML, Machinery) | Partial | Partial | Pump and valve exist in both. The seed adds conveyor, packaging-system and motor. Add work-cell and filling-machine. A cell groups assets and is not necessarily a component of one machine. |
| Counting pieces, speed and elapsed cycle time (PackML and production performance) | Partial | Partial | Both have count, speed, rpm and duration in s. Distinguish reject-count and cycle-time. A good-piece count and a reject count have the same dimension and different meanings. |
| Unit procedure, operation, phase, recipe and material lot (ISA-88/BatchML, B2MML) | Missing | Missing | The context pack has batch roles. Neither ontology binds a dated execution to its recipe revision, material input and output lot. Preserve these as identified records. |
| Machine state and mode (PackML companion) | Partial | Partial | A generic state is available. Executing, held and aborted carry machine-state semantics; operating mode is a separate axis. A site maps recorded values under a named, versioned model. |
| Asset identity, type/instance and submodel membership (AAS/IDTA) | Partial | Partial | A class can classify a machine. Shell identity, a particular asset's submodel and semantic references require scoped identifiers. A shell's submodel is not a physical part. |

## Power and energy

| Question and source model | Main | Seed branch | Evidence and proposed treatment |
|---|---|---|---|
| Generator, turbine, inverter, breaker and charging station (CIM, IEC 61850, SunSpec, OCPP) | Missing | Partial | Seed adds electric-generator and turbine. Neither file has the remaining grid and charging equipment. Keep the EVSE distinct from a station or connector. |
| Voltage, frequency, power and energy readings (SunSpec, CIM, OCPP) | Covered | Covered | Both have voltage/V, frequency/Hz, power/kW and energy/kWh. Preserve import/export direction and phase as context. |
| Current, reactive power and storage charge (SunSpec, IEC 61850) | Partial | Partial | Both have a percent unit. Seed adds electric-current/A and kV. Reactive power with kvar and state of charge with a capacity basis still need explicit meanings. |
| Breaker position, inverter operating state, charger availability and demand-response event status | Partial | Partial | Position and state exist. A breaker trip, unavailable EVSE and cancelled demand-response event apply to different subjects. A curtailment request and measured power are different records. |
| Terminal joined to connectivity node; charging transaction on EVSE; event targeting a resource (CIM, OCPP, OpenADR) | Missing | Missing | Topology must allow several devices per node. A transaction and a dispatch interval have identities, participants and times. A containment tree cannot recover those facts. |

## Supply chain

| Question and source model | Main | Seed branch | Evidence and proposed treatment |
|---|---|---|---|
| Handling and transport equipment (UN/CEFACT) | Missing | Partial | Seed has forklift-truck, truck, ship and transportable-container. Add pallet and refrigerated-container. A consignment is a business object that can span containers. |
| Counts, mass and cold-chain temperatures (EPCIS sensor reports, UN/CEFACT measures) | Partial | Partial | Both have count, kg and temperature/degC. Seed adds mass. Neither separates gross from net mass or records which lot the measurement accompanies. |
| Shipment disposition, business step and event time (GS1 EPCIS/CBV) | Missing | Missing | A shipping or receiving step describes activity; a disposition describes the object's condition. Preserve event time and recording time separately from an equipment state. |
| Pack/unpack aggregation, transformation inputs/outputs and custody change (EPCIS, Buy-Ship-Pay) | Missing | Missing | A pallet may carry different children tomorrow. Preserve event identity, parent and children or input and output lots, parties, read point and business location. |

## Water

| Question and source model | Main | Seed branch | Evidence and proposed treatment |
|---|---|---|---|
| Pumps, valves and tanks in a water network | Covered | Covered | The three base equipment kinds are present. The seed also distinguishes centrifugal pumps and filter equipment. |
| Water meter, treatment vessel, network zone and monitoring station (SAREF4WATR, WaterML) | Partial | Partial | Vessel and pump cover some physical equipment. Water-meter and clarifier are candidates. A sampling location and a supply zone need place identities independent of the device. |
| Pressure, flow, pH, conductivity and sampled water quality | Partial | Partial | Both carry bar, m3/h, pH and uS/cm. Seed adds volume-flow-rate and volume. Neither supplies turbidity with a measurement method or residual chlorine with a concentration basis. FNU and NTU should retain their respective methods. |
| Meter condition and time-series observation status | Partial | Partial | Equipment state exists. Meter alarms, estimated readings, censoring and missing observations must keep separate meanings. WaterML series metadata can identify procedure, interpolation and quality. |
| Observation of a feature at a monitoring point; meter serving a network zone | Missing | Missing | A replacement meter can monitor the same point. Keep the observed feature, procedure, point and sensor independently identifiable. |

## Process industries

| Question and source model | Main | Seed branch | Evidence and proposed treatment |
|---|---|---|---|
| Vessel, reactor, agitator, pump and heat exchanger (DEXPI) | Covered | Covered | Direct entries in both. Seed adds specialisations such as centrifugal-pump, pressure-vessel and plate-heat-exchanger. |
| Pump head, efficiency and fluid properties (Pumps NodeSet, QUDT) | Partial | Covered | Main has pressure, flow and power. Seed explicitly names pump-total-head, pump-efficiency, density and dynamic-viscosity and includes m, pct, kg/m³ and Pa·s. Unit compatibility still needs review at binding time. |
| Detailed separation and heat-transfer duty | Partial | Partial | Seed adds process-column and tube-bundle. Both lack explicit vapour-fraction and fouling-resistance. Preserve the mass or amount-of-substance basis of a vapour fraction. |
| Operating condition and physical connection (DEXPI, ISO 15926 as reference) | Partial | Partial | Both can hold a state reading. The seed adds nozzle classes and draft compositions. A nozzle belonging to a vessel does not establish which stream enters it, its direction, or whether an isolation was in force at an event time. |

## Buildings

| Question and source model | Main | Seed branch | Evidence and proposed treatment |
|---|---|---|---|
| Central plant and air distribution (Brick, Haystack) | Partial | Partial | Both have boiler, heat-exchanger, pump and valve. Seed adds fan and cooling-tower. Neither names air-handling-unit or air-damper. Floors, rooms and thermal zones are places with potentially overlapping extents. |
| Air temperature, humidity, occupancy and air quality | Partial | Partial | Both have temperature and degC. Seed adds ambient-humidity. Count alone cannot distinguish occupants from cycles. Propose occupancy-count and carbon-dioxide-concentration with a site-declared sampling basis. |
| Operating mode and point function | Partial | Partial | A state and a temperature reading exist. An occupied schedule, measured occupancy and occupied-mode command answer different questions. Keep command, feedback and setpoint roles. |
| Equipment feeds zone; point observes equipment; device located in room (Brick relationships, Haystack refs) | Missing | Missing | An air handler can serve many zones and sit in a different room. Model service, observation and location independently so a room move does not change a service relationship. |

## What transfers between sectors

| Shared concept | Useful common representation | Distinction to preserve |
|---|---|---|
| Pump, valve, motor, heat exchanger and meter | Reuse one equipment identity and the narrowest evidenced kind. A water pump and a building-loop pump can share a class. | A meter's subject and network role belong to the binding. The same unit or instrument class cannot identify the commodity. |
| Temperature, pressure, elapsed time, energy and count | Reuse measure and unit identities across packs, with source and effective dates. | kW differs from kWh; gross differs from net; an accumulated counter differs from its interval change. |
| Site, equipment, point and feature of interest | Give the physical asset, spatial extent and observed subject their own identities. | Installed-in, serves, feeds, part-of and observes can coexist between different pairs. |
| State, event and interval | Reference a versioned state scheme or event type and keep the recorded value, source and time. | A sampled state alone does not prove a transition, custody transfer, production completion or delivered demand response. |
| Product, material lot, execution and participant | Reuse an identified event with typed participants, quantities, units and evidence. | A batch can consume several lots and produce several outputs. A static parent field loses that lineage. |

## Local UK water PLC check

One local PLCopen XML export was parsed read-only. The input stayed on the laptop. The companion telemetry recording was outside the PLC-file denominator. The XML contained 28 program organisation units. The denominator was **561 declarations** immediately inside variable lists: 288 local, 142 global, 81 input, 38 output and 12 in/out. Structure members, diagram pins, contacts and coils were excluded. Of those declarations, 179 had a documentation element, one had an address attribute and none had a direct unit attribute.

For each declaration, take only its name, split camel case and acronym boundaries, then extract lower-case ASCII alphabetic runs. Apply the same transformation to each snapshot's canonical class/property names and synonyms. Count a term when its complete token sequence occurs contiguously. Require three alphabetic characters in the term, except for pH. Deduplicate aliases of the same term. Score equipment and property separately; leave competing terms unresolved. Comments, addresses, values, inherited expectations and sector proposals contributed no matches. This is a local lexical mapping of the source file, distinct from the product's configured naming pipeline and from a labelled accuracy test.

| Result on the same 561 declarations | Main | Seed branch |
|---|---:|---:|
| One equipment-class candidate | 35 | 37 |
| One signal-property candidate | 82 | 83 |
| Multiple property candidates | 2 | 2 |
| One candidate on **both** axes | 4 (0.7%) | 4 (0.7%) |
| Some evidence, incomplete or ambiguous | 111 (19.8%) | 114 (20.3%) |
| No candidate on either axis | 446 (79.5%) | 443 (79.0%) |

The last three rows partition the file. Seed expansion reached three additional declarations on at least one axis and yielded no additional complete pair. These counts measure candidate coverage. PLC locals include control logic and parameters; some should have no equipment binding. Without a reviewed answer key, accuracy, installed-asset counts, unit correctness, state transitions and real pipe connections remain unknown. The most informative follow-up is private review of a stratified sample of matched and unmatched declarations with the site's documentation and naming pack.

## Initial design suggestions

The initial six [design proposals](sector-seed-proposals/) are uninstalled JSON drafts using ONT-001's equipment, property and unit fields. Their descriptions are original research wording. They introduce no required equipment rules. The separate [context proposals](sector-seed-proposals/context-proposals.json) hold example entities, state words and directional relation triples for review outside the ontology loader. An operator can extend a sector, combine sectors, leave a point unclassified or retain an upstream identity alongside a local one. A future import of upstream terms needs a pinned artifact, its notices and per-entry provenance under the decisions below.

## Publisher licence evidence

Decision scope is **adaptation and redistribution in a commercial, merged seed**. “Yes” applies to the identified artifact and conditions. “Hold” means keep a citation and seek an applicable grant before distributing derived entries. Scope matters where an implementation, an ontology and a standards publication have different owners. None of the proposals activates an import.

| Source and artifact inspected | Seed decision and obligations | Publisher/model evidence |
|---|---|---|
| ISA-95 and MESA B2MML | **Yes for MESA's own schema content.** The MESA grant permits adaptation and redistribution for any purpose. Retain the notice and required B2MML courtesy credit. **Reference only for ISA-95 publication text and tables.** Preserve separately licensed imports. | [B2MML schemas and scope](https://github.com/MESAInternational/B2MML-BatchML/tree/master/Schema) · [MESA grant and exact credit](https://raw.githubusercontent.com/MESAInternational/B2MML-BatchML/master/LICENSE) |
| ISA-88 and MESA BatchML | **Yes for BatchML-authored XSD content** under its embedded permission; use the BatchML-specific courtesy credit and retain the notice. **Reference only for ISA-88 publication material.** A general recipe is reusable process knowledge; a batch production record concerns an execution. | [BatchML general recipe and licence](https://github.com/MESAInternational/B2MML-BatchML/blob/master/Schema/BatchML-GeneralRecipe.xsd) · [Production record](https://github.com/MESAInternational/B2MML-BatchML/blob/master/Schema/BatchML-BatchProductionRecord.xsd) |
| PackML | **Yes for OPC Foundation's PackML XML declarations** under OPC Foundation MIT License 1.00, with 2005–2020 copyright and full permission/warranty notice. **Hold** OMAC/ISA diagrams, implementation guides and transition tables outside that grant. State and mode need independent bindings. | [Licensed PackML NodeSet](https://github.com/OPCFoundation/UA-Nodeset/blob/latest/PackML/Opc.Ua.PackML.NodeSet2.xml) · [Companion model](https://reference.opcfoundation.org/PackML/) |
| OPC UA Pumps 1.0.0 and Machinery 1.04.2 | **Yes**, for the declarations in these two XML files. Keep each file's own full MIT notice. Model-declared pump variables and equipment life support draft hints; a declaration does not prove a site implements an optional variable. Check other companion models individually. | [Pumps](https://github.com/OPCFoundation/UA-Nodeset/blob/ed0b821f6a6f1f0c440c442ed95a9146ae8b7f8d/Pumps/Opc.Ua.Pumps.NodeSet2.xml) · [Machinery](https://github.com/OPCFoundation/UA-Nodeset/blob/ed0b821f6a6f1f0c440c442ed95a9146ae8b7f8d/Machinery/Opc.Ua.Machinery.NodeSet2.xml) |
| Asset Administration Shell / IDTA | **Yes for IDTA-01001 v3.2 Part 1**, CC BY 4.0. Credit IDTA, identify version and changes, retain notices and link the licence. **Yes for IDTA-authored template terms under the repository CC BY 4.0. Hold externally owned vocabulary** for separate review. This matters for ECLASS and IEC CDD references in particular. | [Metamodel and licence](https://industrialdigitaltwin.io/aas-specifications/IDTA-01001/v3.2/index.html) · [Template register](https://industrialdigitaltwin.org/en/content-hub/submodels) |
| IEC 61850 | **Hold** IEC logical-node/data-object catalogues, NSD and SCL-derived dictionaries for this seed. IEC distinguishes downloadable code components, including full/light namespace files, from the standard; usage remains subject to the component licence. No general grant for redistributing a transformed catalogue was established here. | [IEC code components](https://iec61850.dvl.iec.ch/61850-resources/61850-code-components/) · [TC 57 handling of code components](https://assets.iec.ch/public/tc57/Handling%20of%20Code%20Components%202025-11-27.pdf) |
| IEC CIM (61970/61968 model family) | **Yes for the published ENTSO-E CGMES RDFS under Apache-2.0. Hold the normative IEC UML and catalogues.** UCAIug describes IEC ownership and liaison access for software development. An open implementation or publicly readable profile requires a separate artifact-specific redistribution decision. | [UCAIug model guide and third-party IP statement](https://cim-mg.ucaiug.io/latest/) · [IEC copyright](https://webstore.iec.ch/en/copyright) |
| SunSpec model definitions | **Yes for alliance-authored JSON/SMDX model data**, Apache-2.0. Supply the licence, retain copyright and any applicable NOTICE, mark changed files. Preserve per-point scale factors when interpreting readings. No certification or trademark endorsement follows. | [Three-phase inverter model](https://github.com/sunspec/models/blob/master/json/model_103.json) · [Repository licence](https://github.com/sunspec/models/blob/master/LICENSE) |
| OpenADR 3 | **Yes for the Apache-2.0 OpenADR YAML and Alliance enumerations. Hold separately published prose.** The Alliance describes the specifications as licence-free and copyrighted, with download terms. The YAML embeds its own licence as detailed above. | [Alliance distribution terms](https://www.openadr.org/specification) · [Program, event, resource and report examples](https://www.openadr.org/assets/Cactus_OpenADR_Alliance_Report_final_EN.pdf) |
| OCPP 2.0.1 | **Hold** copied message/schema enumerations and prose in the merged seed. OCA supplies the specification and schemas for implementation. The Edition 4 appendix publication specifies CC BY-ND 4.0. Third-party library licences and certification-document terms do not settle the schema question. | [OCA versions and scope](https://openchargealliance.org/protocols/open-charge-point-protocol/) · [Official download](https://openchargealliance.org/download-ocpp/) |
| GS1 EPCIS / CBV 2.x | **Hold** the two published Turtle vocabularies for merged seed use. Each names its publisher; neither inspected ontology identifies a general adaptation licence. GS1's IP policy specifies implementation-related purposes. Keep official identifiers as references and obtain confirmation before redistributing copied term sets. | [EPCIS RDF](https://ref.gs1.org/standards/epcis/epcis-ontology.ttl) · [CBV RDF](https://ref.gs1.org/standards/epcis/cbv-ontology.ttl) · [IP policy](https://www.gs1.org/docs/ip/GS1_Intellectual_Property_Policy.pdf) |
| UN/CEFACT Web Vocabulary | **Yes** for UN/CEFACT-authored Buy-Ship-Pay terms covered by the publisher's CC BY 4.0 statement. Credit UN/CEFACT, retain notices, link the licence and identify changes. The portal explicitly treats LOCODE separately. Check external code-list rights individually. | [Vocabulary, subject coverage and licence](https://vocab.unece.org/docs/) |
| ETSI SAREF4WATR v2.1.1 | **Yes** for ETSI-authored RDF under the graph's linked software licence, BSD-3-Clause by default. Retain copyright, conditions, disclaimer and non-endorsement terms. The portal separately identifies specification prose under ETSI IPR policy. Check imported ontologies independently. | [Water vocabulary](https://saref.etsi.org/saref4watr/v2.1.1/) · [Turtle rights metadata](https://saref.etsi.org/saref4watr/v2.1.1/saref4watr.ttl) · [ETSI software terms](https://forge.etsi.org/etsi-software-license) |
| OGC WaterML 2.0, Part 1 Timeseries 2.0.1 | **Conditional yes** for OGC-owned material under the agreement in 10-126r4. Retain copyright, obtain recipient agreement and mark changes as unapproved by OGC. Until that distribution condition is met, keep it reference-only. Imported GML, O&M and ISO materials need their own scope check. | [Part 1 and licence agreement](https://docs.ogc.org/is/10-126r4/10-126r4.pdf) · [Schema, version and imports](https://schemas.opengis.net/waterml/2.0/waterml2.xsd) |
| DEXPI Specification 2.0.1 | **Yes** for DEXPI-authored equipment, hierarchies and declared compositions under CC BY 4.0. Credit DEXPI, retain notices, identify the mapped version and changes. External RDL references carry no downstream grant. | [Specification and rights](https://dexpi.org/specification/2.0.1/html/index.html) |
| ISO 15926 and PCA reference data | **Reference only** for ISO material. **No merged adaptation under PCA's default CC BY-ND 4.0**. A different resource-specific grant or written permission could change the PCA decision. The seed branch also excludes CFIHOS and treats ISO 14224 and IEC 81346 as references only. | [ISO copyright](https://www.iso.org/copyright.html) · [PCA terms](https://posccaesar.org/terms/) · [Prior seed review](https://github.com/joe07leovin/Kyubi/blob/b0f0265a/docs/designs/seed-ontology.md) |
| Brick | **Yes** for Brick Consortium-authored ontology material under BSD-3-Clause. Retain copyright, conditions and disclaimer, observe non-endorsement and review imported namespaces separately. Distinguish equipment, location, point and service relationships. | [Brick relationships](https://docs.brickschema.org/brick/relationships.html) · [Brick licence](https://github.com/BrickSchema/Brick/blob/master/LICENSE) |
| Project Haystack | **Yes, conditional on AFL-3.0 compliance** for haystack-defs. Preserve attribution and notices, mark modifications, meet source-availability and recipient-assent conditions and respect reserved names. Review external libraries separately. | [Definition model](https://project-haystack.org/doc/docHaystack/Defs) · [Defs licence](https://github.com/Project-Haystack/haystack-defs/blob/master/LICENSE) |

QUDT 3.5.4 units and quantity kinds already carry CC BY 4.0 attribution in the seed; the approved Wikidata structured labels and aliases are CC0. Neither resolves the meaning of an unlabelled plant value. [Pinned seed notices](https://github.com/joe07leovin/Kyubi/blob/b0f0265a/ontology/NOTICE)
