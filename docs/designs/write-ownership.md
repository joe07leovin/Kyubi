# Writes to a real plant: who owns a point, and how a write proves itself (holes 31, 35, 36)

Status: approved design, revision 4 (2026-11-29), with the approver's conditions folded in.
Builds on the signed approvals of hole 63 (below, and docs/command-gateway.md, "Signed approvals
and the kill switch"). The gateway knows no protocol (WANT 4): every protocol fact here lives in
a write-capable package or in its profile, as data.

## The problems
1. **Two writers on one point.** Nothing stops Kyubi and a supervisory system or an operator
   panel writing the same set point; each overwrites the other, and nobody is told.
2. **A stale writer after a partition.** The lease makes one box the writer, but a write that
   left the old box before it lost the lease can still arrive, and a controller cannot tell an
   old box from the current one.
3. **A read-back that never matches.** A device that rounds or scales a value never confirms
   an exact read-back (hole 35).
4. **A hold nobody can see.** An other-writer hold was a side file: not sealed, not on the
   screen, not replicated (hole 36).

## 1. A write proves itself at the controller: single-request fence forms
A write carries its proof in the same request as its value. A **fence form** is one request
that carries generation, sequence and value together, so the controller sees all of them or
none:

| Form | One request carries | Protocol family |
|---|---|---|
| Register block | one contiguous block: generation, sequence, request id, value | register protocols |
| Method call | one call with generation, sequence, request id and value as its arguments | object and method protocols |
| Session message | one message with the metrics generation, sequence, request id and value | publish/subscribe session protocols |

The controller (its program), or the package where the controller cannot, applies the value
only if `(generation, sequence)` is above the last pair it accepted, **unless it is the same
request id** (an idempotent retry: answered as before, applied once). A point whose package or
profile has no such form is **unfenced** and is said so everywhere (section 4). A fence written
by a separate request before the value is not a fence form: a take-over can fall between them.

## 2. Generation and sequence
- **Generation** comes from the lease witness's own counter. On every take-over the new holder
  asks the witness for `max(witness counter, highest generation sealed in its write log) + 1`;
  the witness keeps it durably before it answers. A generation is never reused, also not after a
  witness reset or a restored log.
- **Sequence** counts up per holder within a generation. Each sequence is sealed in the write
  log before the request leaves, so a restart continues above it and never sends one
  `(generation, sequence)` for two different requests.

## 3. What the controller remembers across its own restart
- **Retentive storage**, declared in the profile (the address or argument holding the last
  accepted pair, kept through power loss): the controller keeps the highest `(gen, seq)` itself.
- **Otherwise, re-seed.** The profile names a restart signal (a boot counter or an uptime
  value). When it shows a restart, only the current lease holder re-seeds the controller with
  its pair, after confirming with the witness that it still holds the lease. Until then every
  write to that controller is refused.
- **No restart signal** in the profile: the point is unfenced.

## 4. Unfenced points: a bounded window, said out loud
For an unfenced point the box sends only while it holds the lease. The window in which an old
box's write can still land is bounded by the lease's **monotonic** clock (never wall time), a
**skew** term for the witness's clock, and a **socket deadline with cancel** (at the deadline the
request is abandoned and the connection closed). All three are settings, refused at start when
they break the lease's margin rule. What remains (a request already in the controller's buffer
when the socket closes) is marked **"assumed"** on the receipt and on the screen, never
"proven". The window lasts **until the new holder's first write or re-seed** of that point; the
receipt and the screen say so.

## 5. One neutral contract, forms in the packages
- The write request a package receives carries **generation, sequence and request id** beside
  the value. The gateway fills them in and knows nothing of how they travel.
- Each write-capable package declares, per point, its fence form or `unfenced`, from its
  profile (data: addresses, argument order, metric names, retentive address, restart signal).
- **One contract test** in the shared suite, passed by every write-capable package: the pair is
  carried in the one request; a stale pair is refused; a duplicate request id is answered
  idempotently and applied once; an unfenced point declares itself unfenced.

## 6. Compare before write
The value the person approved against must still be there when the write leaves. The
observation used is at most the point's **max observation age** (a setting per point) plus the
send time; when it is older, the point is read fresh first. Where the protocol offers a
conditional write (write only if the current value is X), the package uses it, so the
comparison happens at the controller.

## 7. One tolerance per point (hole 35)
Each point has one tolerance, derived from its datatype, scale and deadband (a setting may
tighten it, never loosen it past the deadband). The same tolerance decides compare-before-write,
the other-writer check and the read-back. A deadband hides changes smaller than itself: a change
inside it is neither another writer nor a failed read-back, and the screen states the deadband
beside the point.

## 8. Who owns a point
Each point names its owner in the **signed policy**:
- `kyubi`: only Kyubi writes it.
- `other-writer`: another system writes it; Kyubi never does.
- `handshake`: Kyubi writes only while a **permissive** signal (its address is data) is true,
  read within the same age window as section 6. A permissive that drops during a write cancels
  the write where the protocol can; otherwise the drop is recorded on the receipt.

**Declared behaviours** (clamp, ramp, tracking, with their bounds as data on the point) are the
controller's own logic, not other writers: a value moving within them is expected. A value that
differs from Kyubi's while Kyubi's own command is in flight, and lies outside those behaviours,
is **another writer**.

## 9. Holds and release
Another writer on a `kyubi` or `handshake` point **holds** it: its writes are refused with the
reason. The screen shows both values (Kyubi's and the other's) and when. Release is **one signed
approval** by the role the hole-63 policy names for the point's target class (the two-person
rule is data there, so a class may need two people). The release is sealed as an **ownership
record**. A policy change withdraws pending releases; sealed ownership records stay valid unless
the point's owner changes.

## 10. Everything in the write log
Holds, releases and unfenced writes are sealed write-log records (hole 36), replicated to the
standby with the rest of the log. The standby checks each record against its **original
signature** (the release's assertion under the policy then in force), not only the hash chain.
There is no side file.

## 11. Tests
- Old primary and new standby in the same window: the old box's write is refused once the new
  holder has written (or re-seeded) the point.
- A delayed duplicate arriving after a newer write: refused. A repeat of the newest request:
  idempotent, applied once.
- Controller restart: refused until the lease holder re-seeds; a box without the lease cannot.
- Unfenced receipts say "assumed" and name the window.
- Observation age: an older reading forces a fresh read before the write.
- Tolerance: a rounded read-back confirms; a change inside the deadband is no other writer.
- Tracking and clamp within their bounds are not flagged; a supervisory write during Kyubi's
  command is flagged and holds the point.
- A hold survives a take-over (the standby replays the sealed record).
- A signed release frees the point; an unsigned or wrong-role release is refused.
- Rules 14: a flood of holds is bounded and loses nothing; a malformed generation, a lower
  generation and an oversized request id are refused, never a crash.
- One simulator test per fence form.
- **Commissioning:** for each fenced point, one deliberately stale write must be refused by the
  controller before the point takes writes; the result is sealed.

## Build order
1. Contract, fence forms in the packages, the shared contract test.
2. Gateway: generation from the witness, sealed sequence, owner per point, compare-before-write
   with the age window, one tolerance, other-writer holds sealed in the log.
3. Screen and signed release.

## What already existed
A write goes only to a target on the signed allowlist (each with range, step and rate limits);
a fresh good reading is required; signed approvals and the two-person rule (hole 63); a kill
switch; one command per target at a time; the write counts only after a read-back; the
simulator profile is loopback only. The package side kept the highest generation seen in its
own state folder: that protects one package process, not the controller, and section 1
replaces it.

## Who may approve: signed approvals (hole 63, 2026-11-29)
An approval was an unsigned inbox file naming its approver; anything that could write the
folder could approve. Now every approval, refusal, person's request and kill-switch clear is a
signature from a security key named in the signed approval policy, checked by the gateway
(docs/command-gateway.md, "Signed approvals and the kill switch"). The re-check at send sits
beside compare-before-write: a command approved under a policy that has since changed, or by
someone whose key or role was withdrawn, is cancelled (`ApprovalWithdrawn`) and approved again.

Built (main-work/hole-63, gateway piece): the policy chain sealed in the write log, assertion
and registration checks with `ring` and a bounded CBOR reader, the signed request digest, the
two-person rule as data, replay by command id, withdrawal at send, the kill switch derived from
sealed records (engage free, clear signed and bound to the engage it clears), recovery by the
derived recovery key, rate-limited. Tested with a software security key: forged approval,
other value, stranger's key, replay, revoked between approval and send, forged request, MQTT
approval, policy rollback, tampered policy, recovery, replayed clear after a new engage, and the
standby refusing another box's signature.

Review fixes (same piece): each trust record is checked and sealed in one step under the write
log's lock, and the check at send and the claim of the send are one step too, so a policy saved
meanwhile refuses the record or withdraws the approval instead of sealing something the next
start cannot believe; a record that still fails replay is set aside with its reason and only
what it decided is lost (a failed policy record blocks writes). An approval is bound to its
sealed request at the seal and at replay. A recovery may change only the admin, its first use is
rate-limited too, the wait follows the log's own clock, and writes stay blocked until an admin
confirms the enrolled key's fingerprint. The front door's countersignature counts once per
command; a person may sign again under a new policy; clears start again after a policy change;
an engage is named with its log position. Trust on first use is pinned outside the write log
(`<write_dir>.policies/approval-root`): a reset log refuses a new first policy while the pin
exists; the pin is only as safe as that folder's owner-only permissions.

Assumed, not proven by the gateway: the key signs the digest the front door hands the browser,
so the person approves what they saw only if the front door shows that digest beside the facts
it stands for (front door piece). User present, user verified and "not synced" are the
authenticator's own claims; registration takes "none" attestation, so no maker vouches for the
key.

Built (front door piece, main-work/hole-63): who may ask and approve read from the trust the
gateway sealed; the review-then-sign step in the browser (the facts in plain words beside the
digest the key signs, PIN required, refused on an IP address); key registration as a policy
change admins sign; first-admin enrolment with the recovery key and the fingerprint confirmed;
the kill-switch clear and the recovery band; `kyubi first-run site-name` with a local authority
(docs/command-gateway.md, "The front door's part"; tutorial 053).

## Built (main-work/hole-31)
Gateway piece (2): the witness's generation with the write log's floor (`max(counter, floor) + 1`,
kept before the answer; a grant at or below the floor refused) sealed as a `Tenure` record before
the first request under it; owners and declared behaviours in the signed approval policy, every
point named or the gateway does not start; in the send step, under the write log's lock with the
approval re-check: hold, permissive, compare before write (a fresh read when the reading is older
than the age window); one tolerance per point shared by read-back (`ConfirmedWithin` seals it),
compare before write and the other-writer check; `Held`, `ReleaseSigned`, `Unfenced` and
`Reseeded` trust records in the write log, each checked again at replay against its own
signature under the policy then in force; the other box's log copy (`peer_write_log`) read and
checked the same way at start and at every new tenure, its holds and highest generation carried
over. Screen piece (3): the Writes screen shows each hold with both values, when and where the
other value was read, and who released it so far; the release is one signed approval per person
of the point's class (the class's approver count is the two-person rule), handed to the gateway
as the `release` action. Documented in docs/command-gateway.md; tutorial 054.

Built (piece 4, main-work/hole-31): commissioning (section 11): a fenced point takes no write
until an approver of its class has signed its commissioning; the gateway writes the value the
point holds under its own pair, then under a deliberately stale pair past the package's own
check; the controller's `Refused(Stale)` is sealed as proven, a stale write taken (or refused
without a reason) as not proven, and such a point's writes go as unfenced, assumed. The result is
on the Writes screen beside the point, with a Commission button. A controller's refusal is said
in neutral words (`Refused(Stale)`, `Refused(Moved)`). Conditional write (section 6), declared in
the profile as data: the register block carries the expected value and the tolerance, the program
writes only while the point holds it (`Refused(Moved)` otherwise), and the gateway fills the
condition from the reading the approval was judged against; the session-message and method-call
forms declare none. Proven through the standby import: the copy `kyubi replica import` writes is
read by `peer_write_log`, and a hold, a commissioning and a newer generation the other box sealed
after one import reach the standby at the next (`peer::tests`). Commissioning results carry over
like holds.

Assumed, not proven: the link runs `kyubi replica import` often enough. A record the other box
sealed after its last acknowledged head, or after the last import, reaches this box at the next
import and is carried at the next tenure or start; a take-over between the two does not see it. A
form whose refusal carries no reason (session message, method call) can only be commissioned as
not proven; its points' writes stay assumed.
