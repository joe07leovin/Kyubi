# Rules for any agent

1. Read WANT.md and your task file in tasks/. Work only on that task.
2. Make the smallest change that works. No new docs, stories or diagrams unless the task says so.
3. Never break the "Never break" list in WANT.md.
4. Windows/PowerShell, pinned toolchain. Set CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2,
   KYUBI_SKIP_DOCKER_TESTS=1. Run cargo fmt --check, clippy -D warnings on touched crates,
   and the tests for touched code. No full-workspace or ignored tests unless the task says so.
5. One commit per task. Stage only the task's files.
6. If the same check fails twice, stop: set the task to STUCK and write why.
7. Never touch tools/local-demo.ps1, data/ or WAL folders, or credentials.
