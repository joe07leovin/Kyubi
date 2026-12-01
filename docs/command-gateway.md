# Audited simulator return path

Implemented and rehearsed on macOS, 2026-11-03, against the existing Docker
`mcr.microsoft.com/iotedge/opc-plc` simulator. The existing collector remains
read-only. Device writes require the separate opt-in `kyubi-gateway` process.

```text
consumer → MQTT request → gateway → write WAL: request → independent approval
                                         → attempt/target claim → OPC UA Write
normal Source ← simulator → raw WAL → Kyubi Host → MQTT consumer
                                └→ gateway → write WAL: confirmed → MQTT result
```

A server acceptance is **AwaitingReadback**, never Confirmed. Confirmation cites
a newer, fresh, Good native Int16 reading from the normal raw WAL for the exact
channel/value. This is observed agreement, not proof of physical actuation or
causation when another writer can touch the point.

## Reviewed native driver operating settings

In `kyubi open`, F1 **Shift+P** lists **Native OPC UA command driver** alongside
the other registered component owners. Edit its declared limits, Enter to check,
Ctrl+R to review and `y` to save. This checks settings only: it does not open a
device session, grant writes, approve a command or attest gateway activation.
The common settings-file export/review/confirm action is equivalent:

```text
kyubi workspace settings export --owner kyubi-opcua-write-native --out driver.toml
kyubi workspace settings apply driver.toml
kyubi workspace settings apply driver.toml --confirm <printed-settings-review>
```

Both interfaces use the same validation, exact-byte review and workspace revision
checks. The base configuration stays unchanged. The owner declares SDK array,
string, byte-string, chunk-count, sent/received chunk, message-size, channel lease,
session lease and service-request limits using the existing shared native SDK
schema. Publish-only settings are omitted because this driver makes one attempt
without a subscription. Best-effort disconnect has its own millisecond setting.
The outer command deadline still bounds SDK work and cleanup; increasing either
limit cannot extend an approval or authorize a retry. Defaults/ranges/help are
owned by `kyubi-opcua-common/src/{native-sdk-policy,write-settings}.toml`;
historical absent policy retains frozen compatibility assets.

Restart the **separate gateway**, selecting the exact reviewed workspace:

```text
kyubi-gateway --config gateway.toml --settings-database <state>/settings.db --workspace-config channels.toml --workspace-store <state>/mapping.csv --describe
kyubi-gateway --config gateway.toml --settings-database <state>/settings.db --workspace-config channels.toml --workspace-store <state>/mapping.csv
```

Use the same collector ID in the gateway and collector configuration. Paths are
explicit: no store-location guessing, background repair or alternative settings
database is introduced. The gateway verifies the existing mapping/rules/collection
digest against the acknowledged mapping-history WAL, checks the base configuration
and collector identity, and pins the requested owner policy at startup. Missing,
modified, unsealed, pending or stale workspace evidence refuses startup. Recover
an interrupted import through Kyubi, then review/retry. Workspace input admission
uses the selected `runtime.runtime_input_max_bytes`; increase it through the
existing reviewed settings action when a legitimate bundle exceeds that budget.

`--describe` is an explicit diagnostic: it reports the captured bundle/revision,
effective driver limits and command-policy digest without opening a device or
write WAL. Selected policy and revision are bound into the authorization digest
and policy archive; approvals for the previous digest do not become approvals for
the new one. The running gateway retains its captured policy after another F1
save. Collector activation does not attest gateway activation. Launches without
workspace selection preserve the previous policy bytes/digest and frozen driver
behavior. Production credentials/fencing and manual hardware qualification remain
separate from this simulator-only operating-settings workflow.

## Run the isolated rehearsal

Prerequisites: Rust toolchain from the repository, Python 3.11+, Docker and local
Mosquitto tools (`mosquitto`, `mosquitto_passwd`, `mosquitto_pub`, `mosquitto_sub`).
Start the existing simulator on loopback port 50000. If it already runs, reuse it;
do not create a second container on the same port. For a new simulator:

```sh
docker run -d --name kyubi-return-plc -p 127.0.0.1:50000:50000 \
  mcr.microsoft.com/iotedge/opc-plc
cargo build -p kyubi-bin -p kyubi-gateway
cargo build -p kyubi-security --features test-support --example demo_policy
python3 tools/command-demo/rehearse.py "$HOME/kyubi-return-rehearsal" \
  --binary target/debug/kyubi --gateway target/debug/kyubi-gateway
```

The output folder must be new. The script owns a separate authenticated broker
on an available loopback port, collector and gateway. **Requests only:** an approval is a
person's security-key signature, made in the browser and carried by the screens' inbox, and a
broker message can only ask. The demo's signed approval policy (`demo_policy`, a test-support
example) lets the two consumers ask without a key and is signed by a throwaway software key that
is forgotten at once, so nothing in the rehearsal can approve or clear the kill switch. The
script seals two requests as Pending, shows an unsigned MQTT approval refused with nothing
written, retries the original ID, rejects a live retained request, and verifies both WAL chains and saves `audit.txt`, `messages.json`, verification
results and process logs. It never stops existing brokers or the simulator.
If interrupted after a write, inspect the audit and restore through the gateway;
cleanup is not an assurance of restoration after abrupt termination.

## Interactive walkthrough

Prepare a new folder, leaving the repository and previous demo state intact:

```sh
python3 tools/command-demo/prepare.py "$HOME/kyubi-return-demo"
```

In separate terminals, from the repository root:

```sh
mosquitto -c "$HOME/kyubi-return-demo/mosquitto.conf" -v
```

```sh
. "$HOME/kyubi-return-demo/env.sh"
target/debug/kyubi --config "$HOME/kyubi-return-demo/channels.toml" run
```

```sh
. "$HOME/kyubi-return-demo/env.sh"
target/debug/kyubi-gateway --config "$HOME/kyubi-return-demo/gateway.toml"
```

Watch values and correlated results:

```sh
python3 tools/command-demo/client.py "$HOME/kyubi-return-demo" watch --as observer
```

Read the current value first. Choose a change within 100 native Int16 units and
request it with a unique ID; the example assumes the initial value is 20846. The `approve`
step only shows the refusal: over MQTT an approval carries no signature (approving is Site,
Writes, with a security key, on a site with the screens' inbox):

```sh
python3 tools/command-demo/client.py "$HOME/kyubi-return-demo" request \
  --as consumer-a --value 20847 --id demo-1
python3 tools/command-demo/client.py "$HOME/kyubi-return-demo" approve \
  --as operator-b --id demo-1
```

Expect Pending, then the approval refused. (Through the screens with a key: Pending →
Executing → AwaitingReadback → Confirmed.) Approval must arrive
within 30 seconds of request issue. Repeating the same request command reuses
its saved issue/expiry times and durable receipt; it never creates a second
attempt. Changed intent needs a new ID. Observe, then restore the original value
with a new request and independent approval. `watch` reads broker ACLs for the
chosen actor; observer sees all demo results and telemetry.

The static simulator point only emits on change. Its baseline ages out after
60 seconds without a new reading, and writes then refuse safely. Restarting the
read-only collector obtains a fresh baseline for this demonstration; a reusable
normal-source refresh capability is still needed for long-idle static points.
No restart is required between the successful changing-value commands.

Stop the gateway and collector with Ctrl+C. Inspect both histories:

```sh
target/debug/kyubi --config "$HOME/kyubi-return-demo/channels.toml" \
  read --log "$HOME/kyubi-return-demo/state/write" --last 30
target/debug/kyubi --config "$HOME/kyubi-return-demo/channels.toml" \
  verify --log "$HOME/kyubi-return-demo/state/write"
```

`state/raw` holds readings; `state/write` holds commands using the **same WAL
engine**, independent chains and writer locks. `state/write.policies/<digest>.json`
archives the normalized policy/configuration before commands can execute. It
contains credential references, not passwords. `credentials.json`, `env.sh` and
`passwd` contain local demo secrets; keep them private and out of Git.

## Shared boundaries and recovery

| Component | Responsibility |
|---|---|
| core command/execution types | Pure review, identities, bounds and canonical audit records; no runtime or protocol I/O. |
| `kyubi-command` | LogStore-backed dedupe, lifecycle, per-target ownership and replay; only core/thiserror dependencies. |
| `kyubi-command-mqtt` | MQTT5 intake/result transport; preserves retained flags and resubscribes on reconnect. |
| `kyubi-opcua-common` | Canonical address and namespace resolution shared by read/write adapters; native types only. |
| `kyubi-opcua-write` | One bounded native Int16 Write in its independently owned session; no approvals, WAL or MQTT. |
| gateway composition root | Configuration, ACL-bound actors, live guards, bounded workers, WAL wiring, raw evidence and results. |

There is one authoritative gateway for each controlled target. Different IDs
competing for a claimed target receive a sealed TargetBusy refusal. Acceptance
and uncertainty retain the claim; a timeout never frees it. Replay restores
outstanding execution intents as Uncertain and never resends them. A later
fresh matching normal-source reading can reconcile the claim. There is no
manual force-release or distributed fencing in this profile. Historical
approval alone is data, never an execution permit.

There are 1–64 allowlisted targets, the people the signed approval policy names,
10,000 retained command IDs without eviction, 64 inbound deliveries and one
worker queue slot per target. Intake is limited to 20 messages/second/principal;
dispatch review allows at most 10/second/gateway and 4/second/target. Excess is
refused and audited, not queued for later actuation. Audit operations hold a
shared mutex; network operations never hold it. A slow native attempt therefore
does not hold the coordinator hostage. Audit failure intentionally stops new
writes across the gateway; the collector is a different process.

Native attempts are bounded by configured 1–30,000 ms, clamped to request expiry;
the demo uses 5 seconds. Confirmation has its own 1–30,000 ms budget after the
maximum write window, then becomes Uncertain. SIGINT/SIGTERM stop intake and let
owned bounded workers finish, close the audit WAL and leave outstanding claims
for replay. Filesystem flush latency is not a real-time shutdown guarantee.

## Fence forms: a write proves itself at the controller (write-v2, hole 31)

Every write a package receives carries the sending box's **generation** (the lease's, or the
fence file's, 0 without either) and **sequence** (the write log position of the sealed send
claim, so no two requests of one box carry one pair), beside the command id. When a package
opens a point it declares, from the point's settings, its **fence form** or that the point is
**unfenced** (with the reason); the gateway knows no form.

- **Package side, every package** (`kyubi-write-process`): the last pair, request and outcome
  are kept in the point's state folder (`fence`). A pair below the last, or the last pair for
  another request, is `NotSent(Fenced)`; the last request again is answered as before and not
  sent twice. A fence that cannot be kept refuses the write; one that cannot be read refuses the
  driver. This guards one box only.
- **Controller side, a fence form**: one request carries the pair, the request (a 64-bit tag of
  the command id) and the value, and the controller's own logic applies the value only above the
  pair it keeps. Register block (`fence_form = "register-block"`: generation, sequence and
  request in 12 holding registers at `fence_block`, then the value, in one FC16; the program's
  status at `fence_status` is read back, a refusal is `Refused(Stale)`); session message (three
  more metrics in the same command message, named per point; the broker's acknowledgement says
  delivered, the read-back says applied); method call (`[opcua_write_fence]`: one Call whose
  arguments are generation, sequence, request and value).
- **Restart**: a controller declared `retentive` keeps its pair. One declared `reseed` names a
  restart signal (a start counter); a package that sees it change, or never saw it, answers
  `NotSent(Reseed)` and sends nothing until the lease holder re-seeds it (a block with request 0
  and no value). Without a restart signal the point is unfenced.
- Every package passes the one shared fence contract (`kyubi_write_process::contract`): carried
  in one request, stale refused, duplicate applied once, restart, unfenced declared, and the
  commissioning case (`stale_refused`: a stale write sent past the package's own check reaches the
  controller, which refuses it in words: `Refused(Stale)`).
- **A controller's refusal in words.** `Refused(Stale)` (the pair) and `Refused(Moved)` (a
  conditional write's value) are neutral outcomes, kept in the write log as status 0x100 and 0x101
  (above every one-byte protocol code). A form that cannot say why (a status code only, or a
  broker's acknowledgement) answers `Rejected(code)` or `Accepted`.
- **Conditional write** (write-ownership.md, 6), where the profile declares one: the package's
  open answer says `conditional`, and every write then carries the value it was approved against
  and the point's one tolerance (`expect`). The register block offers it (`fence_conditional =
  "yes"`): the block carries the expected value and the tolerance (an `f64`, 4 registers) before
  the value; the program applies the value only while the point holds the expected one, and a 13th
  status register says why it refused (1 the pair, 2 the value). Other forms declare none.

## Who owns a point, at the gateway (hole 31, gateway piece)

- **Generation.** A new tenure asks the witness for `max(witness counter, floor) + 1`, where the
  floor is the highest generation this box's write log (and the other box's copy, below) sealed;
  the broker and the Kubernetes Lease keep it before they answer. Before the first request under
  a generation leaves, a `Tenure` record seals it; a grant at or below the floor is refused, never
  written with. A generation is never reused, also not after a witness reset or a restored log.
- **Sequence** is the position of the sealed send claim (unchanged); a re-seed's sequence is the
  position of its own sealed `Reseeded` record.
- **Owner per point** is in the signed approval policy (`owners`): `kyubi`, `other_writer` or
  `handshake { permissive, age_ms, on_drop }`, with declared behaviours (`clamp`, `ramp`,
  `tracking`, bounds in the point's own value). The gateway refuses to start while a point names
  no owner. A point another writer owns is never written (`OtherWriterOwns`).
- **Checked in the send step**, under the write log's lock with the approval re-check: the point
  is not held (`PointHeld`); a handshake's permissive was read within its age window and is true
  (`PermissiveOff`); compare before write: the value the approval was judged against is still
  there within the point's tolerance (`ValueMoved`). A reading older than the point's age window
  is read fresh from the source log first. Each refusal cancels the approved write, sealed.
- **One tolerance per point** (hole 35): the largest of what the datatype resolves, the device's
  `resolution` and the source's `deadband`; `readback_tolerance` may tighten it. The read-back,
  compare before write and the other-writer check all use it; a read-back inside it but not exact
  is sealed `ConfirmedWithin` with the tolerance, so replay checks the same rule.
- **Another writer.** Each new reading of a point Kyubi writes is judged once: none of Kyubi's
  values (the baseline and target while its own command is on its way, the last value read back
  otherwise) and outside every declared behaviour is another writer, and the point is **held**: a
  `Held` record with both values, when and where the other value was read. One hold per point:
  a flood of other writes seals nothing more. While a command's outcome is uncertain nothing is
  judged.
- **Release** is the `release` action: an approver's key over the hold under the policy in force
  (`ReleaseSigned`, an ownership record); a class that needs two people needs two. A policy change
  withdraws releases signed so far; a policy that makes the point another writer's drops the hold.
- **Unfenced points** send only under a held lease. Before the request leaves an `Unfenced`
  record seals the window an older box's write could still land in: the witness's clock drift
  plus the point's socket deadline (both inside the lease margin, refused at start otherwise). At
  the deadline the attempt is abandoned and the package (and its connection) stopped. The receipt
  carries `proof: {kind: "assumed", windowMs, words}`; a fenced point's carries `proven`.
- **Controller restart.** `NotSent(Reseed)` from a package: the gateway asks the witness right
  now; only when it confirms this box holds the lease is a `Reseeded` record sealed and the re-seed
  sent. The refused command is not resent; the person asks again.
- **Commissioning** (write-ownership.md, 11). A fenced point takes no write until it is
  commissioned (`NotCommissioned`). The `commission` action (`{"target": ...}`) is an approver of
  the point's class signing `commission(point, round, approval policy)` (the round counts the
  point's signed commissionings, so a signature is never taken twice, also from a key without a
  counter); it is sealed as it comes in (`CommissionSigned`, in order with the key's other
  signatures). The point's worker then, only
  with the lease held, the kill switch clear, the point not held and free, a fresh good reading
  and (on a handshake point) the permissive on, seals `CommissionStarted` (its position is the
  sequence) and writes the value the point holds twice: under this box's pair, then under a
  deliberately stale one (the generation before, sequence max; `0/position-1` on a box without a
  generation), past the package's own fence. `Refused(Stale)` is **proven**; `Accepted`, or a
  refusal without a reason, is **not proven** and the point's writes are then sent as unfenced
  (`Unfenced` record, `assumed` receipt naming the commissioning). Anything else is sealed as
  not done and changes nothing known. The result is a `Commissioned` record, printed as
  `{"commission": ..., "result": ..., "words": ...}` and in the `ownership` line, and shown on the
  Writes screen beside the point, with a **Commission** button for its approvers.
- **Take-over.** `peer_write_log = { path = "<copy>", edge = "<other box's edge id>" }` names
  the copy `kyubi replica import --from <other box's write log> --to <copy>` keeps (the link runs
  it); it carries what the other box had acknowledged (`ACKED`) at the last import. At start and
  before the first write of every new tenure the copy is read, its chain verified and every trust
  record checked again against its own signatures under the policy then in force there. The copy
  is refused as a whole (logged, nothing carried, this box goes on) unless it is the write log of
  the configured `edge`, its first policy was trusted with the root this box pinned, and the
  policy in force there is the one in force here. A `Tenure` carries no signature, so the copy's
  generations count only up to the highest the witness confirmed to this box (none at start), and
  a `Commissioned` result counts only with its signed and started commissioning in the copy. Its
  highest generation, its holds and its commissioning results are carried into this log
  (`Tenure`, `Held` and `Commissioned` with `copied`), once each. A hold here is never dropped
  because the copy released it. A tenure at or below a generation either log wrote under (only
  this box's own last one is written with again) is given up: no write under it, no renewal, so
  it runs out at the witness for the standby, and a take asks the witness for one above it.
- Each change prints an `ownership` line: the highest generation, the holds and each point's
  commissioning.

## Signed approvals and the kill switch (hole 63)

Nothing on the box can approve a write. The trust root is the admins' own security
keys. The gateway's `approval_policy` file is a signed approval policy (JSON): the
people, their keys (credential id and public key), who may ask, who may approve
which class of points, how many distinct approvers each class needs, the quorum of
admins that signs the next version, the recovery key's public half and the
weaker-tier setting. It is valid only with signatures from that quorum over its
canonical digest. Each version names the previous one's digest; the gateway seals
each version it takes in its write log and takes only exactly the next one, at the
start and whenever the file changes. An unsigned, wrongly signed, older or skipped
policy stops the start (`refusing to start: ...`); a changed file that is not the
next valid version is said once and not taken. The gateway configuration no longer
names requesters or approvers.

- **What is signed.** A request, approval or refusal is a WebAuthn assertion over
  the digest of the sealed request: target, value as sealed, encoding, unit,
  requester, issue and expiry times, command id, the gateway policy digest and the
  approval policy digest. The gateway checks it with `ring`: client data
  `webauthn.get` for the site's https origin over exactly that challenge, the site's
  host name hash, user present and PIN verified, not a synced passkey, the
  signature with the registered ES256 or Ed25519 key, and a counter that must rise
  once it was ever non-zero (a key that always reports 0 is sealed as "no counter").
  User present, user verified and "not synced" (the BE/BS flags) are claims the
  authenticator makes about itself: registration takes "none" attestation, so no
  manufacturer vouches for the key, and the gateway cannot tell a real hardware key
  from software that sets those bits. What the gateway proves is that the key
  registered for that person signed this digest.
  Every verified signature is sealed (`ApprovalTrust` records) before the review it
  allows; a refused one is sealed as a refusal with its reason.
- **The front door is trusted to show what is signed.** The key signs a challenge
  the browser hands it; the browser gets the digest from the front door. The gateway
  computes the digest again from the request it sealed, so a signature over any other
  digest is refused, but the person can only know what they approve if the screen
  shows the facts that digest stands for. That assumes an honest front door: the
  approval screen shows the digest beside the summary it was computed from (front
  door piece), and a compromised front door could still show one summary and ask
  for another digest.
- **Checked and sealed in one step.** Each trust record (a signature, a clear, an
  acknowledgement, a policy version) is checked against the state again right before
  it is appended, under the same lock as the append, so a policy saved meanwhile
  makes it refused, never a sealed record that fails at the next start. An approval
  or refusal is bound to the sealed request: its digest is computed again from that
  request under the policy in force and its point is the request's point, at the seal
  and at every replay, so a signature (even from a key that keeps no counter) cannot
  be moved to another command. A request's own signature is sealed just before the
  request it was checked against; replay does not bind it again (it permits nothing:
  approvals do).
- **A record that fails replay is set aside, not fatal.** A trust record that no
  longer holds when the log is read back is quarantined with its reason (printed
  once, counted on the kill line as `quarantined` and `lastQuarantine`) and only what
  it decided is lost: a signature does not count, a clear does not clear, an
  acknowledgement does not acknowledge. A policy record or an unreadable trust record
  leaves nothing known about the policy, so the trust is `broken` and writes stay
  blocked until the log is restored. A broken hash chain still stops the start.
- **Transports carry, never vouch.** A delivery and an inbox command carry the
  signature (`intake-v2`); an approval without a verified one is refused. The MQTT
  intake carries none, so a broker principal can only ask. Rules and command-line
  tools are `unsigned_requesters` in the signed policy: they may ask, never approve.
- **Two-person rule.** A class needing N approvers waits for N distinct people under
  the policy in force; the requester never counts. The front door's countersignature
  (the weaker tier, where a class allows it) counts at most once per command, never
  as two people.
- **Replay.** The command id is the nonce: a decided command answers a replayed
  approval with its old receipt and nothing new; the same person twice under one
  policy is refused. A signature given under an earlier policy no longer counts, so
  that person may sign again under the new one.
  A standby verifies against its own sealed policy and its own requests, so a
  signature for another box's request is refused there.
- **At send.** With compare-before-write, an approved command still waiting is sent
  only while its approval holds: same approval policy, every approver's key and role
  still in it, no write blocked. The check and the claim of the send are one step
  under the write log's lock, so no policy change falls between them. Otherwise it
  is cancelled as `Rechecked(ApprovalWithdrawn)`.
- **Kill switch from records.** The first start seals an engage. Engaging needs no
  signature: the kill-switch file saying anything but `off` (missing or unreadable
  too), or an `engage-kill` command, seals an engage. Clearing is an admin's signed
  `clear-kill` naming the digest of the engage record in force (as many distinct
  admins as `kill_clear_approvals`); a clear for an earlier engage clears nothing.
  The engage digest covers the record and its position in the log, so two engages
  with the same words are two records. Clear signatures given before a policy change
  start again under the new policy. The file can no longer clear. Hardwired
  emergency stops are outside Kyubi and never wait on it.
- **Recovery.** A recovery policy version is signed by the Ed25519 key derived from
  the site's recovery key (only its public half is in the policy); it enrols exactly
  one admin key (which signs too), sets the quorum to 1 with a sealed reason, and
  changes nothing else: the other people, classes, limits, keys and requesters must
  equal the sealed version, and the new admin asks for and approves nothing. It is
  taken at most once per `recovery.min_interval_ms`, the first one counted from the
  first policy, and only when the gateway clock is not behind the latest time any
  sealed record carries (setting the clock back does not shorten the wait). Until an
  admin acknowledges it, no write goes (`writesBlocked` on the kill line): the
  acknowledgement is an admin key's signature over the recovered policy and the
  enrolled key's fingerprint (`recoveredKey` on the kill line, the same text the
  enrolment screen shows), so the person confirms that key.
- **Trust on first use, once per gateway.** The first version is trusted because its
  own admins signed it. When it is sealed, its admin key fingerprints are pinned in
  `<write_dir>.policies/approval-root`, beside the write log and not in it. While that
  pin exists, a write log with no policy (reset or deleted) refuses to start instead
  of trusting a new first version, and a log whose first policy was trusted with other
  admin keys refuses too. The pin is only as strong as the folder: it must be writable
  by the gateway's own account only (installer sets owner-only permissions); anyone who
  can delete it and the write log can still start over with a new root. Removing the
  pin is the deliberate act that allows a new first use.
- **Names.** Every person and unsigned requester name in the policy must be an actor
  name a review takes (1 to 128 bytes, no control characters), checked when the file
  is read; otherwise the version is refused.

### The front door's part (hole 63, front door piece)

- **Who may do what is read from the sealed log.** The screens follow the gateway's write log
  and rebuild the trust from its `ApprovalTrust` records as the gateway does (a record that does
  not hold is set aside; a policy record that does not hold breaks the trust and the screens
  sign nothing). The gateway settings file names no people; the screens read only its points,
  its write log and its `approval_policy` path.
- **The ceremony.** Ask, approve and refuse are a review, then one touch: the review returns a
  WebAuthn challenge over the digest of the request (for a request, the facts the gateway will
  seal; for an approval or refusal, the request exactly as sealed), the policy's keys for that
  person, and the facts in plain words (what, point, value and unit, who asked, valid until)
  with the digest beside them. The browser calls `navigator.credentials.get` with
  `userVerification: "required"`; the front door checks the signature against the sealed policy
  before it leaves the command in the inbox with the signature (`intake-v2`), and the gateway
  checks it again. An IP address, plain http or another host name is refused in the browser,
  naming the site to open.
- **What the screen can and cannot prove.** A security key signs a digest; it cannot show what
  the digest means. The words on the screen are only as honest as the front door that made
  them. The digest is shown beside the words, and the gateway seals the same digest with the
  signed request (`ApprovalTrust`, `Signed { subject }`), so a person can compare the two
  (`kyubi read` on the write log). A key with a display of its own shows the site, not the facts.
- **Keys.** Settings, Security keys: `navigator.credentials.create` with a cross-platform
  authenticator, `userVerification: "required"`, attestation `none`; the sign-in (password or
  work account) says who, the key proves the approval. A registration becomes the next policy
  version, kept beside the state (`approval-proposal.json`) until enough admins sign it with
  their keys; only then is it written to the gateway's `approval_policy` file, and it counts
  once the gateway takes it.
- **First admin.** With no sealed policy, the first registrant types the site's recovery key
  (checked against the key store, never kept; only the derived public half goes into the
  policy), registers a key, checks its fingerprint on the screen and signs version 1 with it
  (trust on first use). The first gateway start engages the kill switch; that admin clears it
  in the browser with a signature (the kill-switch file must say `off` too). A recovery shows a
  band on every screen until an admin acknowledges it, signing the recovered key's fingerprint.
- **Site name and local authority.** `kyubi first-run site-name <host name>` makes the site's
  own certificate authority (offline; it may issue only for that name, a critical name
  constraint, and its private key is dropped once it has issued), a certificate for the name,
  turns the front door to https on it and writes `site-name.toml` (the name the first policy
  signs for). Each computer trusts the authority; running the command again (to renew the
  certificate) makes a new authority and says so, and each computer trusts the new one in place
  of the old. The command prints the Windows, macOS and Linux steps and the fingerprint. Run it after the browser set-up (the
  installer's `first-run wait` asks over plain http and is used before it).
- **Broker-only sites.** A gateway whose intake is MQTT only can be asked but never approve:
  the screens say so ("Approvals need the screens' inbox") and offer no approval until
  `write_inbox` names the gateway's folder intake.

## Security and production limits

This is explicitly a **loopback simulator profile**, not a plant-write release.
The native session is independent but anonymous/unencrypted, with explicit
consent and literal loopback endpoint restrictions. Production secured OPC UA
writer identities, TLS/remote broker authorization, distributed fencing, manual
uncertainty resolution and hardware power-loss qualification remain separate
work. Do not forward the simulator or demo broker to a plant network.

MQTT actors come from topic paths constrained by the generated broker username
ACLs; payload actor claims are forbidden. A topic's actor is only a label: it can ask,
never approve (approvals are signatures, above). This assumes those ACLs are installed
and unchanged. Each requester can write only its own request topic; operator-b
can write approvals; the reader can publish telemetry but no commands. The demo
operator owns all local credentials; this demonstrates separate principals, not
a production identity provider or secret provisioning service.

MQTT PUBACK alone does not mean durable acceptance. Producers await the gateway
application receipt and retry identical intent under the same ID after a lost
receipt. Result publications are non-retained and not a separate durable outbox;
the WAL/ID lookup is authoritative. Broker-rejected traffic is not delivered to
the gateway and therefore belongs in broker logs, not its command WAL.

Additional protocols or business operations implement their own write driver
and typed profiles as needed. No Source gains a write method and no ontology
rule or permission changes automatically from command history.

## Runtime mapping follow-up

The collector now validates mapping, collection and connection revisions live and seals their runtime
selection in its raw WAL; the separate write gateway's allowlist is unaffected.
Only fixed edge/storage/global settings require a restart. Source origin/epoch
binding prevents readings from a moved endpoint from authorizing the gateway's
old allowlist. Upgrade/start the collector first: legacy unbound readings are
refused by the gateway. See
[ADR 0023](adr/0023-runtime-mapping-activation.md) and the
[operations/WAL TUI plan](operations-tui.md). `runtime-status.json` records the
last decision; it is not a liveness signal.

---

## Concurrent users and command ownership

Status (2026-11-03): shared ownership/replay tests and a real multi-client MQTT →
Docker OPC UA → raw WAL → Kyubi Host confirmation rehearsal pass for the loopback demo.

Two users connect to the same service. They must not each start an independent
write gateway with its own state directory for the same physical target.

### Current evidence

| Situation | Current behavior/evidence |
|---|---|
| A reader follows a writer | Existing WAL reader/writer tests cover published durable rows and detached-reader behavior. |
| A second writer opens the same WAL directory | Existing WAL tests refuse it until the first writer closes. This is a directory lock, not a distributed target lock. |
| Two users submit different command IDs simultaneously | New two-worker tests preserve both requests and actors in a single verified WAL chain; no lost intent. |
| Two deliveries use the same ID and same intent | New concurrent test produces one stored request and one reused receipt. Different gateway receive times do not create a conflict. |
| Same ID, different intent | New concurrent test accepts one and returns Conflict for the other, without overwriting the winner. |
| Two approvers race on one request | New concurrent test seals one review; the other receives that same existing receipt. It does not replace the recorded approver. |
| An audit append is cancelled while another caller waits | New test leaves the coordinator stopped; the waiting caller cannot mutate uncertain state. |
| Two engineers apply different mappings | Existing CSV/XLSX tests guard the stored base digest and refuse stale exports. Legacy exports without a digest remain explicitly unprotected and require acknowledgement. |

The concurrency tests use two Tokio worker threads, a barrier to release callers
together, and a single coordinator over the actual WAL adapter. Cancellation is
tested with a signalled pending log port without sleeps or timing guesses.
These tests are application/storage evidence. The additional real MQTT/Docker
rehearsal below covers broker ACLs and live execution; distributed failover is
not provided.

`CommandCoordinator` needs mutable ownership. The tests serialize its short audit
operations through a mutex. Production intake should use a bounded service-owned
actor/queue; a client disconnect must not cancel the shared audit task. No mutex
or coordinator borrow may be held across a device's network operation. Device
workers must remain independently owned and bounded.

### Execution policy (implemented for the simulator profile)

1. **One authoritative gateway owner per controlled target.** Multiple users
   share it. Multiple independent gateways controlling the same target are
   outside the demo's supported topology. A WAL lock cannot protect a target
   when another gateway uses a different state directory. Active/active control
   would need ownership coordination and effective fencing; it is not provided.
2. **One active command per canonical target.** Resolve trusted device/address
   identity first; do not let aliases create separate leases for one point.
   Default: a different command to a busy target receives an explicit Busy
   refusal, recorded in the audit. Do not silently apply last-writer-wins.
3. **Hold the target claim through confirmation.** A server acceptance response
   does not release it. An uncertain result keeps the target blocked until
   reconciliation or explicit audited resolution. Never release merely because
   the operation timed out; it may already have reached the device.
4. **Persist ownership with execution intent.** Reconstruct outstanding claims
   during WAL replay. An in-memory mutex alone is insufficient across restart.
   A replayed approval is not permission to execute or reacquire a target.
5. **Keep unrelated work moving.** Different targets may progress within bounded
   per-device limits. A failed/slow device must not cancel unrelated workers.
   Shared audit failure intentionally blocks new writes; the read process stays
   separate. Authentication, approvals and live guard checks remain mandatory.
6. **Do not queue delayed actuation implicitly.** If optional queuing is added
   later, it must be bounded, visible and revalidate expiry, policy and fresh
   read evidence before dispatch. Rejecting Busy is the first demo policy.

The real rehearsal publishes pending intents from consumer-a and consumer-c,
then approvals through operator-b. Exactly one primary execution intent is
sealed; the other receives TargetBusy. A separate audited restoration is the
only other native attempt. Duplicate ID retry does not dispatch again. Normal
Source raw records and Kyubi Host confirm the result; raw and write chains verify.
The independent-target and restart/uncertainty cases use deterministic shared
application tests; the real rehearsal does not claim distributed failover or
hardware crash qualification.

### Existing test locations

An orphaned scalar execution can be reconciled by fresh normal-source evidence
after restart. Its stored confirmation also replays on subsequent restarts:
the replay validator accepts that confirmation directly after the original
execution intent, while live confirmation still requires AwaitingReadback or
recovered Uncertain state. This changes no encoding and never reissues a write.
The Windows real-WAL regression covers both restarts and the live-state guard.

- `tools/command-demo/rehearse.py`: real principals, Busy and round trip.
- `crates/kyubi-command/tests/it/execution.rs`: ownership, replay and independent targets.
- `crates/kyubi-command/tests/it/concurrency.rs`
- `crates/kyubi-wal/tests/it/open.rs`: second-writer refusal and reader access.
- `crates/kyubi-wal/tests/it/reader.rs`: durable publication while writes are active.
- `crates/kyubi-bin/src/mapping_import.rs`: CSV/XLSX two-engineer stale-base tests.

[Command boundaries](command-gateway.md) · Roadmap
