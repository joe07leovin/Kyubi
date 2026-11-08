# Local scoped Linux checks

Choose a scope from the checkout in Windows PowerShell with Docker's Linux
engine running:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\test-linux.ps1 -Suite Certificates
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\test-linux.ps1 -Suite Configuration
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\test-linux.ps1 -Suite Recovery
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\test-linux.ps1 -Suite Publishing
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\test-linux.ps1 -Suite PublishingTransport
```

Certificates is the default. Configuration checks config/TUI crates. Connections
checks core/connectors/TUI/bin Clippy, focused workspace/collection transactions,
setup controller/screens and adapter configuration. Optional live endpoint tests
need an explicitly supplied disposable endpoint; an unset fixture is not live proof.
Recovery
checks connectors/bin Clippy, focused recovery/workspace/setup/queue tests, a
multi-tag Source/wire check and one history-capable CLI/WAL outage regression.
It does not run the ignored Docker suite or full workspace. Temporary WAL
fixtures use `/build/test-tmp` on the
target-cache volume; unsupported storage still fails admission. This avoids
overlay `/tmp` without weakening WAL checks.

## Publishing scopes

`Publishing` checks core/config/TUI/MQTT/bin Clippy, duplicate-setting handling,
file declarations, JSON/Sparkplug birth and contiguous positions, workspace
transactions, the normal F1 component editor, exact-file CLI updates and screens.
`PublishingTransport` is the smaller MQTT follow-up for adapter-only changes:
Clippy plus unit/birth/position/gap/Sparkplug regressions. Both skip ignored tests
and reuse the pinned toolchain, unprivileged snapshot and architecture cache.

A passing container gate is Linux software evidence. Independent broker readback
and a collector/WAL rehearsal are separate evidence; optional fixtures without an
explicit endpoint are not live tests. See the [configuration audit](configuration-audit.md)
for native Windows field/file/reopen, constrained queues, cancellation, reconnect
and independent publication evidence. Neither scope qualifies ARM, macOS,
hardware, production power loss or sustained resource growth.

## Windows PowerShell logging correction

Before editing: private main 45a9042, clean apart from preserved user files;
rules.md reread. Evidence: Windows PowerShell converts Cargo progress arriving
through Docker stderr into NativeCommandError under the runner's Stop preference,
aborting a successful native command. Scope is tool logging only. Reuse one
small native logging helper for build/run; preserve argument arrays and determine
failure from the actual exit status. Acceptance: regression under PowerShell 5.1
and 7 with stdout/stderr and zero/nonzero exits, missing executable and unwritable
log; restore caller error preference; preserve progress text and argument spacing.
Keep logs, strict caller failure checks, tracked snapshot, read-only mounts and
resource isolation. No product/UI/WAL/settings change or Rust crate gate applies.
The full configuration and plug-and-play checklists remain unfinished.

VERIFIED: the committed regression script passes on PowerShell 5.1.19041.6456
and 7.6.9, including PowerShell 7's native-error preference enabled. It checks
zero/nonzero exits, both output streams, arguments containing spaces, append,
missing executable, log I/O failure and caller preference restoration. AST and
whitespace checks pass. The actual `tools/test-linux.ps1 -Suite Configuration`
entry point passed image build, pinned Rust formatting, scoped Clippy and selected
Linux tests when launched by Windows PowerShell 5.1. No runtime policy, TUI,
commands, WAL or dependencies changed; existing source isolation and exit-code
checks remain. This script is not wired into CI. Private push remains blocked
by SSH publickey access.

Run the focused helper regression with an existing Python executable:

```powershell
.\tools\tests\native-log.ps1 -Python (Get-Command python).Source
```

## Snapshot-freshness correction

Verified private main bc7be45; rules.md reread and existing user files preserved.
Scope: the PowerShell source-copy boundary only. Cargo caches use the same
container workspace path across snapshots; preserving an older source mtime can
make an edited snapshot appear older than an existing artifact. Acceptance:
reproduce an old/new Rust-source pair against one disposable target cache, show
the stale executable with preserved timestamps, then show rebuilding the edited
source with refreshed copied-file timestamps. Preserve source bytes and original
checkout timestamps; keep tracked-file admission, read-only snapshot, separate
architecture caches, logs and checked temporary cleanup. Reuse the current runner;
no product settings, adapter, TUI, WAL or dependencies change. Rust crate gates
are inapplicable to this script-only fix; parse the PowerShell and run the focused
cache regression. Full configuration/plug-and-play acceptance remains on the
[carried-forward checklist](configuration-audit.md), not closed by this tool fix.

Verified manually on 2026-11-06 with the cached Rust 1.99.1 amd64 image, network
disabled and an unprivileged user: a dependency-free fixture built snapshot-a;
changing its bytes to snapshot-b while preserving a 2001 timestamp produced
Cargo `Fresh` and still executed snapshot-a. Refreshing the copied timestamp
produced Cargo `Dirty`, rebuilt and executed snapshot-b. Original-source time
and copied/original hashes were checked unchanged. PowerShell AST parsing and
diff whitespace checks pass. The runner now refreshes each copied file's mtime;
architecture caches and source admission stay unchanged. This is a manual
regression, not an automated CI assertion or reproducible-build claim. No Rust
crate, runtime policy, TUI, WAL or command behavior changed. Private push remains
blocked by SSH authentication. Windows PowerShell stderr handling discovered
during the host tests is covered separately above; timestamp evidence alone does
not qualify the entire runner under every PowerShell version.

Validated 2026-11-05 against baseline `01a214d` plus the Unix permission regression:
Linux x86-64, Rust 1.99.1, unprivileged `kyubi-check` user. Formatting, scoped
Clippy and all selected tests passed, including real TLS hostname/trust/pin
checks and Python outbox interoperability. Native Windows formatting, filesystem
Clippy and filesystem tests passed too. No runtime code or TUI behavior changed
in this pass, so new adapter-consumer/UI/activation gates are not applicable;
existing cross-platform certificate consumers are exercised. Private checkout
and user-owned script preservation were checked. No WAL/schema changes or demo
state writes were made.

From the checkout in PowerShell, with Docker's Linux engine running:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\test-linux.ps1
```

The bypass applies only to this process. The runner builds a Linux image using
the exact Rust version in `rust-toolchain.toml`, installs Python for real TLS
and compatibility fixtures, and runs formatting, scoped Clippy with warnings
denied and tests for `kyubi-fs`, `kyubi-security` and `kyubi-ingest-json`.
It sets `KYUBI_SKIP_DOCKER_TESTS=1`; no ignored or full-workspace tests run.

Only tracked working-tree files are copied to a disposable source snapshot.
Track any new production/test source first; the runner rejects untracked source
under crates/config/connectors/ontology rather than silently testing an old copy.
The snapshot is mounted read-only, with no host credentials, Git directory,
Docker socket, ports or demo data mounted. Tests run as an unprivileged Linux
user and write disposable fixtures inside the container. Build/registry caches
use named Docker volumes separated by architecture, never the Windows target.
The container is removed on exit; the runner checks the snapshot's resolved
temporary path before cleanup. The printed temporary log remains for diagnosis.

The image and caches persist for reuse. They consume Docker disk space and are
not Kyubi runtime services. The image tag is not a release artifact. Base-image
and Debian package updates may change between builds; logs record image build
digests and Rust version. This is a development check, not a reproducible release
or supply-chain attestation.

`-Platform linux/arm64` selects ARM64 and a separate cache. It requires Docker
ARM64 execution/emulation support and can be much slower. Its availability is
not proof of a successful ARM64 run or Raspberry Pi hardware qualification.

Linux containers share a Linux kernel. They cannot validate native macOS,
Windows ACLs, real Pi hardware, external disks, abrupt power loss or a physical
PLC. Those retain their separate [verification gates](verification-roadmap.md).

## Recovery suite acceptance

Before editing: private main b72a0ce, rules.md reread, user edits preserved.
Provide one named Recovery suite over the existing Docker runner and already
qualified scoped commands. Use temporary data on the target-cache volume so WAL
fixtures face supported storage, not overlay /tmp; never bypass filesystem
admission. Preserve Certificates/Configuration defaults, tracked read-only
snapshots, architecture caches, unprivileged execution, log/exit handling and
cleanup. Acceptance: normal Windows PowerShell command runs pinned fmt and
connectors/bin Clippy; focused host/worker/setup tests and the existing one-test
history CLI/WAL outage regression pass with logged platform/toolchain evidence.
No ignored/full-workspace tests, service, dependency, runtime policy, TUI or WAL
format changes. Native/ARM/macOS/hardware qualification and complete configuration/
plug-and-play contracts remain separate unfinished requirements.

VERIFIED on Linux amd64, Rust 1.99.1, unprivileged user: the normal named Recovery
command ran from Windows PowerShell 5.1 and passed fmt, affected Clippy, seven
host recovery tests, 26 workspace tests, 19 worker tests and focused adapter
suites. Its one CLI outage test (four filtered) found 712 source-ordered values
with no missing values or sawtooth violations, and confirmed the configured
17-value wire batch with a three-entry pending budget. Optional unconfigured
live setup cases are not counted as live evidence. The existing Certificates
suite passed under PowerShell 7; Configuration passed under PowerShell 5.1 after
the final logger and temporary-storage changes. Script AST/whitespace checks
pass. No runtime or Rust source changes in this suite-wiring pass; crate gates
were exercised by the suite itself, not a new full-workspace run. Output/logs,
source admission, mounts and existing default scope remain intact. Private push
is blocked by SSH authentication; ARM/macOS/native-Windows-history/hardware/soak
and full product contracts remain unqualified. No automatic CI job is added.

## Source supervision scope

`tools/test-linux.ps1 -Suite Supervision` checks core/config/TUI/bin Clippy,
strict current and frozen historical settings, source-control queue/readiness/
reap consumers, worker admission with sealed lifecycle records, epoch recovery,
two-worker handover, file/backend settings updates and the common settings screen.
It uses disposable state, existing caches and the pinned toolchain, without
ignored tests or a full-workspace gate. Native CLI/TUI/collector rehearsal and
remaining full configuration inventory are recorded in configuration-audit.md.
