# 021 — Context: names from where they already exist
Status: BRIEF

First: 019 is REDO. Do the two fixes in its Review, in its own commit, and set 019 to BUILT
before starting this task. Then build 021 in a second commit.

## Brief
Goal: WANT 2a3a3c, whole item. A bare PLC gives addresses; its builders already wrote the
names. Kyubi reads them where they lie and offers them as proposals that show their source.
Change:
1. Where a controller holds its own names, the package returns them when it lists points
   (name, comment, type, unit, sort where the source states it), through the existing Browse
   result; neutral fields only. Packages without names return none; nothing is invented.
2. Reader packages: a fourth template, `template-names` (crate + connectors/ folder, own sample
   file, smoke.toml), and one shared names suite. A reader only extracts: address, name,
   comment, type, unit, scaling, sort, and the screen or program block it came from. It never
   decides meaning, never writes to the file or its origin, and keeps unknown content raw.
3. First readers, each a copy of the template: PLCopen XML (the open IEC 61131-10 / PLCopen
   TC6 schema), Rockwell L5X (the XML export documented in Rockwell's Logix 5000 import/export
   reference), Omron CX-Programmer symbol table export (tab-separated text). For each, cite
   the public document its layout comes from in the README. Test files are written by us from
   that layout; never copy a vendor's sample project. If a layout cannot be confirmed from a
   public document, stop that reader and say so in Result. No vendor name in shared code.
4. Two ways in, one path after: a watched folder given in config (read-only; a login, if any,
   through the credential resolver) picked up in the background, and a file handed to the CLI.
   The file is kept as evidence by hash. No spreadsheet step.
5. Everything is a proposal in the existing mapping review, showing its source. Two sources
   that disagree are shown side by side; a changed name is a new proposal; a vanished one is
   flagged, never removed. Confirm / correct counts are recorded per source (weighting them is
   2a3a4b, not here). Name-and-comment pairs are listed as candidate naming-pack words.
6. Bench: a world with addresses only plus its generated files; state in Result the share of
   cells right from files alone, for study and unseen (unseen counts only).
7. Carried from 020: tutorials call the interpreter the way the 018 tutorial does.
Reuse (rules.md 11): 018's discovery and qualify helper, the pre-fill and review code, the
bounded reader in kyubi-fs, pack_files.rs. No second review flow, watcher or file reader.
Don't: Siemens exports (next); HMI and alarm-list formats (a later batch); the edition lock,
signing or weights; Ask; adapters in tasks/lanes; 020's business code.
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test` for every touched crate, including: the template and all three readers pass the
  unchanged names suite; a malformed, oversized or wrong-encoding file is refused with its cause;
  disagreeing sources both shown; a renamed and a vanished name handled as in step 5; the same
  file twice changes nothing
- `cargo test -p kyubi-core --test adapter_agnostic` passes; smoke case for the template PASS
- Tutorial (rules.md 12): docs/tutorials/021-names-from-files.md — hand Kyubi a file, see names
  proposed with their source, change a name in the file and see the new proposal
- Result lists every file changed outside the four new packages' folders, with one reason each

## Result

## Review
