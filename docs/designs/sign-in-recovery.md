# Sign-in recovery: people, reset codes and passkeys (design, 2026-12-01)

Owner's problem (plant, 2026-11-30): a draft could not be signed because nobody knew the
password. Kyubi has no way to reset a password, and signing is too hard.

Language: Rust for every part of Kyubi; the web screen in React + TypeScript (rules.md 17).
Platforms: Windows, Linux and macOS for every part, containers as a declared mode.

## 1. What exists today (read from main at c9ceedb06)

| Fact | Where |
|---|---|
| Exactly one password account: the first admin, PBKDF2-HMAC-SHA256 (600,000 rounds), kept in `first-run.json` in the state folder. No second person, no reset, no disable. | crates/kyubi-security/src/first_run.rs (`State.admin`, `sign_in`) |
| Wrong tries are counted for the whole box, not per name: 5 wrong tries in 10 minutes lock every sign-in, the admin's own included (anyone who can reach the page can lock the admin out). | first_run.rs `Tries`, `sign_in` |
| `POST /v1/login {name, password}` gives a session: a random token kept as a hash in memory, `max_tokens` at most, `session_ms` (12 h). The caller is `admin.<name>` with the settings' `admin_role`. | crates/kyubi-front-door/src/first_run.rs (`Door`, `admin()`) |
| Other people sign in only by front door tokens in `front-door.toml` or by OIDC; nobody can be added from a screen. | kyubi-front-door identity.rs, oidc/ |
| WebAuthn is built without a WebAuthn crate: assertions (`webauthn::verify`), registration (`registration::verify`, attestation `none` and `packed` self only), bounded CBOR, COSE keys, one digest per purpose (`digest::Purpose`, `challenge`). It refuses a synced passkey (the backup-eligible flag) and requires presence and PIN. | crates/kyubi-security/src/approval/{webauthn,registration,cbor,cose,digest}.rs |
| The signed approval policy (people, their keys, who may ask and approve, admin quorum, recovery key) is sealed in the write log; the gateway takes only signatures by keys in it (hole 63). | approval/policy.rs, trust.rs; kyubi-role-screen front_door_approvals.rs |
| The screens' WebAuthn types: `Signing` (challenge, site, keys, what is signed, digest), `Signed` (what a touch signs), `KeyAnswer` (`Signed` / `Registered`). The browser side: web/src/app/securityKey.ts, SignWithKey.tsx; Settings › Security keys. | crates/kyubi-engine-api/src/approvals.rs |
| A write request's digest is built in one place for the front door and the gateway. | crates/kyubi-command-contract/src/request_digest.rs |
| `kyubi first-run site-name <host>` writes `site-name.toml`: the host name keys sign for, a local CA and https on that name. Keys never sign for an IP address. | crates/kyubi-role-screen/src/site_name.rs, first_run.rs |
| "Sign and start" applies a reviewed setup draft by the session alone: `take()` refuses a key's answer outside the Act group. | crates/kyubi-role-screen/src/front_door.rs `take`, front_door_setup.rs `apply` |
| Every access decision is sealed in the `<edge>/access` log (hash-chained WAL) by the front door's own thread. | front_door.rs `AccessLog` |
| Services run under their own non-admin account on all three platforms: Linux `User={user}`, macOS a `dscl` service user, Windows `NT SERVICE\Kyubi`; the data folder is open to that account, Administrators and SYSTEM. Packages run as children under the same account. | packaging/linux/kyubi.service, packaging/macos/postinstall, packaging/windows/kyubi.nsi |

## 2. Decisions

1. **One people store, one owner.** A new `people` module in kyubi-security holds every
   password person: name, caller id, role, enabled, password hash, passkeys, reset code (hash
   only), per-person tries. The service is its only writer while it runs. The first admin in
   `first-run.json` moves into it once, at the first start of the new program (data, not
   config: the plant's admin keeps signing in; first-run.json keeps only `finished`).
2. **The box proves the right, not a file.** `kyubi people` talks to the running service over a
   local channel whose server checks the caller's OS identity (peer credentials): root on
   Linux and macOS, an elevated member of Administrators on Windows. Writing the state folder is
   NOT enough, because packages run under the service's account and can write it (the hole 63
   lesson). With no service running, the command takes the store's file lease itself, checks
   it is itself elevated, and seals the record itself.
3. **No password ever travels.** A reset, an invite and an add all issue a one-time code; the
   person opens the link and sets their own password or passkey in their own browser. The code
   is in the URL fragment (`#/set-password/<code>`), which browsers never send to a server or a
   log; it is single use, 1 hour by default, and dies when a new one is issued or the person is
   disabled.
4. **Passkeys sign people in and sign drafts; device-bound keys still approve plant writes.**
   One registration ceremony and one assertion check (the existing `registration::verify` and
   `webauthn::verify`), with one new parameter: whether a synced passkey is taken. Sign-in and
   "Sign and start" take synced passkeys (iCloud Keychain, Google Password Manager, a phone)
   when the site setting allows it (default yes). Write approvals keep refusing them, unchanged
   (hole 63): a passkey is added to the approval policy only through the existing signed
   policy change, by admins.
5. **"Sign and start" is a touch.** A person with a passkey signs the review digest with it
   (new purpose `setup`); without one, a session signed in within `sign_fresh_ms` (15 min)
   signs, else the sign step asks for the password again. The sealed setup record carries
   which: `key` (credential fingerprint and signature) or `session`. A site can require keys
   (`setup_sign = "key"`).
6. **Every change is one sealed record.** People changes are a record kind in the access log:
   who (a person and their signature, or the box-local OS account), which account, what, when.
   Never a password, a hash, a code or a key's private part.
7. **The only-admin case is box-local only.** The web never disables, demotes or removes the
   last enabled person whose role grants `people`. `kyubi people reset <name>` (and `enable`)
   always works on the box. It restores sign-in only: it can never add an approver or a key to
   the write approval policy (that stays the admins' quorum or the policy's own recovery key).

## 3. (a) Password reset on the box: `kyubi people`

```
kyubi people list                         name, role, enabled, password set, passkeys, last sign-in
kyubi people add <name> --role <role>     a new person; prints their set-up link
kyubi people reset <name>                 a new one-time link; earlier code and sessions end
kyubi people disable <name>               sign-in refused, sessions ended, code dropped
kyubi people enable <name>                sign-in taken again (keys and password kept)
```
Roles are the front door settings' roles (data); the command refuses a role the settings do not
name. A reset of a disabled person asks for `enable` first, so a reset never silently re-opens
an account.

What it prints (the code nowhere else):
```
Reset for Ana Silva. Open this link on the person's own computer, once, before 15:42 UTC:
  https://kyubi.plant.example/#/set-password/K7QF-2M9X-TR4C-8HJW
Or open https://kyubi.plant.example/#/set-password and type: K7QF-2M9X-TR4C-8HJW
Sealed as access record 48213.
```
- Code: 80 random bits, base32 without look-alike letters, grouped in fours; stored as salted
  SHA-256 (high entropy, so no slow hash needed); compared in constant time. Life, length and
  tries are site data in `people.toml` (shipped defaults in config/people.toml).
- No site name yet: the link is `http://<loopback bind>/#/set-password/...` and the line says
  passkeys need `kyubi first-run site-name` first.
- Redeeming (`POST /v1/people/redeem {code, password}` or the passkey registration with the
  code as its ticket) sets the credential, ends the code, ends every earlier session of that
  person, and signs them in.

### The local channel (new crate `kyubi-local-door`)
One job: a request-reply channel on this computer whose server knows who the OS says is calling.
- Linux and macOS: a Unix socket `people.sock` in the state folder (0600), `peer_cred()` from
  tokio; taken when the peer uid is 0.
- Windows: a named pipe `\\.\pipe\kyubi-<edge>-local` whose DACL names Administrators and
  SYSTEM only; the server reads the client's token (`ImpersonateNamedPipeClient`,
  `CheckTokenMembership` on the Administrators SID, elevation type full). Win32 calls stay
  behind a narrow module with safety comments, as kyubi-fs/src/windows.rs does.
- Container mode: `people.toml` `local_admin = "service-account"` also takes the service's own
  uid (for `kubectl exec`); off by default, said as weaker on start and in `people list`.
- Frames: length-prefixed JSON, one request per connection, bounded (`frame_bytes`), a
  deadline; requests are typed (`List`, `Add`, `Reset`, `Disable`, `Enable`), never free text.
- The reply carries the code to the command, which prints it; the service never logs it.

Service down: the command opens the people store under `kyubi_fs::FileLease` (the service holds
the same lease for its life, so the two never write at once), checks its own token or uid is
admin, applies the change and appends the record to the access log itself (the WAL's own
exclusive lock is free while the service is down).

### The record (sealed in `<edge>/access`)
`PeopleChange { at_ms, account, action, by, store_version, store_digest }`
- `action`: added (role), reset issued (expires at), password set, passkey added (fingerprint,
  synced or device-bound), passkey removed, disabled, enabled, role set, code refused (too many
  tries).
- `by`: `Person { caller, signature }` from the web (the admin's passkey answer over
  `challenge(Purpose::People, change digest)`, or `session` when they have no key, as for
  setup), or `BoxLocal { os_account, os_id, how }` (`os_id` the uid or SID the channel proved;
  `how` = `channel` or `offline`), or `Redeemed { code_issued_at }` for the person's own set.
- Box-local records are additionally signed by the box's people-record key (Ed25519), made and
  kept through the secrets port. Until hole 79 gives that port a write side, the key is an
  owner-only file in the state folder, declared weaker in `people list` (the same position as
  the export key today).
- `store_digest` chains the store's versions to the log: on start the service refuses a store
  whose digest is not the last sealed one and holds password sign-in with "the people file
  changed outside Kyubi" (box-local `kyubi people` still works and re-seals).

## 4. (b) Passkeys for sign-in and "Sign and start"

Reuse, not a second path:
- `webauthn::verify` and `webauthn::head` gain `KeyRule { synced: bool }`; the approval
  callers pass `false` (behaviour unchanged, their tests unchanged); the people module passes
  the site setting. `registration::verify` takes the same rule.
- `digest::Purpose` gains `SignIn`, `Setup` and `People`; each is its own challenge domain, so a
  sign-in touch can never be replayed as a draft signature or an approval.
- engine-api `Signed` gains `SignIn {}`, `Setup { revision, digest, summary }` and
  `People { account, action }`; the browser keeps using `securityKey.ts` and `SignStep`.
- The site and origin come from `site-name.toml` (`front_door_approvals::site_name`), the one
  reader of it.

Sign-in:
- `POST /v1/sign-in/key/start {name?}` returns a `Signing` with a 32-byte random challenge
  bound to the purpose, kept 2 minutes, single use; with a name, the person's credential ids;
  without, an empty list (discoverable passkeys; the user handle names the person).
- `POST /v1/sign-in/key {challenge_id, answer}` checks the assertion against the person's
  stored key and counter, refuses a disabled person, opens a session as today.
- Password sign-in stays (`/v1/login`) for people without a key.

Enrolment: `POST /v1/people/{name}/keys/start` then `.../keys` with the `Registered` answer.
Allowed for the person themself, for a `people` admin with the person present (recorded as
enrolled by the admin for the person), and with a redeem code (set-up by link). Attestation
`none` is asked for. Windows Hello and Touch ID give user verification; a key without it is
refused (as today).

"Sign and start": the review for the SetUp group returns a `Signing` over
`challenge(Purpose::Setup, review digest)`; `take()` accepts a key's answer in SetUp when the
people port verifies it for the caller; the setup record seals signer, fingerprint and the
signature parts. Without a key, rule 5 of section 2.

A passkey for plant writes: Settings › People shows "Also approve writes" beside a device-bound
key; pressing it starts the existing policy change (`AddKey`) that admins sign. A synced one
says why it cannot.

## 5. (c) Settings › People (web)

Job in five words: who can sign in here. Built from existing parts only (ListDetail, Table,
DetailList, TextField, Select, Button, ConfirmDialog, Chip, Age, SignStep); no new pattern.
Tokens and states per docs/designs/kyubi-design-system.md and design-standard-2026-11-23.md.

```
Settings › People                                               [ Add person ]
┌──────────────────────────────────────────┬────────────────────────────────────┐
│ Name         Role      Sign-in      Last │ Ana Silva                          │
│ Ana Silva    operator  2 passkeys   3 h  │ Role         operator              │
│ Rui Costa    viewer    password     2 d  │ Sign-in      password, 2 passkeys  │
│ Joana Reis   operator  none yet     -    │ Last sign-in 2026-12-01 11:40 (3 h)│
│ Old account  viewer    disabled     40 d │ Passkeys     Windows Hello  8f3a..  │
│                                          │              Phone (synced) 21c9.. │
│                                          │ Send reset link · Add passkey ·    │
│                                          │ Disable                            │
└──────────────────────────────────────────┴────────────────────────────────────┘
```
- One primary action: Add person (name, role from the settings' roles). It shows the set-up
  link once, with Copy, and "The link works once, until 15:42. Give it to the person
  yourself." Closing the dialog drops it from the page.
- Row actions are secondary or text links: Send reset link (same once-shown link), Add passkey
  (person present), Remove a passkey, Disable / Enable (ConfirmDialog says what ends: their
  sessions and any waiting link). An action the caller cannot take is disabled with the reason
  ("the last admin cannot be disabled here; use `kyubi people` on the box").
- Disabled is a quiet chip and a tint on the row, never red; red only for a refused change.
- Every change asks for the admin's touch (SignStep, purpose `people`) when they have a key.
- States: empty (only you; add a person), loading, error, stale, each drawn.
- New pages outside Settings: Set password (`#/set-password/<code>`: one password field with
  show, then "Add a passkey too" when the site has a name; the fragment is removed from the
  address and history on load), and Sign in gets "Sign in with a passkey" above the password
  form.
- The page is a Settings section, gated by the `people` group; Settings › Security keys keeps
  the approval policy and points here for sign-in keys.

## 6. (d) Threats

| Threat | Answer |
|---|---|
| Guessing passwords | Per name: after `tries` (5) wrong, a growing wait (doubling to 15 min), never a permanent lock; per client address: `address_tries` per window; the existing first-run limiter slot stays as the global ceiling. Unknown names hash against a dummy so time does not tell who exists. |
| Locking the admin out on purpose | A lock is per name and only delays password tries; a passkey sign-in and the box-local reset are never blocked by it. |
| Hash floods eating the CPU | At most `hash_slots` (2) PBKDF2 runs at once; others get 429 at once, not a queue. |
| Guessing a reset code | 80 bits; `code_tries` (5) wrong redeems end that code (sealed as `code refused`); per address limit as above; expiry `code_life_ms` (1 h). |
| A stolen or forwarded link | Single use; the real person's own redeem then fails, the screen says to ask for a new one and the record shows when it was used; the code never sets an admin's role. |
| A package forging a reset | It runs as the service account: the local channel refuses it (not root / not elevated Administrators); it cannot take the store's lease while the service runs. |
| Editing people.json on disk | Store digest checked against the last sealed record at start; mismatch holds password sign-in until a box-local command re-seals. |
| Replayed or misused touch | One purpose per challenge domain; challenges random, 2 min, single use; counters must rise where the key keeps one. |
| A synced passkey copied to an attacker's cloud | Accepted for sign-in only when the site allows it; never for write approvals. A site can set `synced_passkeys = false`. |
| The only admin locked out | `kyubi people reset|enable` on the box, always; the web refuses to remove the last admin. |
| Secrets in logs or chat | Codes and passwords exist only in the request body, in `Zeroizing` buffers, with redacting `Debug`; no tracing line, error text, sealed record or HTTP log holds them; the code is in a URL fragment; the CLI prints it only to its own terminal. The password never passes the terminal or a chat. |
| Audit gaps | Every change and every refused redeem is a sealed record; a change whose record cannot be sealed is not applied (seal first, then save the store). |

## 7. Placement (SOLID)

| Part | Crate | New or changed files |
|---|---|---|
| People store, codes, password hashing, tries, the `PeopleChange` record kind | kyubi-security (Foundation) | new src/people.rs, src/people/tests.rs; first_run.rs (admin moved out, `sign_in` removed); approval/webauthn.rs, approval/registration.rs (`KeyRule`); approval/digest.rs (three purposes); lib.rs |
| Local OS-proven channel | new kyubi-local-door (Foundation) | Cargo.toml, src/lib.rs, src/unix.rs, src/windows.rs, tests/peer.rs |
| Screens' types | kyubi-engine-api (Contracts) | new src/people.rs (PeopleView, Person, PasskeyView, PeopleChangeRequest); approvals.rs (`Signed` variants); types.rs (`Group::People`) |
| Sign-in, redeem, people routes, sessions per person (revocable) | kyubi-front-door (Door) | new src/people.rs (routes, limiter per name and address); first_run.rs (login moves to people.rs; first-run routes stay); server.rs (routing, `is_route`); settings.rs (`people.toml` path); limiter.rs (per-name backoff) |
| `kyubi people` command, the service side of the channel, sealing, migration, setup signing | kyubi-role-screen (Roles) | new src/people.rs (clap commands, thin), src/front_door_people.rs (port impl, sealing via AccessLog); front_door.rs (`take()` takes a SetUp key answer through the people port); front_door_setup.rs (record signer); first_run.rs (wizard grants `people` to the admin role); lib.rs |
| Shipped data | config | new config/people.toml; config/front-door.toml (`people` grant); config/first-run.toml (no change) |
| Web | web/src | new features/settings/People.tsx (+ test), features/auth/SetPassword.tsx (+ test), api/people.ts; features/auth/Login.tsx (passkey button); features/settings/SettingsScreen.tsx (section); app/securityKey.ts (`residentKey: preferred`, synced allowed for these purposes); strings/en.ts; cypress e2e/people.cy.ts |
| Docs | docs | this file; docs/designs/README.md index; README "Working now" when built |

Dependencies point inward: role-screen and front-door use kyubi-security and kyubi-local-door;
kyubi-security knows no HTTP and no OS channel; kyubi-local-door knows no people (its request
type is a generic parameter). The people port is a trait the front door calls; the fake front
door gets a fake people port (fake_people.rs) like fake_approvals.rs. kyubi-role-screen is a
god crate (hole 66): only thin glue lands there, logic stays in the two foundation crates.

## 8. Blast radius and downstream

- Everyone who signs in: password sign-in moves from first_run.rs to people.rs; the plant's
  admin is carried over by the one-time move (tested on a copy of a real first-run.json shape).
  Caller ids keep `admin.<name>` for the moved admin, so earlier sealed records still name them.
- Sessions become revocable per person; a restart still ends every session (as today).
- `webauthn::verify` / `registration::verify` signatures change: every approval caller passes
  `KeyRule { synced: false }`; the hole 63 tests must stay green unchanged.
- `Group` gains `People`: front-door.toml roles and the wizard's settings grant it; web role
  checks and contract.json follow.
- The access log gains a record kind: readers that list kinds (kyubi-core `KindOwner`
  registration) and the tui's access view show it.
- Installers: no change on Linux and macOS; the Windows installer must leave the pipe name free
  (no change expected). Container image: `local_admin` documented in install-devops.md.
- Not touched: the write gateway, the approval policy format, the command contract.

## 9. Tests (rules 14 and 16)

Load:
- 200 concurrent wrong password tries across 50 names: CPU bounded by `hash_slots`, the right
  person signs in within the deadline throughout, no unbounded memory (limiter state per known
  name only).
- 10,000 redeem tries with random codes from 100 addresses: all refused, codes intact for the
  real person, at most `address_tries` per address served.
- 1,000 people in the store: list and sign-in stay under the call deadline; store size bounded
  by `state_bytes`.

Failure:
- Service down: `kyubi people reset` works offline, seals itself, the service starts and signs
  the person in with the new password.
- Service holding the lease: the offline path is refused with "Kyubi is running; it will do
  this" and the channel path is used.
- Access log cannot be sealed (full disk, closed log): the change is refused, the store is
  unchanged.
- Crash between seal and save: on start the store is behind the sealed record; the service
  re-applies the sealed change (records carry the full change) or holds with the reason.
- people.json edited by hand: digest mismatch, password sign-in held, box-local reset re-seals.
- Expired code, used code, code after disable: each refused with its own word.
- Windows, Linux, macOS: channel peer checks (admin taken, service account refused, plain user
  refused) run on each platform in CI and on the mini.

Hostile input:
- Oversized and malformed bodies, names with control and bidirectional characters, a 1 MB
  password, a code with Unicode digits: refused before any hash.
- Assertions: another origin, another rp id, a cross-origin frame, a reused challenge, a
  sign-in challenge answered for setup, a counter going down, a synced key where the site
  forbids it, a key of another person, a disabled person's key: each refused, with the
  existing fuzzed CBOR and COSE readers.
- The local channel: oversized frame, slow writer past the deadline, unknown request type,
  a non-admin peer: refused without reading further.
- Secrets: a test runs reset, redeem, sign-in and setup signing with tracing at TRACE and
  scans every log line, sealed record, error body and the store file for the code and the
  password bytes; none may appear.
- Last-admin rule: the web cannot disable, demote or remove the last `people` admin by any
  route order or two racing requests.

Web: Vitest for People, SetPassword and Login (every state), Cypress walk: add a person, open
the link, set a password, add a passkey (virtual authenticator), sign in with it, sign a setup
draft with a touch; screenshots at 1366x768 and 390x844, light and dark, beside v27.

Tutorial (rules 12): the owner on the plant box runs `kyubi people reset`, opens the link, sets
a password, adds Windows Hello, signs the waiting draft with one touch.

## 10. Proven vs assumed, and gaps

- Proven by reading: the files and behaviours in section 1.
- Assumed, to check in the build: Windows Hello and Touch ID registrations arrive with
  attestation `none` and pass the existing CBOR bounds; a phone (hybrid) passkey reaches a
  site with a private CA only when the laptop's browser trusts that CA (the phone itself does
  not open the site); tokio's named pipe server plus token checks run under `NT SERVICE`.
- Gap: passkeys need the site's name and https. A plant opened by IP address keeps password
  sign-in only; the sign-in page says so with the `site-name` command.
- Gap: the box's people-record key waits on hole 79 for a proper home in the secrets port.
- Gap: sessions live in memory; a standby takeover signs everyone out (as today).
- Not in scope: OIDC people (managed by their identity provider), front door tokens.

## 11. Build order

1. kyubi-security people store, migration, `KeyRule`, purposes; tests.
2. kyubi-local-door on three platforms; tests.
3. `kyubi people` and the service side; sealed records; offline path.
4. Front door routes: redeem, password and passkey sign-in, people admin.
5. "Sign and start" by touch.
6. Web: Set password, Sign in, Settings › People; Cypress walk; tutorial.
