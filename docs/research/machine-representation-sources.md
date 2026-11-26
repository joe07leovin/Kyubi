# Machine faceplates and symbol sources

Source review for 15c, 2026-11-26. A kind's representation identifies the symbol, orders its members, and selects a widget from each member's meaning and data type. The site supplies alarm priority and write permissions. A symbol or faceplate can never grant permission to operate a machine.

## Candidate artwork

| Asset | File-level rights and provenance | Pack decision |
| --- | --- | --- |
| [Pump.svg, revision 652059960](https://commons.wikimedia.org/w/index.php?title=File:Pump.svg&oldid=652059960) | Snipre identifies the artwork as their own and dedicates it to the public domain. | Eligible as a generic pump symbol. Record the file revision, author, dedication and digest of the selected bytes when importing. |
| [Valve.svg, revision 472598708](https://commons.wikimedia.org/w/index.php?title=File:Valve.svg&oldid=472598708) | Snipre identifies the artwork as their own and dedicates it to the public domain. | Eligible as a generic valve symbol on the same terms. |
| [Centrifugal pump, ISO 10628-2](https://commons.wikimedia.org/wiki/File:Pump,_centrifugal_type_(ISO_10628-2).svg) | ChemSim dedicates the submitted SVG to the public domain. The description identifies the depicted symbol as a specific ISO registration. | Hold the artwork under the owner's exclusion of standard drawings. Use the standard identifier as a reference. |

These decisions cover the individual files. Additional artwork needs its own source and rights record. This research commit contains no artwork.

## Standards references

| Reference | Use in representation data |
| --- | --- |
| [ISA-5.1](https://www.isa.org/standards-and-publications/isa-standards/isa-standards-committees/isa5-1) and [ISO 10628-2](https://www.iso.org/standard/51841.html) | Reference identifiers for instrumentation and process symbols. Keep drawings and symbol tables out of the distributed pack. |
| [IEC 60617](https://webstore.iec.ch/en/publication/2723) | Reference identifier for electrotechnical diagrams. The subscription database is outside the pack's copying scope. |
| [ISA-101](https://www.isa.org/standards-and-publications/isa-standards/isa-101-standards) | Reference for HMI design practice. Faceplate ordering and component templates are Kyubi-authored decisions. |
| [ISA-18.2](https://www.isa.org/standards-and-publications/isa-standards/isa-18-series-of-standards) | Reference for alarm management. An alarm indicator reads the site's assigned priority. No priority table is imported. |

## Selection at a site

An approved site representation takes precedence over its pack default. A subtype can inherit its parent's representation. A kind with no applicable representation shows its confirmed members as a generic list. The fallback also applies when the selected symbol is on licence hold. A generation preview should identify the resolved representation and the ontology revision so the reviewer sees what will be published.
