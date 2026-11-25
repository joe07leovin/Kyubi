# Open items — one list, in build order

Status: ✅ done · 🔄 being built · ⏳ next · 🅿 parked. Detail for each item (what, why, decisions,
proof) is in [holes-detail.md](holes-detail.md); this page stays short. Updated 2026-11-25.

## 1. Pilot blockers (the first live test)
| # | Item | Status |
|---|---|---|
| 1 | Installer: first-run code on the last page, wizard opens directly, service owns its set-up file | 🔄 |
| 2 | Installer ships the data packs (schemas, ontology, naming, templates) | 🔄 |
| 3 | Ask set-up at install (Claude key, local model or off); upload in Ask | 🔄 |
| 4 | Reviewer walks the whole checklist before the owner gets a build | ⏳ each build |
| 5 | Write path end to end: limits, two-person approval, expiry, exactly once, written/reached | 🔄 |
| 6 | UX polish: one icon set, no numbers on icons, motion, bundled fonts, depth (3 levels) | 🔄 |

## 2. Structure (no more rewrites)
| # | Item | Status |
|---|---|---|
| 7 | R1 engine split + engine bus (pools, budgets, shutdown order, soak test) | 🔄 |
| 8 | R2 + R5 safe-save, one bookmark store, ~20 hard-coded limits into settings, arch test | 🔄 |
| 9 | R3 one shared package runtime | ⏳ after R1 |
| 10 | R6 one command tree | ⏳ after R3 |

## 3. Context (the core scope)
| # | Item | Status |
|---|---|---|
| 11 | Context engine as the ontology hub on the bus; one "submit evidence" contract | ⏳ after R1 |
| 12 | Document engine: store + vector index, DEXPI, manuals, notes, P&IDs, annotations, filing | 🔄 merge pending |
| 13 | Maths engine rows 4–5: AR poles, conservation | ⏳ |
| 14 | Learning engine (normal range, curves, weights and biases) + Learning/Teach tabs | 🔄 merge pending |
| 15 | Formula engine: any KPI as a data formula (OEE, OTIF… as packs) | 🔄 built, review pending |
| 15b | Schema-formula link (owner 2026-11-22): schema computed fields pointing at formula results (per work unit / work centre / site); formula roll-up rules (from parts, never averaging percentages; by model groups; OTIF by order attributes); groups as a model feature; formula design screen (live values, why-breakdown, replay) | todo |
| 15c | FUXA as the free greenfield SCADA pack (generator export + starter stack), Ignition for paying sites; generator under Model > Exports, approve-first publishing (owner 2026-11-22) | todo |
| 15d | User-facing files in strict YAML (owner 2026-11-22): rules, schemas, formulas, grammars, packs as shown in Git and the SDK; one strict YAML subset (no anchors/aliases/tags); internal settings may stay TOML | todo |
| 16 | Corrections reaching outputs; group confirm | ✅ |
| 17 | Ask the data in plain words (SQL over read sides) | 🔄 built (main-work/ask-the-data), review pending |
| 17b | Syntax engine: naming grammars as packs (ISA-5.1 first), FSM parser, infer from examples AND from standard documents, check/build/suggest; autocomplete (trie read side) in Ask, Rules and Set-up first, then all text fields; live diagnostics like an editor (red: invalid or not in the model, with "did you mean" quick fixes from the trie; amber: valid but not existing yet, kept only as a placeholder that waits and wakes when it appears; blue: units/style), the same checker for typed and Ask-drafted rules; ISA-88 switched on by batch evidence | ⏳ after R1, with item 11 |

## 4. Run safely and comply
| # | Item | Status |
|---|---|---|
| 18 | Health guard (memory, CPU, disk, lag; shed load; fail over) + warm standby | ⏳ after R1 |
| 18b | sealed-link `tls_forgery_cross_site_revocation_and_oversized_body_are_refused` hung past 60 s once, in a full workspace run on the Windows laptop. **Not reproduced, evidence needed**: none in 45 × 3 runs of the test and 6 × 2 runs of the whole test binary under CPU load, and 3 watched full runs (2026-11-25). Ruled out: a child process (the test is in-process), a failed assertion (fails in 4 s), a held connection (the server ends one after 5 s). If it comes back: a dump of the hung process (procdump on Windows, `sample` on the Mac mini) and the "has been running" lines. No timeout or retry as a fix | 🅿 evidence needed |
| 19 | Security & compliance: SBOM, dependency audit, fuzzing, sandboxed parsers, malware hook, GDPR crypto-shredding, Part 11 signature meaning | ⏳ |
| 20 | Release signing key; code-signing certificate | owner |
| 21 | Linux build for testers (cloud session) | 🅿 after the dry test |

## 5. Out and later
| # | Item | Status |
|---|---|---|
| 22 | Generator engine: docs, diagrams, SCADA exports and import | ⏳ |
| 23 | More write adapters (Modbus, openMAINT work orders) | ⏳ with item 5 |
| 24 | Real-system tests: Ignition (Mac mini), Tulip (needs account), MySQL/SQL Server | ⏳ |
| 25 | Kyubi OS desktop shell; LoRA for the small Ask model | 🅿 after the pilot |
| 25b | Plugin SDK (owner 2026-11-22: "must"): one SDK for every plugin kind (adapters in/out/write, actions, visualisers, formula/grammar/model/learning/generator packs, document readers, Ask providers, scanners, later engines): `kyubi new <kind>` templates, docs, a contract test suite per kind, signing, sandbox limits; package feed/marketplace after. Ship a small core set; the rest installs from the feed | ⏳ after the pilot |
| 26 | Licensing: signed offline licence file (per site/box; tiers; tag and adapter limits; premium adapters and packs as entitlements; yearly expiry, grace, never stops reading); Nexo/marketplace billing | ⏳ after the pilot |
