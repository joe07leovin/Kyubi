# Who owns a point: holds, releases and writes that prove themselves

Think of a shared car with a logbook. Only the person whose name is in the logbook for today may
drive it, every trip is written down before the car leaves, and if someone else moved the car
overnight the next driver finds a note on the wheel: "moved by someone else, check with the
owner before you drive". Kyubi's writes work the same way. Each point names who writes it (Kyubi,
another system, or Kyubi only while the machine allows it). Before a write leaves, the box seals
which tenure it writes under, so an old box can never be mistaken for the current one. When
another writer changes a point Kyubi owns, the point is **held**: Kyubi sends nothing to it until
an approver looks at both values and releases it with their own security key.

A controller that cannot check a write's proof itself is **unfenced**: its writes go only while
this box holds the site's lease, and the receipt says the result is *assumed*, not proven, with
the window in which an older box's write could still land.

Only simulators and test fixtures are used here. Nothing writes to a plant device.

## Try it: the tenure is never reused

```
cargo test -p kyubi-lease --lib -- floor already_written
```

Expect `test result: ok. 2 passed`. A witness that was reset still gives the next tenure above
the highest one this box's write log wrote under, and a witness that hands out an old number
again is not believed: nothing is written under it.

## Try it: holds, releases and the record of who owns what

```
cargo test -p kyubi-security --lib -- generation_is_never another_writer two_people unfenced_write rebuilt_from owner_with
```

Expect `test result: ok. 6 passed`. Among them: another writer holds a point once (a flood of
other writes seals nothing more); a release by a stranger's key, by someone who may not approve
the point, or for another hold, is refused; a point whose class needs two people needs two
releases, and a change of who may approve withdraws a release signed so far; a standby that
replays the same records believes exactly the same.

## Try it: the gateway's checks before a write leaves

```
cargo test -p kyubi-gateway --bin kyubi-gateway -- ownership:: peer:: held_point
```

Expect `test result: ok. 10 passed` (the first run builds `kyubi` for the standby import). Among
them: a supervisory write during Kyubi's own command is
another writer, a clamp, a ramp or the set point tracking the process value within their bounds
are not; a change inside the point's tolerance is no other writer; a handshake's permissive must
be true and fresh; an approved write is cancelled when the point is held or its value moved since
the approval; the box that takes over carries the other box's hold, once.

## Try it: a rounded read-back confirms

```
cargo test -p kyubi-command --test main -- execution::rounded
```

Expect `test result: ok. 1 passed`: a device that keeps one count less than it was sent confirms
within the point's tolerance, and the tolerance is sealed with the confirmation.

## Try it: the Writes screen

```
cd web && npm ci && npx vitest run src/features/site/Writes.test.tsx
```

Expect `Tests  11 passed`. On Site, Writes, a held point shows in a panel *Held: another writer
moved these points*: Kyubi's value, *Value another writer left*, when and where it was read, and
*Released by nobody yet · 2 needed*. **Release this point** (for an approver of the point) shows
what the key signs: *Release speed: Kyubi may write it again*, both values and when; one touch.
Someone the policy does not let release it reads *An approver of this point releases it with their
security key.* Each writable point says who writes it and, when it has one, its deadband
(*changes under 0.5 are not reported*).

## Try it: commissioning, and a write only while the point holds its value

```
cargo test -p native-modbus-write --test main -- fence::
cargo test -p kyubi-gateway --test main -- commission_walk::
```

Expect `test result: ok. 7 passed` and then `ok. 1 passed`. The walk runs the gateway with two
Modbus PLCs. A write to a fenced point before it is commissioned ends *cancelled: ...
NotCommissioned*. An unsigned commissioning, or one by the admin (who approves no class), is
refused. Commissioned by an approver, the gateway writes the value each point holds twice, the
second time deliberately stale: the good PLC refuses it and the gateway prints
`{"commission":"speed","result":"proven",...}`; the faulty PLC takes it and the gateway prints
`"result":"not_proven"`, and that point's next write carries `"proof": {"kind": "assumed", ...}`
naming the commissioning. Then someone at the panel moves the proven point behind the gateway's
back: the next write is refused by the PLC itself, *the point no longer holds the value it was
approved against (conditional write)*.

On the Writes screen each commissioned point says *Fence proven: its controller refused a
deliberately stale write (bea, 10:42)* or *Fence not proven, its writes are sent as assumed: ...*;
an approver of the point sees **Commission**, which shows *Commission speed: Kyubi writes the value
it holds twice, once deliberately stale; its controller must refuse that one* for one touch of
their key.

## Try it: the standby's copy stays current

```
cargo test -p kyubi-gateway --bin kyubi-gateway -- standby_import
```

Expect `test result: ok. 1 passed` (the first run builds `kyubi`). Box A's write log is copied
with `kyubi replica import`, as the link does; a hold, a commissioning and a newer generation A
seals afterwards are not in the copy until the next import, and then the standby carries all
three, once.

## What you see when it goes wrong

- A write ends *cancelled: checked again before sending, it failed: PointHeld*: the point is
  held; release it first.
- *... failed: ValueMoved*: the value changed since the approval was given; ask again against the
  value there now.
- *... failed: PermissiveOff*: the machine does not allow writes now (or its permissive was not
  read recently enough).
- *... failed: OtherWriterOwns*: another system writes this point; Kyubi never does.
- The gateway does not start: *point ... names no owner in the signed approval policy*: an admin
  names the owner of every point in the next version of who may approve writes.
- A receipt with `"proof": {"kind": "assumed", ...}`: the point has no way to prove a write at
  the controller; the words say for how long an older box's write could still land.
- *... failed: NotCommissioned*: the point is fenced and nobody has commissioned it yet; an
  approver of the point presses **Commission**.
- `"result":"not_done"` with *no fresh good reading of the point*, *a write to the point is on its
  way* or *this box does not hold the site's lease*: nothing was sent; commission again when it
  can write.
- *controller restarted; not re-seeded: the witness did not confirm this box holds the lease*:
  only the box the witness confirms re-seeds a controller that forgot its last write; ask again
  once this box holds the lease.
