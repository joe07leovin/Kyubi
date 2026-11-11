# Tennessee Eastman — Rieth: exact source column names

Answer key: **DRAFT — OT review required**. Only 3 cells are labelled; the other
49 tags and all other fields are unlabelled, not scored as if their meanings were known.
Dataset: [Rieth et al., Harvard Dataverse](https://doi.org/10.7910/DVN/6C3JR1).
File: `TEP_FaultFree_Training.RData`, 24,678,017 bytes.
Owner-reported source SHA-256:
`12d1055b852763fac09ef36bd7c9612a800c8bf7b6f75f344d12119206f9e940`.
The owner downloaded the file; the reviewer read its data-frame `names` attribute.
This provenance and header were supplied in tasks/012-context-measure.md on 2026-11-11;
the builder did not independently download or hash the RData (API access returns 403).

Selection: original columns 4–55, in order: `xmeas_1` through `xmeas_41`, then
`xmv_1` through `xmv_11`, consecutive, lower case, underscore. The administrative
columns faultNumber, simulationRun and sample are excluded. No values, units,
paths, source data frame or RData file are included.

Terms: owner-verified at the Dataverse page on **2026-11-11**. The work is dedicated
to the public domain: copy, modify and distribute for any lawful purpose without
permission. No warranty and no implied endorsement by Pacific Science & Engineering
Group. LICENSE records these owner-verified terms; no independent licence lookup is claimed.

DRAFT meanings: [Ye, Cao, Yuan & Song (2016), Table 2, proceedings p.122](https://skoge.folk.ntnu.no/prost/proceedings/dycops-cab-2016/proceedings/media/papers/0080.pdf):
XMEAS(7) is reactor pressure, XMEAS(8) reactor level and XMEAS(9) reactor temperature.
The numeric indices are cross-referenced to the supplied source headers; only their
quantity concepts are labelled (pressure, inventory level, thermal quantity).
This interpretation is DRAFT across process variants. No unit or machine label is
inferred, no answer comes from a Kyubi pack, and no unsupported meanings are assigned
to the remaining columns. Opaque labels are deliberately preserved to measure unsure.
