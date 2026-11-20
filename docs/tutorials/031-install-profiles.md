# Install only the roles a site needs

Kyubi is like a phone with apps. The base is always there: it collects, seals the log, reads and
checks it, and handles settings, connections, adapters, browse, mapping as CSV, the model, the
ontology and certificates. Everything else is an optional role, like an app: the web screen,
central (Nexo, sites, replicas), rules and Ask, Parquet exports, Excel workbooks and the
terminal screen. An install profile says which roles a build carries:

| Profile | Roles |
|---|---|
| edge collector | none, the base only |
| edge + screen | screen |
| central | central, screen, exports |
| everything | all six |

`everything` is the default build. It has the same commands, help and output as before.

## Try it

From the repository root in PowerShell, list the profiles:

```powershell
python tools/profile.py list
```

```text
edge: edge collector (base only)
edge-screen: edge + screen (screen)
central: central (central, screen, exports)
everything: everything (screen, central, rules, exports, workbook, terminal)
```

Build the edge collector:

```powershell
python tools/profile.py build edge
```

The first line is the build it runs, then cargo finishes:

```text
== cargo build --locked -p kyubi-bin --no-default-features
```

Ask it for a command of a role it does not carry:

```powershell
.\target\debug\kyubi.exe nexo --settings central.toml; $LASTEXITCODE
```

```text
kyubi: `nexo` is not installed in this profile (edge collector); install the central role (in profiles: central, everything)
2
```

Ask it for an Excel workbook of the built-in demo plant (no PLC needed):

```powershell
.\target\debug\kyubi.exe mapping export --demo-plant --format xlsx --out tags.xlsx --state demo-state
```

```text
kyubi: a .xlsx file needs the workbook role, which this profile (edge collector) does not install (in profiles: everything); use a .csv file instead
```

A CSV still works, because CSV is part of the base:

```powershell
.\target\debug\kyubi.exe mapping export --demo-plant --out tags.csv --state demo-state
```

```text
18 variables under nsu=urn:demo:plant/;s=Plant (18 nodes found): 18 exported, 0 ignored, 0 kept; 18 rows in all.
```

The help lists only what this build can do. `nexo`, `rules`, `sites`, `replica` and
`export-parquet` are missing from `.\target\debug\kyubi.exe --help`.

Go back to the full program before going on with other tutorials:

```powershell
Remove-Item -Recurse demo-state, tags.csv
python tools/profile.py build everything
```

## When it goes wrong

- `no profile 'edgy'; profiles: edge, edge-screen, central, everything`: the name is not in the
  profiles file. Use `python tools/profile.py list`.
- `the terminal screen needs the terminal role, ...`: `open`, `workspace open`,
  `mapping review` and `names review` draw a terminal screen. That screen is not in this
  profile. Use a profile that has it, or the CSV and command-line steps.
- If the web screen cannot start during `kyubi run` (for example, its port is taken), `run`
  prints `the web front door stopped: cannot start: ...; collection continues` once and keeps
  collecting. `kyubi status` then shows `Stopped: the web front door: ...` until the next run.
