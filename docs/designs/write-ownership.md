# Writes to a real plant: row 31 (technical design, 2026-11-29)

Status: design. Today's write path is, in its own words (docs/command-gateway.md), "a loopback
simulator profile, not a plant-write release". This is what a pilot write needs.

## The gaps
1. **Two writers on one setpoint.** Nothing stops Kyubi and a SCADA (or an operator panel)
   writing the same tag. Each would overwrite the other.
2. **A stale writer after a partition.** The lease makes one Kyubi box the writer, but a PLC
   cannot tell an old writer from the current one.
3. **Production write path.** Secured writer identities, TLS, distributed fencing and power
   loss are listed as separate work.

## Decisions
1. **Tag ownership is data, signed with the site.** Each writable tag names its owner:
   `kyubi`, `scada`, `operator`, or `shared-with-handshake`. Default: not writable. Kyubi
   proposes from what it sees (a tag another system writes is never proposed as Kyubi's); a
   person signs. The gateway refuses a write to a tag Kyubi does not own, with the reason.
2. **Before every write, Kyubi checks the tag has not been changed by anyone else** since the
   value the person approved against (compare-before-write). If it changed, the write is
   refused and goes back to the person with both values.
3. **Fencing reaches the plant where the protocol allows.** The lease generation is written
   with the command (an OPC UA method argument, a handshake register next to the setpoint, a
   Sparkplug command metric) and checked by the PLC program or the SCADA logic; where a
   protocol cannot carry it, the tag must be `kyubi`-owned and the box must hold the lease at
   send time, and the write records that it was unfenced.
4. **Every write ends in a receipt read back from the plant** (the value seen after the write),
   sealed with the approval; no receipt within the bound is a fault, never assumed success.
5. **The production profile** (TLS, writer identity per box, no anonymous sessions) is the only
   profile allowed off loopback; the simulator profile refuses a non-loopback address.

## State (2026-11-29 night)
What already existed, read in the code: a write goes only to a target on the signed allowlist
(each target exact, with range, step and rate limits); a fresh, good reading is required; a
second person approves (never the requester); a kill switch; one command per target at a time;
the write counts only when a read-back shows the value (else it stays awaiting read-back); the
simulator profile is loopback only. So decision 1's "default not writable, Kyubi's tags signed"
is the allowlist, and decision 4 is the read-back.

Built tonight (main-work/write-ownership, in the queue): **compare before write** (decision 2).
A write is sent only if the target still holds the value it was approved against; another
writer in between cancels it with `ChangedSinceApproval` and the person decides again. Tested.

Still to build: an **other-writer detector** (a reading of a Kyubi-owned target changing while
Kyubi has no command in flight marks it contended and blocks writes until a person re-signs
ownership); **fencing to the PLC** per protocol (decision 3); the **production profile** (TLS,
per-box writer identity; decision 5).

## Tests
- A write to a `scada`-owned or unowned tag is refused with its reason.
- Another system changes the tag between approval and send: refused, returned to the person.
- A box that lost the lease (partition) cannot send; its generation is refused where fenced.
- No read-back within the bound: the write is a fault on the screen, not a success.
- The simulator profile refuses a plant address.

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
