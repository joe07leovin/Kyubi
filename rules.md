# Rules for any agent

1. Read WANT.md and your task file in tasks/. Work only on that task.
2. Make the smallest change that works. No new docs, stories or diagrams unless the task says so.
   The one standing exception is the task's tutorial (rule 12).
   The old story/design/approval process (AI_PLAYBOOK, long AGENTS.md) is retired; ignore any copy.
   The task Brief is the design; start building once its status is BRIEF or REDO.
3. Never break the "Never break" list in WANT.md.
4. Windows/PowerShell, pinned toolchain. Set CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2,
   KYUBI_SKIP_DOCKER_TESTS=1, KYUBI_TEST_PLUGIN_PYTHON=<path to python.exe>. Run cargo fmt --check, clippy -D warnings on touched crates,
   and the tests for touched code. No full-workspace or ignored tests unless the task says so.
   Mac mini disk rule: reuse the lane's existing checkout (~/kyubi-audit, ~/kyubi-seed or
   ~/kyubi-fs-split); switch branches there. Never create another checkout or target folder,
   and never set a new CARGO_TARGET_DIR. Check df before building. Below 150 GB free, run
   cargo clean in your own lane's folder before the build; never clean another lane.
5. One commit per task. Stage only the task's files. No AI or Claude co-author/session lines in commit messages.
6. Stop and set STUCK only when the same check fails twice with the same error AND you have no
   new fix to try. If you know the cause and the next fix, apply it and continue. A new error, or
   the same error code in a different file or line, is normal progress.
7. Never touch tools/local-demo.ps1, data/ or WAL folders, or credentials.
8. Shared code never knows a protocol. When OPC UA (or any vendor) logic turns up in shared code,
   don't ask: move it behind the adapter, pass neutral data into the core, fall back to the raw
   address/value. Only set STUCK if that would break a "Never break" item.
9. Same principles when building and refactoring (SOLID): a new adapter is a new installed package
   with zero engine edits; no hardcoded adapter lists, ids or limits (limits come from the package
   manifest or a config TOML); small capability traits; dependencies injected at the kyubi-bin
   composition root; every package passes the one shared contract suite. When you touch an area
   that breaks this, fix it in the same task. The reviewer sets REDO for any violation.
10. Same for context: a new standard, schema, language or naming style is a new data pack with
   zero engine edits. Shared code holds no vocabulary (no level names, role names, words, letters
   or unit tables); it gets them from injected packs. An empty pack set must work.
11. Reuse before writing. Before adding code, find the existing piece that does the job and
   extend it; anything two packages need lives in one shared place behind a small interface. A
   second copy of something that exists (a reader, lock, cleanup, parser, test harness) is REDO.
12. Every task that changes what a user can do ships one tutorial, docs/tutorials/NNN-name.md,
   one page: what it is in plain words (one everyday comparison), "try it" as exact commands
   against a simulator with the output to expect, and what you see when it goes wrong. No task
   numbers or crate names in it. The reviewer follows it step by step on a clean state; a step
   that does not give the stated output is REDO. A task with nothing to try says so in Result.
13. Generic first. A vendor or product is data (a profile) over a generic piece for its family
   (REST / JSON, OData, SQL, files, a broker protocol, a PLC protocol): addresses, entities,
   login and paging style, field table, versions and the public page each fact comes from.
   Write code only for what no profile can say, once, in the generic piece. A new vendor or a
   vendor's new version is a new profile beside the old one. A per-vendor copy of generic
   logic is REDO.
14. Load and security are part of every task, not a later one. Every task that adds or changes
   a path data or commands travel (ingress, egress, the log, rules, writes) proves three things
   with tests through the shared suites: under load it keeps up or slows the source down and
   loses nothing; when the far side fails, hangs or returns rubbish it does a stated thing and
   logs it once; hostile input (malformed, oversized, text aimed at SQL, a query language, a
   path, a command or a prompt) is refused, never run and never a crash. Names and values go in
   as parameters, never glued into a statement. A reading rate toward a device has a cap that
   is data. The Brief names the failure cases; the Result says per case what happens and which
   test proves it. "Assumed" is REDO. A task with no such path says so in Result.
15. What Kyubi is built from. A new dependency has a permissive licence (MIT, Apache-2.0, BSD
   and the like) and no known advisory; anything else is a named exception with a reason and
   a review date in the scan's exception list, decided by the owner or the reviewer, never
   by the builder. No code copied from a vendor SDK. A package says in its own description
   what it is built on.
16. Proof before push (owner 2026-11-19: "more time in tests and rework than dev"). Before a
   push asks for review, the builder runs, on the real disk, `python tools/affected.py` (fmt,
   clippy -D warnings, the architecture tests, and the tests of every crate the change touches
   or that depends on one) and pastes its last lines in Result. A push without that proof, or
   one that changes an architecture or dependency rule to pass, is not reviewed; it is REDO.
   The reviewer merges on the same affected run on the laptop; the whole workspace and smoke
   set run once a night on main as the safety net, not before every merge.
17. One language (owner 2026-11-29, after a Python tool slipped in unasked). Kyubi and every
   tool, script, generator and check that produces or reads Kyubi's files is Rust; the web app is
   TypeScript. A brief that asks for a tool names its language. Anything else needs a stated
   reason the owner approved, written in the brief; without it the work is REDO.
