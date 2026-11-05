# Local scoped Linux checks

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
