# R6: one command tree
Status: BRIEF (reviewer for the owner 2026-11-22: tasks/known-holes.md "Refactoring" R6, owner
asked 2026-11-14; front door step 5; plan shown before any code)

Branch: main-work/refactor-r6, from origin/main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/refactor-r6.md on branch main-work/refactor-r6, then build it.`

## Why
The command line grew one command at a time: 23 top-level commands in the base alone, shortcuts
that do what a group command does, verbs that differ for the same act, and most commands work
on files beside a stopped engine instead of asking the engine through the front door.

## Measured (origin/main 4bfab1c7, kyubi-base cli.rs; roles add their own)
| Kind | Commands |
|---|---|
| Top level (23) | names, kokonoe, connections, adapters, settings, adapter-settings, status, open, export, import, check, workspace, browse, cert, run, read, verify, mapping, ontology, state, keys, demo, model |
| Same act, two places | `open` = `workspace open`; `export`/`import` = `workspace export-book`/`import-book`; `check` = `mapping check`; `settings` and `adapter-settings` and `workspace settings` (three settings paths) |
| Verbs that differ for one act | show / list / status / current; review / check / test / prepare; import / install / use; export / template |
| Through the front door | none of the commands (the engine API's six groups exist, ADR 0040) |

## Target
1. One tree, grouped as the front door groups it (ADR 0040): `look` (status, read, verify,
   alarms), `run` (start, stop, reload), `setup` (connections, adapters, settings,
   certificates, keys), `context` (names, mapping, model, ontology), `act` (commands),
   `data` (export, import, state). Roles add commands inside these groups, never at the top.
2. One set of verbs, the same meaning everywhere: `show` (read one), `list` (read many),
   `review` (prepare a change and show its digest), `apply` (apply a reviewed digest),
   `export`, `import`. Each change is review then apply, as the front door's contract says.
3. Every command calls the engine through the engine API (the same traits the front door
   serves): a command no longer opens the engine's files itself. A stopped engine is started
   for the call's length (local, as today) or the running one is asked.
4. Old names are refused with one plain line naming the new command (as old file formats
   are), for one release; then they go.

## Steps (one commit each, `python3 tools/affected.py` once at BUILT)
1. This brief (owner sees it first), with the old-to-new name table as an appendix.
2. Architecture test: the top-level commands are exactly the six groups; a command module
   opens no engine file (state, log, settings) except through the engine API; listed
   exceptions may only shrink.
3. The tree and the verbs, mapped onto today's handlers (no handler changes); old names
   refused with the new name; help text from the same table.
4. Group by group, the handlers move onto the engine API (look first: read, verify, status;
   then setup, context, data, run, act). Each listed exception leaves in its commit.
5. Lock: the list empty; the smoke cases and docs use only the new names.

## Proof
- Every old command has a test that it names its new one; every new command a test that it
  does what the old one did (same output on the same input, the conformance cases).
- The front door and the command line give the same answer for the same call (one contract
  test run through both).

## What breaks (each a named test in Result)
- An old name in a script: refused with the new name, exit code 2, nothing changed.
- A command while the engine is running: asks the running engine, never opens its files.
- A change applied with a digest that was never reviewed: refused, as at the front door.

## Not in this lane
The web app; the front door's HTTP side; R3 (packages); what any command does beyond its name
and the path it takes to the engine.

## Result
| Step | Commit | What |
|---|---|---|
| 2 rules | (this branch) | `the_command_tree_only_shrinks` (23 top-level commands); `commands_reach_the_engine_only_as_listed` (38 command modules, 321 direct `kyubi_collector::` paths; `launch.rs` composes the engine and is not counted) |
| 3 tree | waits | renames every command: the old-to-new table needs the owner's yes before code |
| 4 handlers | waits | the engine API's real implementation (`Look`, the change ports) lives in the screen role; the command crate cannot depend on a role. Proposed: move it into kyubi-collector so the door and the commands share it, then the look group (status, read, verify). Owner/reviewer to confirm |
