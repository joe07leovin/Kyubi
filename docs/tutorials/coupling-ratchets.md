# Keep new coupling out

These checks are like a marked inspection sheet: existing exceptions are named individually,
and a new mark fails the inspection. Removing a coupling also removes its exception, so it
cannot quietly return later. Package cards, installed format profiles and seed provenance
supply the vocabulary; the tests contain no vendor dictionary.

From the checkout root, with Python 3.11 or later:

```powershell
python tools/coupling.py vocabulary
python tools/coupling.py kinds
python -m unittest tools.tests.test_coupling
```

Expect `COUPLING vocabulary PASS`, `COUPLING kinds PASS`, and the focused tests to end in
`OK`. The same two checks run from the existing Rust architecture suite. Tests use disposable
source trees and Git repositories: the negative controls add a made-up package/standard,
change a kind comparison, duplicate a legacy occurrence, and attempt to grow an exception.
Each is refused; your source files and plant state are unchanged.

A failure lists the file, containing function/module, value, count and line. Fix the boundary:
put vendor/standard vocabulary in the owning package or data profile, and use declared types
for kind dispatch. Do not add an exception to make it pass. The initial verified exceptions
are in the architecture suite's `coupling.toml`; new places and increased counts are refused,
even after an exception edit is committed. Removed code requires removing or reducing its
exception. The inventory option prints leads for reading; it changes no policy.

The initial `coupling-moves.toml` receipt records only the reviewer's two approved
existing owner relocations. It changes neither the path/value nor its occurrence
budget. The receipt is immutable in Git history: editing, extending or deleting it
refuses the check, even after committing the edit. Any unrelated location, new word
or increased count still fails. This records that specific decision, not permission
to move an exception or add another one without review.

This is a lexical architecture lint, not a Rust type checker or macro expander. It follows
source module declarations, excludes demonstrably test-only support, scans all platform cfg
branches conservatively, and refuses malformed or escaping module paths. Ordinary Rust
compilation, architecture/dependency checks and behavioral tests still run independently.
A verified homonym is recorded as such, rather than renamed merely to satisfy a text search.

The offline measurement command now requires the input folder explicitly. For example,
from the checkout root on Windows:

```powershell
.\target\debug\kyubi-context-bench.exe --root context/bench score --set testdata/dictionary/setpoint
```

Expect the existing setpoint fixture to report quantity and signal_sort as right (the
right/wrong/unsure/uncovered counts are 1/0/0/0). On Linux/macOS use the program without
`.exe`. Omitting `--root` refuses before any input read and asks for the folder; the command
no longer silently reads the checkout used to build it. The development test suites retain
their explicit fixture helper. No collector, adapter, WAL or plant setting changes here.
