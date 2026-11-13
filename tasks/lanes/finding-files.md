# Side task — finding files, and the list of what is missing
Status: BUILT

Branch: `main-work/finding-files`, made from origin/main. WANT 2a3a3f, whole item. This is
main-line work done in a side window, so shared crates may be edited, but only those named
under "May edit". The reviewer re-checks everything on the laptop before it merges.

## Brief
Goal: a person points Kyubi at places (a share, a backup folder), Kyubi says in plain words
what it found and what is still missing, and nothing on that list is ever filled silently.
Why it matters: plant knowledge sits in files nobody has collected. This is how it gets in.

Read first: WANT.md 2a3a3c and 2a3a3f; docs/tutorials/021-names-from-files.md; the reader
packages `kyubi-plcopen-names`, `kyubi-l5x-names`, `kyubi-cx-names`, their shared crate
`kyubi-names` and `template-names`; rules.md 8 to 13.

Change:
1. Places. A place is a folder a person names, read-only, with a stated budget (how many
   files, how deep, how many bytes, how long), all from policy data, none in Rust. Kyubi walks
   only named places, never a whole machine or network. Reuse the watched-folder intake that
   names-from-files already has; do not write a second walker or watcher.
2. Recognising. Each reader package declares, as data in its package, how to recognise its own
   files by what is inside them, not by extension alone. The shared code asks every installed
   reader and knows no format. A file two readers claim is shown with both; a file none
   claims is "unknown", kept by hash and counted by its type.
3. The answer. One report per place: so many of each kind a reader knows, so many unknown,
   each file tied to the device it belongs to where the file itself says so, otherwise "device
   not known". Files already seen are not counted twice; a changed file is a new revision.
4. What is missing. A list per device, in plain words, from what is already in the state: no
   names at all; names without units; a machine of no known kind; a file type no reader
   knows. Each line says what would fill it and who usually holds it (the machine builder, the
   integrator, maintenance). Those words come from a data file, in a pack like the dictionary,
   not from Rust.
5. Answering a line. A person points at a file or folder for it, types the answer, or marks
   it "does not exist". Every answer is a proposal with who and when, never applied silently.
   For "does not exist", Kyubi proposes from similar confirmed devices and asks one point at a
   time. (Saying it to Ask is WANT item 6 and is not built here; leave the door: the same
   proposal entry point a later service can call.)
6. Requests for a reader. An unknown file type is counted across places, so the report ends
   with "most wanted reader: N files of type X".
7. CLI only (no screen): commands beside the existing names commands to add a place, show
   what was found, show what is missing, and answer a line. Output in plain words.

May edit: `kyubi-names`, the three reader packages and `template-names` (to add the
recognise declaration), `kyubi-bin` (commands and composition only), `kyubi-config` if a
place needs to be stored with the other reviewed settings. Nothing else. No vendor or format
name in any shared crate; the adapter-agnostic guard must pass.

Don't: read anything a person did not point at; follow links out of a place; open a file
for writing; guess a device from a file name alone; build a screen; touch WANT.md.

Check:
- format, clippy -D warnings and tests for every touched crate; the guard passes.
- The shared names suite gains: a place with files of all three known formats plus two
  unknown ones gives the stated counts; a renamed known file is still recognised; the budget
  stops a walk with a plain message; a link pointing outside the place is not followed; a
  second run finds nothing new; a changed file is one new revision.
- A reader copied from `template-names` under a new name is recognised with no shared edit.
- Tutorial `docs/tutorials/finding-files.md` (rules.md 12): point Kyubi at a sample folder,
  read the report, read the missing list, answer one line, see the proposal.
- This window cannot open the sealed log on its storage. Say in Result exactly which checks
  did not run for that reason; the laptop runs them. Do not weaken a guard to get a pass.

## Result
Commit: branch `main-work/finding-files` (this task commit).
Changed: one bounded names-folder intake now serves watched imports and named places; reader-owned content declarations in all four packages; immutable hash evidence, ambiguous/unknown reports and cross-place reader requests; replaceable missing-word pack and auditable proposal-only answers with confirmed-peer one-point requests.
Check output: pinned build, fmt (including included CLI modules), scoped all-target Clippy -D warnings, shared names tests, all four installed reader suites including a renamed installed template, CLI evidence/answer regression and adapter-agnostic guard PASS.
Tutorial: docs/tutorials/finding-files.md; actual installed-reader CLI walkthrough PASS (5 unique files, renamed signatures, unknown evidence, repeat 0, changed revision 1, retained human answer).
Policy and wording: crates/kyubi-names/finding-policy.toml and missing-words.toml; per-place --policy and per-command --words accept replacements. No activation or source write is introduced.
Could not run here: live `kyubi run` watcher tick, sealed-log host smoke and Windows/laptop execution; this machine's overlay storage is rejected by the unchanged WAL guard. Inventory, installed Browse and proposal commands do not need that log and were exercised.

## Review
