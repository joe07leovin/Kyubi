# ADR 0016: Terminal source failures and the degraded run

> **Current reading (2026-11-08):** Terminal configuration failures are isolated per source and
> surfaced after drain; source supervision/epochs are extended by 0024. No claim that every
> future adapter already satisfies the contract.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Accepted
- **Date:** 2026-11-01
- **Milestone:** M4 (the `kyubi run` pipeline)

## Context

`kyubi run` fans out one source per device into one sealing log
(ADR 0004). A source can fail in three different ways, and the pipeline
used to treat them all the same: every error from `connect` or the event
stream was logged and then ignored, and a device task that panicked was
logged and ignored too. So the process always exited 0, even when a
device never ran because its certificate was missing, and a panic was
silent. That hides real faults from whatever supervises the process.

The three ways a source fails are genuinely different:

- **Requested shutdown.** Ctrl+C or SIGTERM cancels the shutdown token;
  each source closes its session, yields what it already received, and
  ends its stream (ADR 0007). This is success.
- **Retryable trouble.** A dropped connection or a receive error. The
  source reconnects on its own and records a gap meanwhile (ADR 0008);
  the operator may also fix a server-side problem (an untrusted
  certificate, no matching endpoint) while it keeps trying.
- **Terminal failure.** Configuration on our side that the source cannot
  run without: a missing client certificate, an unreadable password
  file, a broken security setup. Retrying cannot clear it; a human must.

`SourceError` already carried `ClientCertificateExpired` (operator
replaces the cert, picked up without a restart — retryable). The OPC UA
adapter classified session errors as `Transient`, `Report` or `Fatal`,
but collapsed both `Report` and `Fatal` into `SourceError::Connect`, so
the composition root could not tell terminal from retryable.

## Decision

- **Core names the distinction.** A new `SourceError::Configuration`
  variant means "configuration a human must fix; the source cannot run."
  `SourceError::is_terminal()` returns true only for it. Every other
  variant is transient or operator-recoverable while the source keeps
  trying. The OPC UA adapter maps its `Fatal` classification (missing
  client certificate, password file, user certificate, temporary
  certificate folder, client setup) to `Configuration`; `Report` stays
  `Connect`/`ClientCertificateExpired`.

- **The feeder keeps the three outcomes apart.** A feeder returns `Done`
  (shutdown or a stream that ended), or `Terminal(message)` naming the
  device. A terminal error from `connect` or the stream ends that feeder
  with `Terminal`; a retryable error is logged and the feeder goes on.

- **Degraded policy: isolate, don't abort.** One device failing
  terminally does **not** stop the others. The remaining sources keep
  collecting and sealing; losing data from nine good PLCs because one
  has a bad certificate would be worse than running degraded. The
  terminal failure is recorded and, once the run ends (on shutdown, or
  immediately if every device has failed), surfaced as a **non-zero
  exit** with a message naming each failed device. A panicking feeder
  (a `JoinError`) is treated as a terminal failure of that device, not
  swallowed.

- **Tell the operator at once.** The moment a feeder fails terminally it
  raises a critical `AlarmKind::DeviceFailed` (site: the device) and marks
  the device `failed` in the status line, so a supervised run does not wait
  until shutdown to show the fault. The exit code still waits for shutdown.

- **Store first, then report.** The non-zero exit is returned only after
  everything received has been sealed and the final checkpoint has run
  (ADR 0003), so a terminal failure never costs stored data.

## Consequences

- A missing certificate or bad security setup now fails the run loudly
  (non-zero exit, clear message), instead of a silent exit 0.
- A supervised `kyubi run` stays up and keeps collecting from healthy
  devices when one device is misconfigured; the operator sees the error
  in the log and the non-zero exit when the run stops.
- Ctrl+C/SIGTERM still exits 0: requested shutdown is not a failure.
- `SourceError` has a new variant; matches on it are not exhaustive
  elsewhere, so no adapter breaks. OPC UA and Modbus remain Source-only
  (ADR 0011); the classification lives in the adapter, the policy in the
  composition root, and the vocabulary (`Configuration`, `is_terminal`)
  in core.
