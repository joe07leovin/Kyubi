# Can one Kyubi model describe six sectors?

**Yes for a common observation; only partly for the work around it.** In each sector a point can identify its source, the equipment or place observed, what was measured, its unit, time, quality and evidence. A site can add names through packs. A batch execution, a grid connection, a consignment changing custody and an air handler serving a zone also need identities and relationships of their own. Flattening those facts into equipment classes or signal labels would lose who participated, in what role, and when the assertion was true.

The comparison uses [main ONT-001 v0.1](https://github.com/joe07leovin/Kyubi/blob/4dfd802b/ontology/ont-001.json) and [seed branch ONT-001 v0.2](https://github.com/joe07leovin/Kyubi/blob/b0f0265a/ontology/ont-001.json). Main has 12 equipment classes, 17 signal properties and 39 units. The seed has 147, 74 and 56. It adds considerable process equipment and pump instrumentation. Its one parent per term, unit-to-measure hints and draft component rules have different meanings from instance topology, state transitions and business events. Kyubi already has separate context schema, formula and business-record mechanisms. A sector pack can build on those without treating a proposed relationship as a confirmed site fact. [Inheritance](../adr/0017-ontology-inheritance.md) · [Context levels and roles](../../context/schema/isa95-isa88.toml) · [State formula example](../../config/formulas/pump.toml) · [Business model requirements and implementation caveat](../business-relationships-and-documents.md)

**How to read the tables.** Each row is one modelling question. **Covered** means the named examples have corresponding terms with the stated meaning. **Partial** means at least one useful term, unit or structural hint exists, but the row loses a distinction. **Missing** means neither the required vocabulary nor the specified relationship or transition is declared in that ontology. A generic `state` point can carry a value without explaining a mode or allowable transition. A `parts` hint does not establish a flow connection. The grades assess the two ontology files, independently of whether a separate adapter can transport the bytes. These are representative use cases, never an exhaustive industrial vocabulary or a conformance score.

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

## Proposed pack data

The six [sector proposals](sector-seed-proposals/) are uninstalled JSON drafts using ONT-001's equipment, property and unit fields. Their descriptions are original research wording. They introduce no required equipment rules. The separate [context proposals](sector-seed-proposals/context-proposals.json) hold example entities, state words and directional relation triples for review outside the ontology loader. An operator can extend a sector, combine sectors, leave a point unclassified or retain an upstream identity alongside a local one. A future import of upstream terms needs a pinned artifact, its notices and per-entry provenance under the decisions below.

## Source and licence decisions

Decision scope is **adaptation and redistribution in a commercial, merged seed**. “Yes” applies to the identified artifact and conditions. “Hold” means keep a citation and seek an applicable grant before distributing derived entries. Scope matters where an implementation, an ontology and a standards publication have different owners. None of the proposals activates an import.

| Source and artifact inspected | Seed decision and obligations | Publisher/model evidence |
|---|---|---|
| ISA-95 and MESA B2MML | **Yes for MESA's own schema content.** The MESA grant permits adaptation and redistribution for any purpose. Retain the notice and required B2MML courtesy credit. **Reference only for ISA-95 publication text and tables.** Preserve separately licensed imports. | [B2MML schemas and scope](https://github.com/MESAInternational/B2MML-BatchML/tree/master/Schema) · [MESA grant and exact credit](https://raw.githubusercontent.com/MESAInternational/B2MML-BatchML/master/LICENSE) |
| ISA-88 and MESA BatchML | **Yes for BatchML-authored XSD content** under its embedded permission; use the BatchML-specific courtesy credit and retain the notice. **Reference only for ISA-88 publication material.** A general recipe is reusable process knowledge; a batch production record concerns an execution. | [BatchML general recipe and licence](https://github.com/MESAInternational/B2MML-BatchML/blob/master/Schema/BatchML-GeneralRecipe.xsd) · [Production record](https://github.com/MESAInternational/B2MML-BatchML/blob/master/Schema/BatchML-BatchProductionRecord.xsd) |
| PackML | **Yes for OPC Foundation's PackML XML declarations** under OPC Foundation MIT License 1.00, with 2005–2020 copyright and full permission/warranty notice. **Hold** OMAC/ISA diagrams, implementation guides and transition tables outside that grant. State and mode need independent bindings. | [Licensed PackML NodeSet](https://github.com/OPCFoundation/UA-Nodeset/blob/latest/PackML/Opc.Ua.PackML.NodeSet2.xml) · [Companion model](https://reference.opcfoundation.org/PackML/) |
| OPC UA Pumps 1.0.0 and Machinery 1.04.2 | **Yes**, for the declarations in these two XML files. Keep each file's own full MIT notice. Model-declared pump variables and equipment life support draft hints; a declaration does not prove a site implements an optional variable. Check other companion models individually. | [Pumps](https://github.com/OPCFoundation/UA-Nodeset/blob/ed0b821f6a6f1f0c440c442ed95a9146ae8b7f8d/Pumps/Opc.Ua.Pumps.NodeSet2.xml) · [Machinery](https://github.com/OPCFoundation/UA-Nodeset/blob/ed0b821f6a6f1f0c440c442ed95a9146ae8b7f8d/Machinery/Opc.Ua.Machinery.NodeSet2.xml) |
| Asset Administration Shell / IDTA | **Yes for IDTA-01001 v3.2 Part 1**, CC BY 4.0. Credit IDTA, identify version and changes, retain notices and link the licence. **Hold individual submodel templates and referenced external vocabularies** until their own release terms are checked. This matters for ECLASS and IEC CDD references in particular. | [Metamodel and licence](https://industrialdigitaltwin.io/aas-specifications/IDTA-01001/v3.2/index.html) · [Template register](https://industrialdigitaltwin.org/en/content-hub/submodels) |
| IEC 61850 | **Hold** IEC logical-node/data-object catalogues, NSD and SCL-derived dictionaries for this seed. IEC distinguishes downloadable code components, including full/light namespace files, from the standard; usage remains subject to the component licence. No general grant for redistributing a transformed catalogue was established here. | [IEC code components](https://iec61850.dvl.iec.ch/61850-resources/61850-code-components/) · [TC 57 handling of code components](https://assets.iec.ch/public/tc57/Handling%20of%20Code%20Components%202025-11-27.pdf) |
| IEC CIM (61970/61968 model family) | **Hold** the normative UML, profiles and copied class/property catalogues. UCAIug describes IEC ownership and liaison access for software development. An open implementation or publicly readable profile requires a separate artifact-specific redistribution decision. | [UCAIug model guide and third-party IP statement](https://cim-mg.ucaiug.io/latest/) · [IEC copyright](https://webstore.iec.ch/en/copyright) |
| SunSpec model definitions | **Yes for alliance-authored JSON/SMDX model data**, Apache-2.0. Supply the licence, retain copyright and any applicable NOTICE, mark changed files. Preserve per-point scale factors when interpreting readings. No certification or trademark endorsement follows. | [Three-phase inverter model](https://github.com/sunspec/models/blob/master/json/model_103.json) · [Repository licence](https://github.com/sunspec/models/blob/master/LICENSE) |
| OpenADR 3 | **Hold** extracted YAML enumerations and definitions. The Alliance describes the specifications as licence-free and copyrighted, with download terms. This establishes access for evaluation and implementation; a general commercial vocabulary adaptation grant was not established. | [Alliance distribution terms](https://www.openadr.org/specification) · [Program, event, resource and report examples](https://www.openadr.org/assets/Cactus_OpenADR_Alliance_Report_final_EN.pdf) |
| OCPP 2.0.1 | **Hold** copied message/schema enumerations and prose in the merged seed. OCA supplies the specification and schemas for implementation. Confirm redistribution and modification rights for the exact downloaded artifact before importing. Third-party library licences and certification-document terms do not settle the schema question. | [OCA versions and scope](https://openchargealliance.org/protocols/open-charge-point-protocol/) · [Official download](https://openchargealliance.org/download-ocpp/) |
| GS1 EPCIS / CBV 2.x | **Hold** the two published Turtle vocabularies for merged seed use. Each names its publisher; neither inspected ontology identifies a general adaptation licence. GS1's IP policy specifies implementation-related purposes. Keep official identifiers as references and obtain confirmation before redistributing copied term sets. | [EPCIS RDF](https://ref.gs1.org/standards/epcis/epcis-ontology.ttl) · [CBV RDF](https://ref.gs1.org/standards/epcis/cbv-ontology.ttl) · [IP policy](https://www.gs1.org/docs/ip/GS1_Intellectual_Property_Policy.pdf) |
| UN/CEFACT Web Vocabulary | **Yes** for UN/CEFACT-authored Buy-Ship-Pay terms covered by the publisher's CC BY 4.0 statement. Credit UN/CEFACT, retain notices, link the licence and identify changes. The portal explicitly treats LOCODE separately. Check external code-list rights individually. | [Vocabulary, subject coverage and licence](https://vocab.unece.org/docs/) |
| ETSI SAREF4WATR v2.1.1 | **Yes** for ETSI-authored RDF under the graph's linked software licence, BSD-3-Clause by default. Retain copyright, conditions, disclaimer and non-endorsement terms. The portal separately identifies specification prose under ETSI IPR policy. Check imported ontologies independently. | [Water vocabulary](https://saref.etsi.org/saref4watr/v2.1.1/) · [Turtle rights metadata](https://saref.etsi.org/saref4watr/v2.1.1/saref4watr.ttl) · [ETSI software terms](https://forge.etsi.org/etsi-software-license) |
| OGC WaterML 2.0, Part 1 Timeseries 2.0.1 | **Conditional yes** for OGC-owned material under the agreement in 10-126r4. Retain copyright, obtain recipient agreement and mark changes as unapproved by OGC. Until that distribution condition is met, keep it reference-only. Imported GML, O&M and ISO materials need their own scope check. | [Part 1 and licence agreement](https://docs.ogc.org/is/10-126r4/10-126r4.pdf) · [Schema, version and imports](https://schemas.opengis.net/waterml/2.0/waterml2.xsd) |
| DEXPI Specification 2.0.1 | **Yes** for DEXPI-authored equipment, hierarchies and declared compositions under CC BY 4.0. Credit DEXPI, retain notices, identify the mapped version and changes. External RDL references carry no downstream grant. | [Specification and rights](https://dexpi.org/specification/2.0.1/html/index.html) |
| ISO 15926 and PCA reference data | **Reference only** for ISO material. **No merged adaptation under PCA's default CC BY-ND 4.0**. A different resource-specific grant or written permission could change the PCA decision. The seed branch also excludes CFIHOS and treats ISO 14224 and IEC 81346 as references only. | [ISO copyright](https://www.iso.org/copyright.html) · [PCA terms](https://posccaesar.org/terms/) · [Prior seed review](https://github.com/joe07leovin/Kyubi/blob/b0f0265a/docs/designs/seed-ontology.md) |
| Brick | **Yes** for Brick Consortium-authored ontology material under BSD-3-Clause. Retain copyright, conditions and disclaimer, observe non-endorsement and review imported namespaces separately. Distinguish equipment, location, point and service relationships. | [Brick relationships](https://docs.brickschema.org/brick/relationships.html) · [Brick licence](https://github.com/BrickSchema/Brick/blob/master/LICENSE) |
| Project Haystack | **Yes, conditional on AFL-3.0 compliance** for haystack-defs. Preserve attribution and notices, mark modifications, meet source-availability and recipient-assent conditions and respect reserved names. Review external libraries separately. | [Definition model](https://project-haystack.org/doc/docHaystack/Defs) · [Defs licence](https://github.com/Project-Haystack/haystack-defs/blob/master/LICENSE) |

QUDT 3.5.4 units and quantity kinds already carry CC BY 4.0 attribution in the seed; the approved Wikidata structured labels and aliases are CC0. Neither resolves the meaning of an unlabelled plant value. [Pinned seed notices](https://github.com/joe07leovin/Kyubi/blob/b0f0265a/ontology/NOTICE)
