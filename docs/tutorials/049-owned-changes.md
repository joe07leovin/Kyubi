# When a change outlives its browser

A submitted change is like a tracked delivery: closing the tracking page does
not cancel a delivery already under way.

The screen service captures `change_workers` from `config/screens.toml` at
startup. This is the maximum number of changes it can own at once. `jobs` is
the separate number of completed results it retains, in completion order.
Active changes never lose their tracking entry to make room for completed ones.

## Try it

From the checkout, with the pinned toolchain and normal build environment, run:

```powershell
cargo test -p kyubi-role-screen --lib owned_changes
```

The seven tests use disposable files, a blocked store and a real sealed access
log. Expect seven passing tests. They close a caller while its change is
running, then try another change at a capacity of one. The second request is
refused with `TryLater`; its reviewed change remains available. Releasing the
first store produces one independently checked effect and frees its slot.
The same reviewed second change can then be applied.

The restart test keeps the actual effect and access log, starts the service
again, and proves a new change cannot inherit an old tracking identity.

## When something goes wrong

At capacity, wait for existing work before applying the retained review.
An audit failure refuses work before its effects start. A failed worker may
already have produced an effect. Losing progress, reaching a browser wait
limit, or restarting does not prove that nothing happened: the browser says
the outcome is unconfirmed. Check current state and sealed evidence before
trying again. There is no automatic resubmission.
An HTTP timeout before the tracking handle arrives is also unconfirmed: the
engine may already own the change.
