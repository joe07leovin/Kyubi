# Site exclusion: one writer per site, settled by a witness (audit N02)

Status: confirmed by the owner (with the witness change below) and built:
`kyubi-lease-contract` (the lease, its compare-and-swap core, the witness interface, the lease
frame contract), `kyubi-lease` (the box side: timing, holder, settings, the Kubernetes Lease,
the witness-package host), `kyubi-broker` (an installed package, family mqtt: the broker and
its witness package `kyubi-broker-witness`), the write gateway's `[lease]`, and
`kyubi standby take-over --gateway`. The gateway and `kyubi-lease` hold no protocol code: the
gateway runs the pinned witness package over the lease frame contract, as it runs write
drivers.

**Problem (N02).** Today the takeover seals a higher fencing number in the standby's own
files, and each write package keeps its own fence file. If the old primary is cut off, its
folder never sees the new number, so both boxes can write. A higher number on one disk does not
exclude the other box.

**Decision (owner).** A warm standby holds a **lease**. A **witness** that both boxes reach
settles a split. The default witness is **Kyubi's own broker with the lease built in, on a
third machine** (a small Pi); a **Kubernetes Lease** is the second, when the boxes run in a
cluster. Refused: a plain or third-party MQTT broker, and a witness on the primary or the
standby (a box refuses to start with that setup and says why). Kyubi is never
Kubernetes-only.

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

## The witness: one interface, two implementations

`read()`, `acquire(holder, ttl)`, `renew(holder, generation, ttl)`. Each is one
compare-and-swap at the witness.

1. **Kyubi's broker** (the default, `kyubi-broker` on a third machine, reached through the
   pinned `kyubi-broker-witness` package: its SHA-256 is checked before every start, each
   call is bounded, and a slow, killed or contract-breaking package is stopped and the call
   fails, so the box stops writing when its lease runs out). The lease is a service
   on its `$kyubi/lease/<name>` topics: a box publishes a request with its own answer topic as
   the response topic, and the broker answers there and keeps the state retained. The swap is
   the broker's own lock. A box may ask only as its own user. A new tenure's generation is
   written to disk before it is granted, and a restarted broker gives no lease until the
   longest could have run out. The box checks that the broker says it keeps leases (a CONNACK
   user property): a plain or third-party MQTT broker has no compare-and-swap (a retained
   message is last-writer-wins) and is refused.
2. **Kubernetes Lease** (`coordination.k8s.io/v1`). The swap is on `resourceVersion`, the
   generation is `leaseTransitions`. The API server does not judge expiry, so a box takes a
   lease only after it has itself seen it unchanged for its length plus the drift allowance
   (no clocks are compared).

## The proof (as built)

`crates/kyubi-broker/tests/it/partition.rs` (broker witness) and
`crates/kyubi-lease/tests/it/partition.rs` (Kubernetes Lease against a fake API server with a
`resourceVersion` compare-and-swap). In each, two boxes run the gateway's lease keeper and a
writer, each with its own folder and its own TCP link to the witness. They write to one
disposable target that keeps the highest fencing number on its own disk.

- **Partition.** Box A's link is cut by dropping the proxy's connections, and a person hands
  over. A's last write comes 1.6 to 1.75 s after the cut (ttl - margin = 2.2 s). B's first
  write comes 3.6 s (broker) or 4.5 s (Kubernetes) after it, and every write carries its
  tenure.
- **Witness down** (broker stopped, or the API server answering 503). The last write comes
  within 1.6 to 1.7 s, and none after.
- **Restart.** A replayed request with the old number is refused, also by a restarted target.
  The restarted old primary does not write. After a broker restart, B holds a new tenure (3),
  and a number below it is refused once B has written.
- **Refused at start.** A margin that breaks the rule for the longest write, a witness on
  either box, two witnesses, or none.

### With real processes

`crates/kyubi-gateway/tests/it/lease_walk.rs` runs the same walk with two `kyubi-gateway`
processes, each with its own state folder and installed packages. The broker runs as its own
`kyubi-broker` process, and each box reaches it through the pinned `kyubi-broker-witness`
package and its own TCP proxy on the machine's network address. The target is a device that
timestamps each command and notes which box (Sparkplug node) sent it. The test builds the
broker binaries from the checkout. It needs no namespaces, so it runs on Linux, macOS and
Windows.

The walk was run 8 times (ttl 3 s, margin 0.8 s, longest write 0.4 s), all passed:

- **Handover.** A's last write landed 1186 to 1304 ms after the cut. B's first landed
  3593 to 3603 ms after it, a gap of 2289 to 2408 ms. A always wrote before B, and the writers
  never interleaved.
- **Witness down** (broker process killed). The last write landed 1181 to 1200 ms after, and
  none in the 3.8 s that followed. After the broker restarted, B's next write landed 3.4 to
  4.6 s later.
- **Restart and replay.** A was killed while holding a pending request, its link was rejoined,
  and it restarted (B holds the lease). The same request and its approval were sent again. A
  refused it ("not sent: this box does not hold the site's lease") about 0.6 s later, and A
  wrote nothing after its restart.

The walk found a gap that the in-process proof could not: the gateway never created a
point's driver state folder, so a package could not keep its fencing number and refused every
fenced write. The gateway now creates the folder at start.

**Limits of this proof.** The partition is a cut TCP link, not network namespaces, and all
processes share one machine's clock.
