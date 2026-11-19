# Lean core: a small base and optional roles
Status: BRIEF (owner 2026-11-19: "lean is important, it saves time"; roadmap: next to the
protocol layer, in parallel, different code area)

Branch: main-work/lean-core, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/lean-core.md and tasks/lanes/lean-core.md on branch main-work/lean-core, then build it.`
Design: docs/designs/lean-core.md (measured state, file-by-file role map, the couplings to remove).

## Why
Today the one `kyubi` program compiles in every role: the web screen and front door, Nexo
central, rules and Ask, Parquet export, the terminal screen, the Excel mapping import. An edge
box that only collects carries all of it, and every change rebuilds all of it (kyubi-bin is
the slowest build and was where the laptop ran out of memory on 2026-11-19).

## Build
1. Measure first, and paste in Result: release size of `kyubi`, clean and incremental build
   time of kyubi-bin, the crates it pulls in, per role.
2. One base program, always present: run, read, verify, status, settings, connections,
   adapters, browse, mapping (CSV), model and ontology, certificates, and the generic hosts and
   gateway it starts. Nothing role-specific in it.
3. Each role is its own crate behind a small port in the base (a role registers its commands
   and its services; the base never names a role): screen (front door + web), central (Nexo,
   sites, replica), rules (rules engine, Ask), exports (Parquet), workbook (XLSX mapping),
   terminal screen. Roles are chosen at build and install as data (install profiles "edge
   collector", "edge + screen", "central", "everything"), not as code switches in the base.
4. Cargo features only as the build-time mechanism for the profiles; no `cfg` scattered in
   shared code. A missing role answers "not installed in this profile" with the profile name,
   never a crash.
5. The architecture test gains one rule: the base depends on no role crate; roles depend on the
   base's ports only, never on each other.
6. Tests and smoke run per profile; `tools/affected.py` benefits on its own (fewer crates per
   change). The full profile ("everything") behaves exactly as today: same commands, same
   output, same smoke results.
Rules checked first in review: architecture rules not widened (one new rule only), no
hard-coded role lists in the base, no tight coupling (roles through the port), reuse (moves,
never copies). Proof (rules 14, 16): Result has the before/after table from step 1, each
profile building and passing its tests and smoke cases, a missing-role command answering
clearly, and the `tools/affected.py` output.

## Result
