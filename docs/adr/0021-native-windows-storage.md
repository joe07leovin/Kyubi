# ADR 0021: Native Windows storage

> **Current reading (2026-11-08):** Native implementation exists; filesystem and namespace
> publication limits remain explicit. CI definitions are not proof of current successful runs or
> physical power-loss durability; Pi/macOS/full release gates remain separate.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Implemented; native CI validation required before release.
- **Date:** 2026-11-03

## Context

The WAL explicitly rejected Windows and used Unix positional I/O. Simply
removing that rejection leaves mapping activation and publisher checkpoints
failing at directory fsync. Native Windows is a first-priority platform.

## Decision

Windows uses the same canonical records, hashes, frames, manifests and ACKED
format. It does not require WSL. Windows FileExt seek_read/seek_write are
looped to completion, handling short I/O, interrupted operations, zero progress,
EOF and offset overflow. Every operation supplies an explicit offset. File
flushes still happen before acknowledgement; flush errors remain fatal and
are never retried. Rust File::sync_data/sync_all use FlushFileBuffers.

A small kyubi-fs adapter shares file publication between WAL, mapping
bundles and MQTT checkpoints; it depends on no other adapter or domain crate.
The only project-owned unsafe code is its narrowly isolated Windows FFI module,
with checked NUL-terminated UTF-16 paths and safety comments. Other crates
retain the workspace unsafe-code prohibition.

Unix retains rename + directory fsync. Windows uses same-volume
MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH), after flushing file contents.
When MoveFileEx refuses replacement because readers still hold the destination,
fall back to Rust std::fs::rename, whose modern Windows implementation uses
FileRenameInfoEx with POSIX semantics. This fallback has no claimed write-through
namespace barrier; qualification limits below apply to it explicitly.
It never deletes the old destination first and never permits copy/delete
fallback across volumes. Open readers retain their old handle; Rust's default
Windows sharing includes delete sharing. Quarantine copies also publish via
write-through rename before the source tail is truncated.

Windows has no unprivileged portable directory fsync equivalent. The shared
sync_dir hook validates the directory on Windows; it does not claim to flush
it. Namespace publication occurs at rename, using write-through where possible. Temporary
file cleanup can reappear after a crash and is safe to repeat. Directory
creation itself has no claimed Unix-equivalent power-loss barrier. Do not
claim complete power-cut parity from successful process-crash tests: validate
new directories, rollover, ACKED replacement and quarantine on real Windows
storage under abrupt power loss before production durability certification.
Microsoft documents write-through move completion, but calls out flushing for
copy/delete moves specifically; this must not be presented as a proven NTFS
parent-directory fsync substitute.

Only local fixed NTFS volumes join the default filesystem allowlist. Detect
the containing volume using GetVolumePathNameW, GetDriveTypeW and
GetVolumeInformationByHandleW; remote/removable volumes, ReFS, FAT/exFAT and
unknown filesystems remain refused unless allow_unsafe_storage is explicit.
Never identify an SMB share as trusted merely because its server uses NTFS.

## Validation and scope

Windows CI builds the native executable, checks all targets of changed crates,
runs WAL recovery/fault-injection/process-crash tests, MQTT persistence tests,
connector/CLI unit tests and --help. Existing Linux CI retains Docker protocol
coverage. The Unix Docker test fixtures are not portable Windows fixtures:
Windows CI explicitly skips Docker, and POSIX permission tests stay Unix-only.
No ignored chaos/soak tests run. Cross compilation is an additional type check,
not evidence that Windows runtime tests passed.

Windows credentials inherit Windows ACLs; Unix chmod checks do not translate
to an ACL audit. Store keys and password files in an account-private directory.
PowerShell instructions live in docs/windows.md. Existing macOS/Linux data
formats and command behavior stay unchanged.

## Sources

- [MoveFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw)
- [FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)
- [Rust Windows FileExt](https://doc.rust-lang.org/std/os/windows/fs/trait.FileExt.html)
