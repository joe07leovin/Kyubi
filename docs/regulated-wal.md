# WAL validation for regulated deployments

Kyubi uses GAMP 5 as risk-based validation guidance. Assess the intended use and
applicable FDA predicate rules before determining Part 11 scope. For EU GMP,
assess Annex 11 for the full computerised system. The WAL supplies evidence for
system validation and the deploying organisation qualifies its environment and
validates the intended workflow.

| Control | Current evidence | Release acceptance |
|---|---|---|
| Durable original records | The writer seals and syncs batches before acknowledgement. Crash and import tests exercise interrupted commits, durable receipts, and repeat delivery. | Interrupt collection during a batch and rollover. Reopen and reconcile every acknowledged sequence and hash. Qualify actual power loss and the intended storage stack separately. |
| Integrity and provenance | Per-log hash chains and stable record references support verification. Import rejects forks. Command audit tests cover requests, approvals, refusals, and failed approval flushes. | Detect modification, truncation, and whole-log replacement against a checkpoint in independent custody. Keep the prior evidence and append corrections with actor, reason, time, and original record reference. |
| Audit review and copies | The CLI can verify the chain and the TUI can inspect records. The Parquet projection is planned. | Export complete machine-readable and human-readable copies for the intended record classes. Reconcile counts, gaps, quality, revisions, audit links, and source references against the sealed range. Review audit events using the intended reviewer role. |
| Retention and recovery | The WAL can reopen and verify its chain. Verified archive custody and managed retention are future work. | Restore a backup on a clean installation, verify its expected head and historical readability, and reconcile any missing tail. Prove retention, access, and restore under the site's approved policy before enabling retirement. |
| Access, signatures, and confidentiality | Command approvals are separately audited in the simulator workflow. Site-scoped identity, regulatory electronic signatures, and encryption verification are pending. | Verify unique authenticated actors, role separation, and access revocation. Where electronic signatures apply, test signature identity, date, meaning, and permanent linkage to the signed record. Verify volume and backup encryption and key recovery in the target environment. |

For each release, record the build and package digest, intended use, risks,
requirements, test versions, platform and storage configuration, results,
deviations, and reviewer disposition. Include a clean install and upgrade of an
existing disposable workspace, comparing WAL identity and head before and after.
Keep this evidence with the release and make it available for site qualification.

References

- [WAL storage format](adr/0003-wal-storage-format.md)
- [Edge seals and cloud stores](adr/0004-edge-seals-cloud-stores.md)
- [Native Windows storage](adr/0021-native-windows-storage.md)
- [ISPE GAMP 5 Guide, Second Edition](https://ispe.org/publications/guidance-documents/gamp-5-guide-2nd-edition)
- [21 CFR Part 11](https://www.ecfr.gov/current/title-21/chapter-I/subchapter-A/part-11)
- [FDA Part 11 scope guidance](https://www.fda.gov/regulatory-information/search-fda-guidance-documents/part-11-electronic-records-electronic-signatures-scope-and-application)
- [EU GMP Annex 11](https://health.ec.europa.eu/medicinal-products/eudralex/eudralex-volume-4_en)
