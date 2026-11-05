# Local runtime settings

Open `kyubi open`, select **F1 Configure**, then **Ctrl+G settings**.
Use Up/Down to select a field, Enter to enter a positive replacement, and
Enter again to review the exact before/after values. **Ctrl+S** stores only
that reviewed field against the displayed revision. Esc cancels entry or review;
Esc from the field list returns to Configure. Saving displays progress and
settles before leaving. R reloads after validation or stale-edit errors.
No raw JSON is required. Names ending in `_ms` use milliseconds, `_bytes` use
bytes; other units are explicit in the name or are item counts.

The same application action is available for scripting:

```text
kyubi settings show
kyubi settings set ui.freshness_ms 750 --expect <revision> --by <actor>
kyubi settings history --limit 20
```

The store is `settings.db` in the selected workspace state directory, including
an explicit `--state` override. It contains bounded, immutable numeric policy
revisions with actor, time, parent and digest. It contains no credentials.
Concurrent changes from the same revision cannot silently overwrite each other.
An explicit database capacity bounds retained history; exhaustion rejects the
new change and preserves prior revisions. Do not delete history to make room.

`config/runtime-defaults.toml` seeds a genuinely new database once. Editing the
seed does not overwrite an existing database. Existing invalid, empty, corrupt,
unavailable or unsupported stores fail visibly; they never fall back to TOML.
Older offline readers and explicit library constructors without a store retain
bundled compatibility defaults. Normal collector and TUI startup create/read
the selected store and inject one validated snapshot into their owners.

## When changes take effect

- `runtime.*`: restart the collector. The running collector retains its captured
  values and refuses live activation of a changed runtime policy. Runtime policy
  identity participates in the existing configuration fingerprint and activation
  WAL evidence. A stored revision is not proof of activation.
- `ui.*`: reopen the terminal. CLI status reads the current freshness policy;
  an already open TUI keeps its captured policy until reopened.
- `security.*`: applies to the next preparation/review. Policy changes invalidate
  an earlier certificate preparation review; existing identities are untouched.
- `repository.*`: applies to the saving transaction and subsequent updates.
  A limit below already retained pages is rejected.

Budgets have fixed safety ceilings, including a one-second maximum event poll
wait so a numeric setting cannot make terminal input unresponsive. Validation
rejects zero, unknown fields, overflow and values above the declared ceilings.

## Compatibility and limits

Connection declarations and mapping bundles retain their existing authority and
formats. Theme assets still own branding/colours; protocol constants, fixed
format bounds and structural layout dimensions remain in their owning code.
This is a numeric policy migration, not a migration of connection configuration,
a persistent business query index, or a completed generic connection wizard.
SQLite must live on storage supporting its transactional locking and durability;
network share/power-loss qualification remains deployment work.

Verification covers disposable repository CAS/corruption/capacity fixtures,
keyboard/render states at 80x24 and 160x50, real native backend save/reopen/stale
workers, and runtime activation rejection. The actual native Windows `kyubi open` path was also rehearsed through a PTY:
Ctrl+G loaded, Enter entered a replacement, Enter reviewed it, Ctrl+S saved,
Esc/q exited normally, and reopening displayed the same stored revision/value.
CLI independently verified retained values, history and stale rejection without
changing the connection file. No user demo state was used.
Hardware/power-loss/macOS/ARM qualification remains separate.

Scoped gates passed: pinned native fmt check; Clippy with warnings denied for
core/config/TUI/bin; repository and TUI suites; focused operations, reload,
workspace UI/revision, inspection, alarms, runtime, business and CLI tests;
12 dependency-architecture checks. The Linux amd64 Configuration Docker suite
passed fmt, Clippy and config/TUI tests as an unprivileged user. No ignored or
full-workspace tests were run. Native PTY rehearsal found and fixed a main-loop
polling bug; a regression proves completion without active discovery and while
another tab is selected.
