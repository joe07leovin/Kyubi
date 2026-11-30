# First write to a real controller: lifting the simulator lock

Status: design, 2026-11-30. Nothing here is built.

The write path (signed approvals, lease and fence, per-point owner, driver packages, read-back,
sealed write log) is built and proven on simulators only. This design says how a write reaches a
real controller without breaking the owner's rule: **on the network, only encrypted and signed
in; plain text only on loopback, with simulator consent.**

Three categories: register protocols (Modbus and its kin), OPC UA, and broker commands
(Sparkplug and plain MQTT). The rules are the same for all; only the transport check differs.

## What the code does today (checked)

- **Register driver** (`crates/native-modbus-write/src/lib.rs`, `open`): refuses without
  `acknowledge_insecure`, then refuses any host but `127.0.0.1`, `localhost`, `::1`. It has no
  encrypted transport at all.
- **OPC UA driver** (`crates/kyubi-opcua-write`): already has a production profile, the only one
  off loopback: sign-and-encrypt (sign-only is refused), server certificate checked against the
  trust store, no anonymous login. `package.rs::open` picks it only when consent is **false**.
- **Gateway** (`crates/kyubi-gateway/src/config.rs`): refuses to start unless
  `acknowledge_insecure_simulator = true`, and passes that flag to every driver it opens. So the
  OPC UA production profile is **unreachable through the gateway** today. Secrets reach a
  driver only for the business package: `open_drivers` resolves its `credentials` references
  through the `CredentialProvider` into `HostSecrets` and hands them over at open; every other
  driver gets empty `secrets`, so an OPC UA, broker or register-TLS login could not be resolved.
- **Broker command driver** (`crates/kyubi-sparkplug-write`): the client can do TLS and a
  login (`Connection.tls`, `Connection.login`), but `package.rs::open` hard-codes
  `tls: None, login: None`. It checks consent but **not loopback**: with consent it will speak
  plain text to any host. That breaks the owner's rule today; it is fixed first (step 0 below).
- **Per point** (`crates/kyubi-config/src/gateway.rs`, `WritePoint`): `resolution`, `deadband`,
  `readback_tolerance`, `write_timeout_ms`, `confirmation_timeout_ms` (1 to 30 000 ms),
  process value with `tolerance` and `settle_ms`. One tolerance per point
  (`command.rs::tolerance`). Read-back is polled at one site-wide `readback_poll_ms`.
- **Owner and handshake** (`ownership.rs`): a handshake point writes only while its permissive
  reads true, fresh and good. **Commissioning** (`ownership.rs`, `tests/commission_walk.rs`): a
  fenced point takes no write until an approver signs a commissioning that sent one stale write;
  a controller that took it is unfenced, "assumed".
- **PLC programs** (`crates/kyubi-documents/src/plc`): one generic reader with vendor profiles
  as data finds tags, limits and interlocks as evidence a person confirms.

## 0. Close the open door first

The broker command driver refuses any non-loopback host under consent, same as the register
driver. Every driver package gets one shared check (in the write contract, not per driver):
plain text is allowed only when consent is given **and** the host is a literal loopback. A
contract test runs every installed write package through it.

## 1. Transport: prove the path is encrypted before any write

**One rule for every category.** When a driver opens its session it returns a **transport
report**: encrypted yes/no, protocol version, cipher, the peer certificate's fingerprint, the
login used (name, never the secret). The gateway compares the report with the point's
**transport class** (section 4) and seals it in the write log. If the report is missing, plain,
or does not match the class, the session is closed and every write is refused with
`NotSecured`. The check is on what was negotiated, never on what the settings asked for.

**Who can be trusted to write the report.** The report comes from the driver package, so the
package is the trust boundary:

- The driver package is **pinned by digest** in the signed launch declaration; a package whose
  digest differs is not started, so a swapped package cannot forge a report.
- A **contract test** runs every installed write package against a plain server and against a
  server with the wrong certificate: the package must report `encrypted: false` or the
  mismatching fingerprint (or refuse to open), and the gateway must refuse with `NotSecured`.
  A package that reports "secured" to either fails the contract and cannot be installed.
- The report is **required again on every reconnect**: a dropped session clears it, and no write
  is sent on the new session until its fresh report has been checked against the class and
  sealed. A report from an earlier session never covers a later one.

**Every login and private key through the secrets port.** OPC UA logins, the broker login and
the register-TLS client private key are settings-document **references** only. The gateway
resolves them through the `CredentialProvider` into `HostSecrets` at open, as `open_drivers`
already does for the business package, for every driver that declares credentials. The settings
document holds names of secrets, never values. A settings document carrying a secret value (a
password field, an inline key or PEM block) is refused at load with a named reason.

- **Register protocols with security** (Modbus/TCP Security: TLS on port 802, both sides show a
  certificate, the controller reads Kyubi's role from its certificate): the register driver gets
  a TLS transport using the shared `TlsOptions` (`crates/kyubi-protocol/src/tls.rs`). The
  controller's certificate must chain to the site trust store and match the fingerprint pinned
  at commissioning. Kyubi's certificate carries the role the controller's program grants writes
  to; the role is data in the point's settings, not a fixed list. The client private key comes
  from the secrets port.
- **Register protocols without security**: there is no encrypted session to the controller, so
  under the rule as written these controllers stay **read-only**. Any write to them is an
  **owner decision** (section 1a). Until the owner picks, there is no transport class for them.
- **OPC UA**: the existing production profile, made reachable: the gateway stops requiring
  simulator consent site-wide; consent becomes per point (simulator class only). The login is
  resolved through the secrets port, never `Default`. The transport report is the session's
  security mode and policy and the server certificate.
- **Broker commands**: TLS to the broker with a login and topic rights, settings read into the
  `Connection` the client already has; the login comes from the secrets port. The report is the
  TLS session and the login. The broker is the hop; its link to the edge node is the broker's
  own and must be TLS too, which Kyubi cannot see: that stays **assumed** and is said on the
  point.

## 1a. Owner decision: controllers without network security

The last leg to such a controller is plain. Options, each with what it proves and what stays
assumed:

| Option | What Kyubi proves | What stays assumed |
|---|---|---|
| **(a) Read-only** (in force until decided) | No write can reach the controller from Kyubi. | Nothing about writes; the plant keeps writing by hand or HMI. |
| **(b) Signed segment declaration**: a gateway on a small box cabled to the controller; the leg is declared a point-to-point segment (direct cable or dedicated port, no switch to the wider network), signed by an admin, sealed in the log | Site to box is encrypted and signed in; who declared the leg and when. | The leg stays physically private; nobody on it can inject or replay; the declaration is true. Kyubi cannot see the cable. |
| **(c) TLS bridge or secured coupler on the controller** (a module in the controller's own rack that terminates TLS) | The encrypted session ends at the controller's rack, certificate pinned; the transport report is real. | The backplane from coupler to CPU is private; the coupler enforces the role it is given. |
| **(d) Replace with a controller that has Modbus Security** | The full chain: TLS to the controller, certificate pinned, role carried in Kyubi's certificate. | The controller honours the role in its program. |

Options (c) and (d) fall under the `secured` class with no new rule. Only (b) needs a new class;
it is **not** in the class list or the tests until the owner picks it.

**When a site gateway relays to a box beside the controller** (option b, or any box that opens
the controller session): the **box** gateway, the one that opens the driver session, holds the
lease and the fence for its points, verifies the approval signature against its own copy of the
signed policy, and seals the transport report and write log. The site gateway only relays
signed commands over the encrypted link; it cannot make the box write without a signature the
box itself verifies, and a lost link lets the box's lease lapse so it writes nothing.

## 2. Read-back: timing as data, measured on the real controller

A normal scan delay must never count as a failed write. Per point, new fields beside the ones
that exist: `scan_ms` (controller cycle), `lag_ms` (filter or ramp delay before the value
shows), `scale` and `offset` (raw register to the point's unit, so limits and tolerance are in
the unit people sign). Read-back waits at least `scan_ms + lag_ms` before its first judgement,
polls at the point's own rate (default: the site's `readback_poll_ms`), and fails only at
`confirmation_timeout_ms`. A late answer inside the timeout is a pass, logged with its delay.

**Calibration phase (read only).** Before a point can be lifted it runs a read-only calibration
for a time the owner sets (default one shift): Kyubi reads the point and its process value at a
high rate and records the change interval (scan), the noise band (deadband), the smallest step
seen (resolution), and, when someone changes the value by hand, the delay until it shows and
settles. It proposes `scan_ms`, `lag_ms`, `deadband`, `resolution`, `settle_ms` with the
evidence; a person confirms them, and they become part of what an approver signs. A point with
no confirmed calibration cannot be lifted.

- **No measured `lag_ms`, no lift.** If calibration saw no hand change, `lag_ms` stays empty and
  the point cannot be lifted. There is no default and no fallback to a site value; the owner
  arranges a hand change during calibration.
- **Timeout checked at signing.** The approval is refused unless
  `confirmation_timeout_ms >= scan_ms + lag_ms + settle_ms` and `confirmation_timeout_ms` stays
  within the existing 30 000 ms cap. A point whose measured timing does not fit under the cap
  cannot be lifted.
- **Calibration read rate capped per controller.** All points on one controller share one read
  budget, a setting of that controller (not a fixed number in code); more points calibrating at
  once each read more slowly, so calibration never loads the controller past what was set.

## 3. Controller-side contract, declared per point

Each point declares how the controller treats it:

- **Kind**: `setpoint` (latched value), `pulse` (a command bit the controller clears; read-back
  expects the clear within `pulse_ms`, not the written value), or `latched command` (stays set
  until Kyubi or the program resets it; the reset is part of the same approval).
- **Safe bounds**: the existing `minimum`, `maximum`, `max_step`, in the scaled unit.
- **Interlocks and handshake**: the permissive (existing handshake owner) plus any interlock
  signals that must read a stated value before the write; all read fresh, as the permissive is.
- **Check against the program**: when the PLC program or tag export is filed, the reader's
  findings are compared with the declaration: the address exists and is writable, the type
  matches, the program's own limits are inside the declared bounds, the declared interlocks are
  the ones the program checks. Any mismatch blocks the lift until a person resolves it.
- **No program filed means unchecked, and unchecked blocks like a mismatch.** The point cannot
  be lifted unless admins sign an **override** for that point in a new version of the signed
  approval policy (same signatures and next-version rule as the class itself). The override
  names the point, is sealed in the log, and is shown to every approver of its writes.

**Commissioning extended**: besides the stale-write proof, commissioning now also seals the
transport report and pinned certificate, the confirmed calibration, the program check result
(or the override), and one write of the value the point already holds (no movement) with its
read-back timing.

## 4. The lift

- **Transport class** per point (or per class of points): `simulator` (loopback, consent),
  `secured` (encrypted, signed in, certificate pinned). A class for an unsecured last leg is
  added only after the owner decides section 1a. It is a **signed site setting**: a new version
  of the signed approval policy, admins' signatures, next version only, as approvals are today.
  No settings file can lift a point on its own.
- **First live test**: a bench controller or a non-critical point the owner picks, the owner
  present. Order: calibration, program check, commissioning, a held-value write, one small step
  inside `max_step`, its read-back and settle, then the step back.
- **Rollback**: the kill switch (exists) stops all writes at once; a signed policy version
  returning the point to `simulator` relocks it; the step back restores the value read before
  the test, from the log. The log keeps every step for the owner to read afterwards.

## 5. Tests, and what stays assumed

Tests (Rust, per rules 14 and 16):

- Every write package refuses plain text off loopback, consent or not (contract test, step 0).
- Session report: a plain session, a wrong certificate, a sign-only OPC UA session, a broker
  without login each give `NotSecured` and no bytes of a write leave.
- Report trust: every write package, run against a plain server and a wrong-certificate server,
  reports it truthfully or refuses (contract test); a package whose digest differs from the
  declaration is not started; after a forced reconnect no write leaves until a fresh report is
  checked and sealed.
- Secrets: OPC UA login, broker login and register-TLS client key resolve through the provider
  into `HostSecrets`; a settings document carrying a secret value is refused, per category.
- Register TLS against an in-test TLS controller simulator: role refused, role granted.
- Read-back: a simulator with a set scan and lag passes inside the timeout and fails past it;
  a pulse clears or times out; scaling round-trips at the bounds.
- Calibration on recorded data proposes the expected values; noisy and silent points are named;
  a recording with no hand change leaves `lag_ms` empty and the lift is refused.
- Signing refuses `confirmation_timeout_ms` below `scan_ms + lag_ms + settle_ms` or above the
  cap.
- Program check: mismatched type, limit outside bounds, missing interlock each block the lift;
  no program filed blocks the lift; the same point with a signed override lifts; an override in
  an unsigned or older policy version does not.
- Relay: a box gateway refuses a relayed command whose signature it cannot verify, and writes
  nothing once its lease lapses on a lost link.
- Load and hostile input: many points calibrating on one controller stay inside its read cap; a
  controller answering slowly, garbage, or a renegotiated certificate mid-session is refused,
  not retried into a second write.

Assumed, and said on the point: the controller honours the role in the certificate; the
broker's own link to the edge node is encrypted; the program filed is the one running (with an
override, nothing about the program is checked); whatever section 1a lists for the option the
owner picks. Only the bench test with the owner proves a real controller end to end.
