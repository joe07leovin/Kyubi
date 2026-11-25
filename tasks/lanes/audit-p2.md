# Lane: audit-p2 — the remaining P2/P3 items of the system audit (edit on the laptop, build on the Mac mini)

Source: docs/reviews/system-audit-2026-11-23.md (read each item's full text there first).
Not yours: N01–N06, N08, N09 (done or with the core lane). N11 is open (the restart work was not N11).

## Items, in this order, one branch each: main-work/audit-n<NN>
| Item | What |
|---|---|
| N07 | Helm health probes test inspectability instead of runtime health |
| N13 | Update health probe can time out because its output pipe is full |
| N14 | Update fetch has byte caps but no end-to-end time budget |
| N15 | The affected gate misses changes to inputs outside crate directories |
| N10 | Prepared views keyed by an incomplete identity; reread the whole file |
| N11 | Document scan budgets are per file, not per scan or persisted collection |
| N12 | A top-K document query copies and sorts the whole candidate set |
| N16 | The screen role owns continuous document and learning computation |
| N17 | Configurable policy and declared metadata are still bypassed in places |
| N19 | A branch classifies list settings by English help text |
| N18 | SQL capabilities compile even when required operations are unsupported |

## NEXT after N07 (owner 2026-11-25, before N13): store only what changes, and compress
Measured on the plant run (Mac mini, 6 h): 670,558 readings delivered, only 3,329 distinct (point, value); the
plant's broker resends unchanged values ~39/s and every one is sealed (~400 B per reading, log 264 MB, Postgres 1 GB).
That is ~5.6 GB/day for a small plant. Fix whole, branch main-work/store-changes:
1. Report by exception at sealing: a reading is sealed only when it differs from the point's last sealed value beyond
   its deadband (absolute and/or percent, per point, unit-aware; settings with a pack default; 0 = every change), or
   its quality or status changed, or the heartbeat interval passed (a setting) so silence never looks like a dead
   sensor. Folded repeats are counted: the next sealed record carries "unchanged ×N since t", so the tamper-evident log
   still accounts for every message received. Never folds across a gap, a restart or a quality change.
2. Compression: sealed segments compressed (zstd, level a setting) BEFORE at-rest encryption; reads and verify are
   unchanged for callers; old uncompressed segments still read. Measure the size per reading before and after.
3. Outputs follow: history rows only for sealed changes; current tables as today.
4. Tests: a deadband and heartbeat property test; restart and gap never fold; verify still proves the count; a 1M
   repeat soak (sizes before/after in the proof); old logs read. All three platforms.

## Rules (rules.md applies in full)
- Find the cause; fix it whole. No retry, no longer timeout, no "flaky". A test that fails once is a fault.
- No hardcoded lists or limits: settings or pack data. No new coupling: read the architecture test before adding a dependency.
- Every fix proves load, failure and hostile input with tests (rules 14). "Assumed" is not done.
- Windows, Linux and macOS: no platform-only code without the other two.
- Edit on the laptop in C:\Users\User\Documents\ChatGPT\kyubi-audit only. Builds and tests run on the Mac mini, never on the laptop (16 GB): `powershell -ExecutionPolicy Bypass -File mini-check.ps1` pushes the branch there and runs the check.
- No tool or vendor names in branches, commits or files.

## Proof per item (paste to the architect)
1. What it was, with the file and line.
2. The fix in plain words.
3. The tests added, and that each fails on the old code.
4. `powershell -ExecutionPolicy Bypass -File mini-check.ps1` passed on the mini (affected check, base origin/main), with the crate count.
Push: `git push origin main-work/audit-n<NN>` (GitHub). The architect reviews and merges.

## After the audit items: port wanted work from old branches (docs/reviews/stale-branches.md on main-work/stale-branches)
Port the idea and its tests onto today's main; never merge the old branch. One branch each: main-work/port-<name>.
| Old branch | What to bring |
|---|---|
| ask-local | Local Ask model benchmark (examples, held-out set, measured scores) and its Ask HTTP changes. It breaks today's main: a new process-wide static (`STARTED` in kyubi-ask) the architecture test forbids, plus a build error. Pass the state in from the composition root instead |
| iec104-audit-fix | An unknown ASDU carries its CASDU and IOAs; loss is reported when an unknown type hits a selected point (main drops it silently, kyubi-iec104/src/package.rs) |
| finding-devices | Finding devices on the plant network, behind the Sources "Scan" button: generic over adapters, bounded, read-only, refusing public ranges unless allowed |
| finding-files | Finding named files and missing-information proposals (policy and word lists as pack data) |
| schema-formula-link | Formula groups (members_where), refusing a ratio averaged over members, record inputs filtered by field (OTIF per customer), schema computed fields, explain and replay (known-holes 15b) |
| rule-history-ui | Rules › History: why a version is as it is, compare any two, go back with approval; screenshots in the v27 style |

## Then: a Parquet output (owner 2026-11-25), branch main-work/parquet-output
Found on the plant run: there is no Parquet output, and `kyubi export-parquet` writes the site's at-rest encrypted
envelope ("KYUB…", not "PAR1"), so no Parquet reader can open it.
- An output package like native-postgres: rolling Parquet files (per time window and size, both settings) to a
  folder, and S3-compatible storage behind the same contract; written atomically (temp, then rename); never a
  half file visible; resumes from its bookmark; each file listed in a manifest with its digest.
- Its `[target]` card and default edge schema join the output-mapping contract (columns from the mapping lines).
- Plain Parquet leaves Kyubi's at-rest encryption: a signed set-up choice, shown as such, the same as any database
  output. `export-parquet` either writes real Parquet under the same explicit choice or says clearly that its file is
  a Kyubi envelope and how to open it.
- Tests: pyarrow/DuckDB read the files back (rows equal what was sealed), crash mid-file leaves nothing half-written,
  hostile settings bounded, all three platforms.
