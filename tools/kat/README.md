# Known-answer values for the canonical encoding

Current development contract (task 002, 2026-11-10): adapter IDs are encoded as
length-prefixed text. The reference generator and expected vectors were updated
for this intentional format break; no old-format decoder or migration is provided.
The freeze guidance below applies after a format is released.

`kat.py` is an independent implementation of canonical encoding v1
(`docs/adr/0002-canonical-hash-encoding.md`). It computes the expected hashes
used by the known-answer tests (`crates/kyubi-wal/tests/known_answer.rs`,
`crates/kyubi-history-contract/tests/known_answer.rs` and others), so the Rust encoder is
checked against the spec rather than against its own output.

## Regenerate

```bash
python3 -I tools/kat/kat.py
```

Standard library only; Python 3.8 or later. It prints the genesis of
`pbg-salts-edge01/raw` and `pbg-salts-edge01/derived`, the `ChannelId`, one
envelope hash per record kind (raw payload, data gap, check result, tombstone),
then a raw payload with every optional field absent and a late raw payload in
`F64Be`, chained in that order. Amendment 6 adds three more, chained after
those (fixtures 7 to 9): a backfilled raw payload (late tag 2, pointing at
envelope 2's gap), a `GapRecovery` (record type 6) with outcome
`Partial`/`CutShort` and recovered values, and a `GapRecovery` with outcome
`NotRecoverable`/`NoHistory` and none. Amendment 8 adds fixture 10: a
`GapRecovery` with its dedupe summary (record type 8): `Full`, one skew duplicate,
two conflicts and the first one in full. The script also prints the storage bytes of each of those envelopes,
and one WAL frame, segment header and manifest
(`docs/adr/0003-wal-storage-format.md`). The WAL values are checked by
`crates/kyubi-wal/tests/known_answer.rs`.

## When to use it

- **Adding a fixture** (for example a new record kind or enum code): add it here
  first, written from the ADR, then add the same fixture to the crate's `known_answer.rs`
  with the printed hash.
- **A known-answer test fails:** the Rust encoding changed. Do not update the
  constant. Either the change is a bug, or it is a deliberate new encoding
  version, which needs a new domain tag and an ADR.

Never change an existing v1 fixture or its value. The values were regenerated
four times, before any real data existed (ADR 0002, amendments 1 to 4);
they are frozen from the first real data onwards.

Amendment 9 adds a separate Write-log genesis and four command audit envelopes
(request, approval, second request, refusal). `command_*` output is pinned in
`crates/kyubi-command-contract/tests/fixtures/command-v1.txt` and checked by
`crates/kyubi-command-contract/tests/command_known_answer.rs`. Existing output and fixtures 1–10 remain frozen.

Amendment 16 adds the `counted_*` lines: a `DiskLow` gap (record type 2) and an `Overflow` gap
with its count (record type 66, `DataGapCounted`), on their own chain, checked by
`crates/kyubi-core/tests/source_known_answer.rs`.

## Parquet archive hashes

`archive_kat.py` is an independent implementation of the Parquet archive's own hashes
(`docs/designs/parquet-archive-clr.md`): a data row's `row_sha`, the ledger digest chained over
`_ledger` rows, and a chapter's link. `crates/native-parquet/src/tests/kat.rs` checks the Rust
values against what it prints; the archive's offline check (`crates/native-parquet/tests/
readback.py`) computes the same three. Run `python3 -I tools/kat/archive_kat.py`.
