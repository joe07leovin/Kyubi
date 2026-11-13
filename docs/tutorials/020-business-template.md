# Read business records without losing unfamiliar fields

Think of a translator who keeps the original letter beside the translation.
Known fields gain neutral names; unfamiliar or changed fields remain in the
original record with a proposal to review. Nothing silently renames a field,
converts a value, picks a winning system or grants write access.

From the repository root, with the pinned Rust build tools and Python 3.13 in its
standard per-user location (use your installed Python 3.11+ executable if different):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case template-business
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-business
```

The rehearsal creates its own temporary record file, starts the loopback
simulator, reviews and installs its executable, and starts Kyubi's existing
authenticated local ingress. It runs the named mismatch checks, collects a
snapshot, restarts and collects it again. The repeat has the same sealed record;
it does not add another copy. It then edits the source file while the simulator
is still running:

1. `caption` becomes `new_caption`. Expect `Proposal /caption: Missing` and
   `Proposal /new_caption: Unmapped`, both saying the mapping is unchanged.
2. `field_from_source` is added. Expect
   `Proposal /field_from_source: Unmapped; raw field retained`.
3. Both new records and the original remain sealed. Expect
   `Durably acknowledged: 1` after each changed snapshot, then
   `PASS template-business/short` and `PASS template-business/deep`.

The checks also cover removed/empty/required fields, changed type/date/number/unit
format, exact reformatted IDs, conflicting labels from two systems, layout
changes and recovery of an ambiguous delivery. Names and formats belong to
`connectors/template-business/mapping.json`; the business kind and ID selector
are in its `settings.json`. These files are examples, never a default catalogue.

To inspect the simulator separately, use an unused local port and an owned file:

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/template-business/record.json $record
.\target\debug\template-business.exe --simulate 127.0.0.1:18945 $record
```

It prints `READY http://127.0.0.1:18945/`. In a second PowerShell window:

```powershell
Invoke-RestMethod http://127.0.0.1:18945/records
```

You see `asset_code`, `caption`, `updated`, `amount` and `unit_code`. Editing
that temporary file changes the next GET; the simulator accepts no writes.
Stop it with Ctrl+C when finished. This separate inspection does not seal data.

If a source is unavailable, collection fails before advancing the checkpoint.
If delivery is uncertain, the existing outbox keeps its exact request; reconcile
and resume with the same ID/content. A malformed source ID refuses the page,
never invents an ID. Mismatched fields refuse only their derived values, while
retaining their raw record. A failed rehearsal prints its evidence directory;
successful rehearsals remove only their own temporary state. These are snapshots,
not proof of complete source history or production-system qualification.
