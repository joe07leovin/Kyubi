# Kyubi verification roadmap

These checks govern release and support claims. Continue independent
[implementation work](delivery-roadmap.md) while external evidence is pending.

| Check | Status | Evidence needed |
|---|---|---|
| Scoped Linux certificate checks | Passed locally on Linux x86-64 in Docker on 2026-11-05, Rust 1.99.1, unprivileged user. | [One-command runner](platform-checks.md): filesystem permissions, shared review/trust and real HTTPS tests, scoped formatting/Clippy. Windows filesystem gate also passed. ARM64 emulation is selectable but not yet qualified. This is not the full Linux release gate. |
| Scoped Linux recovery checks | Passed locally on Linux x86-64 in Docker on 2026-11-06, Rust 1.99.1, unprivileged user. | [Recovery suite](platform-checks.md#recovery-suite-acceptance): normal CLI outage/recovery with non-default request limits and three pending keys, wire batch observation, independently reopened WAL/source-order checks, delayed sealing, cancellation and corrupt membership scans. Invoked through Windows PowerShell 5.1 on supported temporary storage. This is not Windows history-through-CLI, secure-history, ARM, hardware or soak qualification. |
| Scoped publishing/configuration | Native Windows and Linux x86-64 Docker checks passed locally on 2026-11-08 with Rust 1.99.1. | [Publishing scopes](platform-checks.md#publishing-scopes): shared F1/file review, stale updates, bounded ACK/request handoff, cancellation, SDK event ordering, JSON/Sparkplug and contiguous positions. [Audit](configuration-audit.md) records separate native simulator/broker readback and WAL verification. Hardware, ARM, macOS and soak remain open. |
| Local Windows package and upgrade | Passed for the locally built optimized candidate. | Archive checksum, clean PATH smoke test, and unchanged workspace selection and WAL head across the upgrade of a disposable copy with 51,169 records. |
| Private GitHub release candidate | Pending authenticated Actions and Releases access. | Verify the `v0.1.0-rc.2` jobs and draft assets for Windows x64, Linux x64, Linux ARM64, and Apple Silicon. Verify checksums and repeat the upgrade against the downloaded Windows artifact. |
| Raspberry Pi | Pending device access. | Record model, OS, architecture, and storage. Install the matching candidate and verify collection, WAL integrity, resource use, and catch-up after disconnect. |
| Cross-platform soak | Pending. | Measure process memory, WAL growth, delivery lag, and catch-up under sustained disconnects and broker stalls. Record the target platform and storage. |
| Regulated WAL and security | Focused WAL tests passed on Windows. Release validation remains open. | Follow the [regulated WAL matrix](regulated-wal.md). Record complete export and restore, access and signature controls where applicable, and encryption verification in the target environment. |

For each code change, run formatting, Clippy with warnings denied for the
affected crates, and focused tests with the pinned toolchain. Use disposable
state for fault and write tests. Record the commit, platform, and unverified
conditions. Keep deployment qualification evidence alongside the release.
