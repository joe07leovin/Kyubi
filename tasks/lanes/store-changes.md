# Lane: store-changes - store only what changes, and compress (edit on the laptop, build on the Mac mini)

Owner 2026-11-25.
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
- Edit only in C:\Users\User\Documents\ChatGPT\kyubi-seed (after the seed-ontology branch is pushed). Builds and
  tests run on the Mac mini: `powershell -ExecutionPolicy Bypass -File mini-check.ps1`. Never build on the laptop.
- The log's guarantees are not weakened: ADR 0003 (WAL format) gets an "as built" note for compression and folding.
- No tool or vendor names in branches or commits.

## Proof (paste to the architect)
What changed, the tests (each fails on the old code), sizes per reading before and after on the 1M soak, and the mini
check passed with its crate count. Push: `git push origin main-work/store-changes`.
