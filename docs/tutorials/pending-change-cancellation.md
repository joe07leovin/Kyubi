# A change waiting for its audit receipt

A pending change is like a reserved seat: until the audit receipt arrives, its caller owns the reservation. If that caller leaves, the seat becomes available. Once the engine takes the work, it keeps the seat until the work finishes, even if the caller disconnects.

The existing `jobs` setting in the site's `screens.toml` bounds the job places. A full set returns `TryLater`; it does not evict running jobs or start more work.

## Try it without a live plant

From a source checkout with the pinned Rust toolchain and native build tools configured, run:

```powershell
cargo test --locked -p kyubi-role-screen --lib cancelling_while_the_audit_seal_is_pending_releases_the_job_place
cargo test --locked -p kyubi-role-screen --lib refused_or_closed_audit_seals_release_the_job_without_running_work
cargo test --locked -p kyubi-role-screen --lib a_change_past_the_running_limit_is_refused_and_the_running_one_stays_known
```

Each command reports one passed test. These fixtures create a disposable site with one job place and use the normal engine submission path. The first holds the audit acknowledgement, refuses a second request, drops the waiting caller, then proves the next change can finish. The abandoned work never runs. A late audit receipt cannot restart it. The second refuses or closes the audit receipt: both return `AuditUnavailable`, return the place and run no work. The third holds accepted work and proves that its place and queryable handle remain owned until completion.

## When something goes wrong

A disconnect before the engine takes the work releases the pending reservation; an audit intent may still be sealed. A disconnect after handoff does not cancel accepted work. After a lost response or a restart, reconcile the original change against sealed evidence before retrying: a missing progress handle never proves that no effect occurred. No device write is performed by these fixtures.
