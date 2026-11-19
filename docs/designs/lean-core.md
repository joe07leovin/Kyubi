# Lean core: a small base and optional roles

Status: design, owner 2026-11-19 ("lean is important, it saves time"). Lane brief:
tasks/lanes/lean-core.md. Sits with the layer stack in clr-core.md and the protocol layer
brief (tasks/lanes/protocol-layer.md).

## In one line

Kyubi is a phone with apps: the base is always there; roles are apps installed only where a
site needs them. Today every app is welded into the phone.

## Where it stands (measured on main, 2026-11-19)

- One program, `kyubi`: 30 MB release, 73 MB debug; 19 direct workspace dependencies; 69
  source files. It is the slowest crate to build and the one that ran the laptop out of memory.
- Role code inside it, by file:

| Role | Files in kyubi-bin today | Crates it pulls in |
|---|---|---|
| screen (web, front door) | front_door.rs, front_door_views.rs, front_door_tests.rs | kyubi-front-door, kyubi-engine-api |
| central (Nexo, sites, replica) | nexo.rs, replica.rs | kyubi-nexo, kyubi-engine-api |
| rules + Ask | rules_ask/* | kyubi-rules-lang, reqwest |
| exports | parquet_export.rs | kyubi-parquet |
| workbook (Excel mapping) | parts of mapping_import/export/history.rs, ontology.rs | kyubi-mapping-xlsx |
| terminal screen | workspace_ui.rs, mapping_review.rs, workspace_context.rs | kyubi-tui |

- Couplings found: the base `run` starts the web front door itself (run.rs builds the door
  settings and binds its server); the base mapping commands call the Excel reader directly
  instead of a file-format port; `nexo` reaches into the front door's code.

## Target

```
            install profile (data): edge · edge+screen · central · everything
                                     │ picks roles at build and install
┌────────────────────────────────────▼────────────────────────────────────┐
│ ROLES, each its own crate, all optional                                 │
│  screen      central     rules+Ask    exports    workbook    terminal   │
│  web, door   Nexo,       engine,      Parquet    Excel       TUI        │
│              sites,      drafting                tag lists              │
│              replica                                                    │
└───┬──────────────┬──────────┬────────────┬──────────┬───────────┬──────┘
    │ registers    │          │            │          │           │
    │ commands +   │          │            │          │           │
    │ services     ▼          ▼            ▼          ▼           ▼
┌───▼──────────────────────── ROLE PORT ──────────────────────────────────┐
│ commands (name, help, run) · services started with `run` · file formats │
│ for mapping (csv in base, xlsx from workbook) · health for status       │
└────────────────────────────────────┬────────────────────────────────────┘
┌────────────────────────────────────▼────────────────────────────────────┐
│ BASE, always: run · read · verify · status · settings · connections ·   │
│ adapters · browse · mapping (CSV) · model · ontology · certificates     │
│ starts: generic source and destination hosts, the write gateway         │
│ names no role; lists only what registered                               │
└────────────────────────────────────┬────────────────────────────────────┘
                                     ▼
        shared crates: protocol layer · codecs · CLR · model · sealed log
```

## How it works

1. Role port (in the base). A role is a value the base receives at start, never a name it
   knows: `commands()` it adds to the command line, `services()` that `run` starts beside
   collection (the web door is one), `formats()` for the mapping commands (the Excel reader is
   one; CSV is built into the base), and `health()` for `status`. The base keeps a list of
   registered roles and nothing else.
2. Profiles are data. `profiles.toml` names each profile and its roles. The build turns a
   profile into cargo features in one place (the program's entry file, where roles are
   registered); no `cfg` anywhere else. The installer later reads the same file.
3. A missing role answers clearly: `kyubi nexo` on an edge box prints "not installed in this
   profile (edge collector); install the central role", exit code 2, never "unknown command"
   and never a crash. The answer lists the roles that would provide it.
4. Couplings removed by the move: `run` starts whatever services registered (the door is the
   screen role's service); mapping asks the format port for `.xlsx` (workbook role) or fails
   with "Excel needs the workbook role"; Nexo uses the front door through the screen role's
   port, or carries only what it needs from the engine API.
5. Shared parts used by several roles (the engine API the screen and central both use) stay
   one library crate below the roles, never a copy and never one role depending on another.
6. Architecture rule (one new one): the base depends on no role crate; a role depends only on
   the base's port and shared libraries, never on another role.

## Proof (rules 14, 16)

- Before and after: release size, clean and incremental build time of the base and each role,
  number of crates per profile; pasted in Result.
- Each profile builds and passes its own tests and smoke cases; "everything" behaves exactly
  as today (same commands, same help text, same output, 76 of 76 smoke cases).
- A missing role answers as in point 3, tested for every role command.
- Hostile: a role that fails to register or panics at start stops only that role, says so in
  status, and collection keeps running.
- tools/affected.py output: a screen-only change no longer tests Nexo or the rules engine.

## Open, decided in the lane's Result

- Where the web front door ends and Ask begins (Ask is shown on the screen but is its own
  role): one role each, the screen offering a panel slot the rules role fills.
- The terminal screen may simply stay out of the edge profile; nothing in the base needs it.
