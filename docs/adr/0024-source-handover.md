# ADR 0024: Isolated source-worker handover with durable epochs

> **Current reading (2026-11-08):** Bounded supervision, readiness, epochs and restoration
> implemented. Current policy capture is extended by 0033. Cross-process rollout, secret-content
> watching and hardware qualification remain outside this implementation.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Implemented; native CI and hardware qualification remain release gates.
- **Date:** 2026-11-03

## Context

Mapping-only activation avoids reconnects but collection or endpoint changes still
required restarting every source. A moved endpoint can retain the same device and
channel identities: old readings must not be mistaken for new-endpoint evidence,
especially by the separately configured command gateway.

## Decision

Keep worker lifecycle in the composition root behind a protocol-neutral bounded
supervisor channel. A worker supplies opaque origin/snapshot hashes, device identity,
readiness state and a cancellable launch function. Native OPC UA construction and
validation remain in the existing adapter/factory. No Source gains write access.

After validating a complete committed revision through the existing mapping,
collection and publication builders, seal Prepared. Drain the old Kyubi Host faces and
prepare the new faces using their latest checkpoints. Cancel only changed/removed
workers, drain their live and backfill queues, and seal Closed. Seal Opened before
constructing each replacement. Its raw envelope sequence is the worker RunId.
Unchanged workers keep collecting throughout, including while a replacement waits
or closes. Publication pauses briefly for the shared projection switch; raw ingest
continues, so publication backlog and source outage are different measurements.

Readiness requires connected state and an enqueued first reading from **every**
selected channel. `run --handover-timeout-ms` defaults to 10000, range 100..60000.
After readiness, recheck the desired snapshot under the existing import CAS lock:
a superseded candidate must not activate. Seal Activated before spawning its faces.
Failure or supersession stops/drains replacements, seals Failed, restores previous
worker configurations, and seals Restored with ready/degraded wording. The old
mapping/publication plan is rebuilt from frozen inputs. Never claim native readiness
or broker acknowledgement when unavailable. A failed candidate is not retried every
second; publish a new revision/config edit to retry. State/log paths, edge identity,
standards and global backfill changes still require restart. Secret contents are
not watched; endpoint and credential references are bound, not secret values.

The last-decision cache preserves the old active digest for Prepared, Failed and
Restored. Restored identifies the configuration selected; its reason explicitly
states whether readiness was achieved. It is not a process-health heartbeat.
Empty collection keeps the supervisor and raw writer alive so later revisions can
start collection again. Unexpected worker termination records Failed and degrades
that device; a future revision can replace it without terminating unrelated workers.

## Audit and history boundaries

Use the **existing raw WAL writer**, not a parallel JSON journal. SourceLifecycle
is canonical record type 12: actor, device, opaque origin, selected snapshot,
history scope, local time and Opened/Closed/Failed. Closed/Failed link the opening
raw RecordRef. The writer flushes pending batches and drains the bounded ingress
queues before acknowledging lifecycle/runtime markers. A closing marker therefore
follows all accepted readings/backfill from its retired worker. Filesystem stalls
remain real durability stalls; do not abort accepted data to meet a stopwatch.

Origin is SHA-256 of `\x73elvedge-source-origin-v1\0`, protocol byte, big-endian u64
endpoint byte length and exact adapter-validated endpoint UTF-8 bytes. It is an
identity hash, not authentication. Different textual aliases conservatively start
a new scope. On a known origin change, ThisEpoch bounds resume gaps, pending
backfill and disk/recent dedupe to this opening position. Same-origin restarts and
resubscriptions inherit that scope using Since(raw RecordRef). Legacy logs without
origin evidence retain their prior history behavior until the first known move.
Lifecycle recovery reads bounded pages, retaining one matching prior epoch.
Intentional closing gaps use new GapCause Reconfiguration (code 6); ordinary stop
continues to use Downtime. Runtime outcomes add Failed (5), Restored (6).
Existing record encodings and codes are unchanged. Independent Python known-answer
vectors cover the new record and codes; old fixtures must remain byte-identical.

The gateway reconstructs source epochs from raw lifecycle records. Only a matching
configured endpoint and current open RunId can supply fresh normal-source readback;
close/failure, mismatched endpoint, stale epoch and unbound legacy data fail closed.
Gateway restart rebuilds the binding. It still writes only its own allowlist:
live source changes do not grant write authority. This is not distributed fencing
or proof of physical causality. Operators upgrading a gateway must run a collector
that emits lifecycle records before command admission can resume.

Warm-up readings are real received data and remain in the WAL even when a
candidate rolls back. Kyubi Host replays the raw chain under its selected mapping
(as in ADR 0023), so these readings can later be published too; rollback does
not erase observations or promise an atomic physical data cutover. RecordRefs
link them to the worker epoch and the failed rollout. Consumers needing strict
origin filtering require a separate projection policy.

## Bounds, crashes and consequences

A successful handover budget is old publication drain (up to `3*T + 1000ms`),
old affected workers' concurrent session close (max configured session_close_ms),
readiness H, plus queue/WAL drain and scheduling D. A failed attempt may add one
replacement close, a second H for restoration and publication restoration. H only
bounds readiness; it is **not** a whole-transaction deadline. Responsive storage
and bounded backlog remain necessary. Global stop cancels readiness immediately,
closes/drains concurrent workers, then raw and publication using ADR 0013's stop
budget; it does not wait out H. No finite disk-hang guarantee is claimed.

After process crash, startup validates the stored desired revision, creates new
sealed source epochs and Started. It does not infer that a previous Prepared was
activated or automatically resurrect an in-memory rollback snapshot. The prior raw
trail remains authoritative; a desired revision that failed before the crash can
therefore be retried on startup. Cross-process rollout coordination is out of scope.

Tests use the actual WAL with fake workers to hold one close open while another
seals values, prove tail-before-close ordering, and verify the complete chain.
Additional cases cover readiness, timeout/cancellation, endpoint-scoped dedupe,
reopened epoch discovery and gateway endpoint/epoch rejection. The isolated Python
rehearsal exercises collection replacement, endpoint move, failed endpoint rollback,
worker removal/re-add, concurrent desired revision changes, unaffected-device
continuity, restart and WAL verification.
See `tools/source-handover-demo/rehearse.py`; no ignored tests or Docker are needed.
