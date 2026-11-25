# Site exclusion: one writer per site, settled by a witness (audit N02)

Status: design for the owner's review. Nothing is built.

**Problem (N02).** Today the takeover seals a higher fencing number in the standby's own
files, and each write package keeps its own fence file. If the old primary is cut off, its
folder never sees the new number, so both boxes can write. A higher number on one disk does not
exclude the other box.

**Decision (given).** A warm standby holds a **lease**. A **witness** that both boxes reach
settles a split. The witness can be a Kubernetes Lease, a small Pi or the broker. Kyubi is
never Kubernetes-only: the witness is one small interface with more than one implementation.

## Who holds what

- **Lease** (kept by the witness, never by a box): `holder`, `generation`, `expires_at`.
  It is changed only by compare-and-swap on `generation`.
- **Primary**: renews every `ttl/3`. It writes only while its last renewal is younger than
  `ttl - margin`, measured on its own monotonic clock.
- **Standby**: may take the lease only once the witness's clock shows it has expired.
  The witness then sets `generation + 1`.
- **Fence number = lease generation.** The gateway sends it with every write. A package keeps
  the highest number it has seen (fails closed since N01) and refuses lower ones.

```
   primary box                    witness                    standby box
   ───────────                    ───────                    ───────────
   renew(gen 7) ───────────────▶  lease{A, gen 7, exp t+T}
   write(fence 7) ─▶ package                                 watch lease
        ...                                                       ...
 ✂ link to witness cut
   no renewal for ttl-margin:                                take(gen 7→8)?
   SELF-FENCE: gateway stops ✗     lease expires at t+T ───▶ ok: lease{B, gen 8}
   (in-flight writes end                                     write(fence 8) ─▶ package
    within write timeout < margin)                           package keeps 8,
                                                             refuses 7 for ever
 link back: renew(gen 7) ──────▶  refused: gen is 8 ──────▶ A stays standby, alarm
```

## When a link is cut

| Cut | What happens |
|---|---|
| primary ↔ standby only | Both still reach the witness: the primary renews, the standby cannot take. Nothing changes. |
| primary ↔ witness | The primary stops writing at `ttl - margin`. The standby takes the lease after `ttl` (generation + 1). |
| standby ↔ witness | Nothing changes. The standby raises an alarm: no takeover possible. |
| witness down | The primary stops writing at `ttl - margin`. Reading, sealing and publishing go on. Alarm: no box writes until the witness is back. Fails safe. |
| both boxes see the witness, but the primary hangs | Its renewals stop, so this is the same as "primary ↔ witness". |

**Safety rule:** `margin` must be at least the witness's clock drift plus the longest write
timeout. A box refuses to start writing if its settings break this rule.

**Restart and replay.** The generation lives at the witness, so a restarted box asks the
witness again. A request replayed from before a takeover carries the old fence number, and the
gateway and the packages both refuse it. Manual hand-over (`kyubi standby take-over`) becomes
"take the lease at the witness" and still needs a person.

## The witness: one interface, three implementations

`acquire(holder, seen_gen)`, `renew(holder, gen)`, `read()`. Each takes one compare-and-swap.

1. **Kubernetes Lease** (`coordination.k8s.io/v1`). The swap is on `resourceVersion`. Used
   when the boxes run in a cluster.
2. **Small Pi**: `kyubi witness`, a tiny service that keeps the lease in its own sealed log
   and does the swap itself. This is the default for plant sites, and it is what keeps Kyubi
   off Kubernetes-only.
3. **Broker**: only Kyubi's own broker, with a lease topic it swaps atomically. A plain MQTT
   broker has no compare-and-swap (a retained message is last-writer-wins), so it is **not** a
   witness and is refused as one.

## To prove it (when built)

- Two live gateways on separate disks, one disposable write target, and a scripted
  partition (network namespaces). The old primary's writes stop before the new one's first
  write.
- Witness down: no box writes.
- A replayed old request is refused after a restart.
- Settings that break the margin rule are refused at start.
