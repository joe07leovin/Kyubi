# Sign-in recovery: people, reset codes and passkeys (design, 2026-12-01, revision 2)

Hole 81 in tasks/known-holes.md. The owner, 2026-12-01: "set new, reset password or some
simpler way to sign should be there". The problem behind it (plant, 2026-11-30): a draft could
not be signed because nobody knew the password. Kyubi has no way to reset a password, and
signing is too hard.

Revision 2 answers the critic's rejection: the local channel authenticates the server, the
offline path gives files back to the service account, box-local origin rests on the channel and
OS identity (no key file), store edits are said to be detected only, per-code tries are gone,
passkey sign-in start reveals nobody, the last admin has `--drop-keys` and `keys remove`, the
logic moves out of kyubi-role-screen, and every platform check names its machine.

Language: Rust for every part of Kyubi; the web screen in React + TypeScript (rules.md 17).
Platforms: Windows, Linux and macOS for every part, containers as a declared mode (machines in
section 9).

## 1. What exists today (read from the code on this branch, base c9ceedb06)

| Fact | Where |
|---|---|
| Exactly one password account: the first admin, PBKDF2-HMAC-SHA256 (600,000 rounds), kept in `first-run.json` in the state folder. No second person, no reset, no disable. | crates/kyubi-security/src/first_run.rs (`State.admin`, `sign_in`) |
| Wrong tries are counted for the whole box, not per name: 5 wrong tries in 10 minutes lock every sign-in, the admin's own included. | first_run.rs `Tries`, `try_window_ms` |
| `POST /v1/login {name, password}` gives a session: a random token kept as a hash in memory, `max_tokens` at most, `session_ms` (12 h). The caller is `admin.<name>` with the settings' `admin_role`. | crates/kyubi-front-door/src/first_run.rs (`Door`, `admin()`) |
| Other people sign in only by front door tokens in `front-door.toml` or by OIDC. | kyubi-front-door identity.rs, oidc/ |
| WebAuthn is built without a WebAuthn crate (assertions, registration with attestation `none` and `packed` self, bounded CBOR, COSE, one digest per purpose). It refuses a synced passkey and requires presence and PIN. | crates/kyubi-security/src/approval/{webauthn,registration,cbor,cose,digest}.rs |
| `Purpose::of_action` maps a sealed event's purpose name back to a purpose; the gateway's trust ledger uses it to take a signed command (`TrustEvent::Signed`). Any purpose listed there can be fed to the gateway as a sealed signature. | approval/digest.rs `of_action`; approval/trust.rs (the `Signed` arm) |
| The signed approval policy (people, keys, quorum, recovery key) is sealed in the write log; the gateway takes only signatures by keys in it (hole 63). | approval/policy.rs, trust.rs |
| The access log is a hash-chained WAL opened by the front door's own thread, with the collector's at-rest choice (`kyubi_collector::at_rest::chosen`). | crates/kyubi-role-screen/src/front_door.rs `AccessLog::start` |
| `kyubi_fs::owner_only` gives a file one ACE: the calling process's user. A file made by an elevated command is then unreadable by the service; the Windows installer already repairs exactly this for `first-run.json` (`icacls ... /reset`, "a state made by an administrator before 0.2.1"). | crates/kyubi-fs/src/windows.rs `restrict_access`; packaging/windows/kyubi.nsi |
| `FileLease` is an OS file lock on `<file>.lock`, try or wait, no queue. | crates/kyubi-fs/src/lib.rs |
| Services run under their own account: Linux `User={user}` (`kyubi`), macOS `_kyubi`, Windows `NT SERVICE\Kyubi`; the account name comes from packaging/places.toml. Packages run as children under the same account. | packaging/places.toml, linux/kyubi.service, macos/postinstall, windows/kyubi.nsi |
| The service starts through `kyubi update launch`: on Linux and macOS it `exec`s (same process), on Windows it starts the server as a child and waits. | crates/kyubi-host/src/update.rs `launch` |
| `kyubi first-run site-name <host>` gives the site a name, a local CA and https; keys never sign for an IP address. | crates/kyubi-role-screen/src/site_name.rs |
| "Sign and start" applies a reviewed setup draft by the session alone. | front_door.rs `take`, front_door_setup.rs `apply` |

## 2. Decisions

1. **One people store, one owner.** A `people` module in kyubi-security holds every password
   person: name, caller id, role, enabled, password hash, passkeys, reset code (hash only). The
   service is its only writer while it runs. The first admin moves from `first-run.json` into it
   once, at the first start of the new program (data, not config).
2. **The box proves the right, not a file.** `kyubi people` talks to the running service over a
   local channel where **each side authenticates the other through the OS**: the service takes
   only root (Linux, macOS) or an elevated Administrator (Windows); the command takes only a
   server endpoint that the OS's service manager made (section 3). Writing the state folder is
   not enough, because packages run under the service's account.
3. **No password ever travels.** A reset or an add issues a one-time code; the person sets their
   own password (and later a passkey) in their own browser. The code is in the URL fragment,
   single use, 1 hour by default, and dies when a new one is issued or the person is disabled.
4. **Passkeys sign people in and sign drafts; device-bound keys still approve plant writes**
   (build steps 2 and 3). One registration and one assertion check, with one new parameter:
   whether a synced passkey is taken. Write approvals keep refusing synced keys, unchanged.
5. **"Sign and start" is a touch** (step 3). With a passkey, the review digest is signed; without
   one, a session signed in within `sign_fresh_ms` (15 min) signs, else the password is asked.
6. **Every change is one sealed record** in the access log: who, which account, what, when.
   Never a password, a hash, a code or a key's private part.
7. **The only-admin case is box-local only.** The web never disables, demotes or removes the last
   enabled person whose role grants `people`. `kyubi people reset|enable|keys remove` always
   work on the box. They restore sign-in only; they never touch the write approval policy.
8. **The new purposes stay out of `Purpose::of_action`.** `SignIn`, `Setup` and `People` get
   their own challenge domains and names, but `of_action` keeps its nine inbox purposes, so a
   sign-in or setup signature can never be fed to the gateway's trust ledger as a command
   signature. A test asserts `of_action` returns `None` for each new name.

## 3. (a) Password reset on the box: `kyubi people`

```
kyubi people list                          name, role, enabled, password set, passkeys, last sign-in
kyubi people add <name> --role <role>      a new person; prints their set-up link       (step 2)
kyubi people reset <name> [--drop-keys]    a new one-time link; earlier code and sessions end;
                                           --drop-keys also removes every sign-in passkey
kyubi people disable <name>                sign-in refused, sessions ended, code dropped
kyubi people enable <name>                 sign-in taken again (keys and password kept)
kyubi people keys <name>                   the person's passkeys with fingerprints      (step 2)
kyubi people keys remove <name> <fingerprint>  one passkey gone, its sessions ended     (step 2)
```
Roles are the front door settings' roles (data); a role the settings do not name is refused. A
reset of a disabled person asks for `enable` first. `--drop-keys` and `keys remove` are for the
lost or stolen device of the only admin: the web cannot remove that admin's keys (rule 7), the
box can. In step 1, before passkeys exist, `--drop-keys` is accepted and has nothing to drop.

What it prints (the code nowhere else):
```
Reset for Ana Silva. Open this link on the person's own computer, once, before 15:42 UTC:
  https://kyubi.plant.example/#/set-password/K7QF-2M9X-TR4C-8HJW
Or open https://kyubi.plant.example/#/set-password and type: K7QF-2M9X-TR4C-8HJW
Sealed as access record 48213.
```
- Code: 80 random bits, base32 without look-alike letters, grouped in fours; stored as salted
  SHA-256 (high entropy, no slow hash needed); compared in constant time. Life and limits are
  site data in `people.toml` (shipped defaults in config/people.toml).
- No site name yet: the link is `http://<loopback bind>/#/set-password/...`.
- Redeeming (`POST /v1/people/redeem {code, password}`) sets the password, ends the code, ends
  every earlier session of that person, and signs them in.

### The local channel: both ends authenticated
One job: a request-reply channel on this computer where the server knows who the OS says is
calling, and the caller knows the server is the service, not a package. The threat is a package:
it runs as the service account, so it can do anything that account can, including binding an
endpoint, reading every file the service reads, and starting `kyubi` itself.

**Linux.** The endpoint is made by systemd, not by Kyubi: a new `kyubi-local.socket` unit
(`ListenStream=/run/kyubi-local/people.sock`, `SocketUser=root`, `SocketMode=0600`,
`DirectoryMode=0755`, `Service=kyubi.service`, `Accept=no`). systemd as root makes
`/run/kyubi-local` root-owned and passes the listening socket to the service (`LISTEN_FDS`).
- Server checks the client: `SO_PEERCRED` uid 0, else closed without reading.
- Client checks the server, before it sends a byte: `lstat` of `/run/kyubi-local` and of the
  socket (never `stat`): not a symlink, owner uid 0, the directory not group- or other-writable,
  the socket a socket; then it opens the socket with `O_NOFOLLOW` semantics (connect by a path
  that was just checked, inside a directory only root can change, so it cannot be swapped);
  then `SO_PEERCRED` on the connected socket must name uid 0 (the listener's creator, systemd).
- Why a package cannot pose: it cannot create or replace anything in a root-owned 0755
  directory, and a socket it makes elsewhere fails the path check. It cannot get the real
  listening socket either: the service sets close-on-exec on it the moment it takes it from
  `LISTEN_FDS` and unsets the variables, so no package child inherits it (tested, section 9).

**macOS.** The same through launchd: the service's plist gains a `Sockets` entry
(`SockPathName=/Library/Application Support/Kyubi/local/people.sock`, `SockPathMode=384`), the
postinstall makes `.../Kyubi/local` `root:wheel 0755`, the service takes the socket with
`launch_activate_socket` and marks it close-on-exec. Server checks `getpeereid` uid 0; client
checks as on Linux (`lstat`, no symlink, root-owned, not writable by others, `getpeereid` of
the server = uid 0).

**Windows.** The pipe `\\.\pipe\kyubi-<edge>-local` is made by the process the Service Control
Manager started (the `kyubi update launch` process, the SCM's PID), not by the server it starts:
the launcher creates it with `FILE_FLAG_FIRST_PIPE_INSTANCE`, a DACL of Administrators and
SYSTEM only, and passes it to the server child in an explicit handle list
(`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), the child in a kill-on-close job.
- Server checks the client: `ImpersonateNamedPipeClient`, the token is elevated (full) and a
  member of Administrators (`CheckTokenMembership`), else closed without reading.
- Client checks the server: `GetNamedPipeServerProcessId` must equal the PID that
  `QueryServiceStatusEx` reports for the Kyubi service, and that process's token user must be
  the service SID (`NT SERVICE\Kyubi`).
- Why a package cannot pose: it is not the SCM's process. If a package grabs the pipe name first,
  the launcher's first-instance create fails and the service refuses to start with the reason
  (a denial, never a spoof); the client's PID check refuses the squatter. The handle reaches the
  server only through the explicit list, so no package child inherits it. Assumed, proven in
  step 1: `GetNamedPipeServerProcessId` reports the creating process for a handle passed to a
  child (if not, the server becomes the SCM's process on Windows and the launcher's wait moves).

**Same-account memory.** A package under the service account could otherwise read or write the
service's memory and take the channel from inside. Step 1 closes the paths the OS gives a
same-account process: Linux `prctl(PR_SET_DUMPABLE, 0)` in the service (no same-uid ptrace,
`/proc/<pid>/mem` closed); macOS the hardened runtime without the get-task-allow entitlement;
Windows the launcher and server set their process DACL so the service SID (and OWNER RIGHTS)
get only `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION` (no `VM_WRITE`, `CREATE_THREAD`,
`DUP_HANDLE`). Each has a test (section 9).

**Container mode.** `people.toml` `local_admin = "service-account"` also takes the service's own
uid (for `kubectl exec`), and the client skips the root-owner checks; off by default, said as
weaker on start and in `people list`.

**Frames.** Length-prefixed JSON, one request per connection, bounded (`frame_bytes`), a
deadline; typed requests (`List`, `Reset { drop_keys }`, `Disable`, `Enable`, later `Add`,
`Keys`, `KeysRemove`). The reply carries the code to the command, which prints it; the service
never logs it.

### Service down: the offline path
The command first tries the store's `FileLease`. Held: the service runs, use the channel (and if
the channel refuses, say why; never fall back). Free and the service stopped (the service manager
says so): the command checks it is itself root or elevated Administrator, holds the lease, then
applies the change and appends the record to the access log itself.

**Files go back to the service account.** Anything the elevated command creates or rewrites
(the people store, its `.lock`, new access-log segments, the WAL's index and checkpoint files)
would otherwise be root- or Administrators-owned, and the service could not append or rename
(on Windows `owner_only` would even lock it out of reading; the installer repairs this today
for `first-run.json`). So:
- The service account comes from the installed places (the same `user` the installer used); the
  command resolves it to a uid/gid or SID **before** it changes anything, and refuses if it is
  missing.
- Every new file is written to a temporary name, given to the account (Linux and macOS:
  `fchown` to the account's uid and gid, mode as the service makes it; Windows: owner set to the
  service SID and the protected DACL the installer gives the data folder: Administrators,
  SYSTEM, the service SID), and only then renamed into place. No live file is ever owned by
  root, even for an instant.
- The offline path never opens the access log by path as root. Before the log is opened, its
  folder is held by its handle (kyubi-fs `HeldDir`: unix `openat` with `O_NOFOLLOW`, Windows
  `NtCreateFile` relative to the held handle), and it and every file in it are checked and given
  to the account through their own handles; a link, a file with a second name or anything not
  plain is refused. The log is then opened on kyubi-wal `HeldStorage`, which reaches every file
  only through that handle, one plain name at a time, and gives each file it makes to the
  account through its handle. A link swapped in after the check is refused at its open; the
  folder swapped for a link changes nothing. No second WAL writer path.
- After the change the command walks every file it touched and checks owner and ACL; any
  mismatch is an error naming the file, and the change counts as not done.

### The record (sealed in `<edge>/access`)
`PeopleChange { at_ms, account, action, by, store_version, store_digest }`
- `action`: added (role), reset issued (expires at, keys dropped), password set, passkey added
  (fingerprint, synced or device-bound), passkey removed, disabled, enabled, role set, redeem
  refused (limit reached).
- `by`: `Person { caller, how }` from the web (`how` = the admin's key answer over
  `challenge(Purpose::People, change digest)` or `session`), `BoxLocal { os_account, os_id, how }`
  (`os_id` the uid or SID the channel or the command's own token proved; `how` = `channel` or
  `offline`), or `Redeemed { code_issued_at }`.
- **Box-local origin rests on the OS, not on a key.** On the channel the service writes
  `BoxLocal` only from the peer credentials it read itself; the request cannot name its own
  origin. Offline, the elevated command reads its own token. There is no people-record key: a
  key file the service account can read would prove nothing, because every package can read it.
- **Store edits are detected, not refused, and only some of them.** `store_digest` chains the
  store to the log: on start the service compares the store with the last sealed record and, on
  a mismatch, holds password sign-in with "the people file changed outside Kyubi" until a
  box-local `kyubi people` re-seals. This catches an edit to the store alone (a hand edit, a
  restore from an old backup, a package that changes one file). It does **not** stop a package
  that rewrites both the store and the access log: both are the service account's files, the
  chain is unkeyed, and any key the service could use to key it a package could use too.
  Refusing such edits needs a signer outside the service account on every change, including
  web changes; the box has no such process today and the secrets port has no write side
  (hole 79). What limits the damage: the store grants sign-in only. Write approvals stay in the
  signed approval policy (hole 63), which a package cannot sign, and a package already runs
  with the service's rights, so a forged sign-in gives it nothing new on the plant.

## 4. (b) Passkeys for sign-in and "Sign and start" (build steps 2 and 3)

Reuse, not a second path:
- `webauthn::verify` and `registration::verify` gain `KeyRule { synced: bool }`; approval
  callers pass `false` (behaviour and tests unchanged); the people module passes the site
  setting.
- `digest::Purpose` gains `SignIn`, `Setup` and `People`, each its own challenge domain; none is
  added to `of_action` (decision 8).
- engine-api `Signed` gains `SignIn {}`, `Setup { revision, digest, summary }` and
  `People { account, action }`; the browser keeps `securityKey.ts` and `SignStep`.
- Site and origin come from `site-name.toml` through its one reader.

Sign-in, revealing nobody:
- `POST /v1/sign-in/key/start {name?}` always returns the same shape: a `Signing` with a 32-byte
  random challenge and exactly `listed_ids` credential ids (people.toml, default 4). A known
  person's real ids are padded with dummies; an unknown name gets only dummies. Dummies are
  `HMAC-SHA256(dummy_secret, name || i)` truncated to the real ids' length, so the same name
  always gets the same list (random dummies would differ per call and give the game away), and
  a person can hold at most `listed_ids` sign-in passkeys. The same code path and work run for
  both, with no store lookup outside the constant-time path. Without a name, the list is empty
  (discoverable passkeys).
- `dummy_secret`: 32 random bytes made at the store's creation, kept in the store.
- The challenge store is bounded: at most `challenges_max` (people.toml, default 1,024) live
  challenges, 2 minutes each, single use, plus `start_per_address` per window. At the cap a
  new start gets 429 at once; live challenges are never evicted (eviction would let a flood
  push out the real person's). Memory is `challenges_max` times one fixed-size entry.
- `POST /v1/sign-in/key {challenge_id, answer}` checks the assertion against the person's
  stored key and counter, refuses a disabled person, opens a session as today.
- Password sign-in (`/v1/login`) stays.

Enrolment: `POST /v1/people/{name}/keys/start` then `.../keys`, for the person, for a `people`
admin with the person present, or with a redeem code. Attestation `none`; user verification
required.

"Sign and start": the SetUp review returns a `Signing` over `challenge(Purpose::Setup, review
digest)`; `take()` accepts a key's answer in SetUp when the people port verifies it; the setup
record seals signer and fingerprint. Without a key, decision 5.

A passkey for plant writes: Settings › People shows "Also approve writes" beside a device-bound
key, starting the existing signed policy change (`AddKey`). A synced one says why it cannot.

## 5. (c) The web

Step 1 has one page: **Set password** (`#/set-password/<code>` or `#/set-password` with a code
field): one password field with show, one primary button. The fragment is removed from the
address and history on load. States: ready, working, done (signs in and goes Home), refused
(expired, used, limit reached: each its own sentence and "ask for a new link"). Built from
existing TextField and Button, tokens per docs/designs/kyubi-design-system.md.

Step 4, **Settings › People**: who can sign in here.
```
Settings › People                                               [ Add person ]
┌──────────────────────────────────────────┬────────────────────────────────────┐
│ Name         Role      Sign-in      Last │ Ana Silva                          │
│ Ana Silva    operator  2 passkeys   3 h  │ Role         operator              │
│ Rui Costa    viewer    password     2 d  │ Sign-in      password, 2 passkeys  │
│ Joana Reis   operator  none yet     -    │ Last sign-in 2026-12-01 11:40 (3 h)│
│ Old account  viewer    disabled     40 d │ Passkeys     Windows Hello  8f3a.. │
│                                          │              Phone (synced) 21c9.. │
│                                          │ Send reset link · Add passkey ·    │
│                                          │ Disable                            │
└──────────────────────────────────────────┴────────────────────────────────────┘
```
- One primary action: Add person. The link is shown once, with Copy; closing drops it.
- Row actions secondary: Send reset link, Add passkey (person present), Remove a passkey,
  Disable / Enable (ConfirmDialog says what ends). An action the caller cannot take is disabled
  with the reason ("the last admin cannot be disabled here; use `kyubi people` on the box").
- Disabled is a quiet chip and a row tint, never red. Every change asks for the admin's touch
  (purpose `people`) when they have a key. Empty, loading, error and stale states drawn.
- Sign in gets "Sign in with a passkey" above the password form (step 2).

## 6. (d) Threats

| Threat | Answer |
|---|---|
| Guessing passwords | Per name: after `tries` (5) wrong, a growing wait (doubling to 15 min), never a permanent lock; per address: `address_tries` per window; the box-wide limiter stays as the ceiling. Unknown names hash against a dummy. |
| Locking the admin out on purpose | A lock is per name and only delays password tries; passkey sign-in and the box-local reset are never blocked by it. |
| Hash floods | At most `hash_slots` (2) PBKDF2 runs at once; others get 429 at once. |
| Guessing a reset code | 80 bits, 1 h life. Limits: `redeem_per_address` per window and `redeem_per_box` per window (people.toml; defaults 10 and 60 per minute). There is no per-code count: a wrong code matches no stored code, so there is nothing to count it against. Distributed guessing is capped by the box limit: 60/min for 1 h is 3,600 guesses against 2^80, about 3 × 10^-21. The box limit can delay a real redeem during a flood; the box-local reset is never limited, and a refused redeem is sealed. |
| Finding who exists | Password sign-in hashes unknown names against a dummy; passkey start returns `listed_ids` ids for every name, stable per name. |
| Challenge floods | `challenges_max` live challenges, never evicted, per-address starts; 429 at the cap. |
| A stolen or forwarded link | Single use; the real person's own redeem then fails and says to ask for a new one; the record shows when it was used. |
| A package forging a reset | The channel refuses a non-root, non-elevated peer; the package cannot pose as the server to an admin's command (section 3); it cannot take the lease while the service runs. |
| A package or hand editing the store | Detected when the store alone changes; not refused, and not detected when the package also rewrites the access log (section 3, why). Sign-in only; write approvals stay in the signed policy. |
| A root-owned file after an offline fix | Files are given to the service account before they are renamed into place, then checked. |
| Replayed or misused touch | One challenge domain per purpose; new purposes kept out of `of_action`; challenges random, 2 min, single use; counters must rise. |
| The only admin's device lost or stolen | `kyubi people reset <name> --drop-keys` or `keys remove` on the box. |
| Secrets in logs | Codes and passwords only in request bodies, in `Zeroizing` buffers, redacting `Debug`; never in a trace, error, record or HTTP log; the code is in a URL fragment; the CLI prints it only to its own terminal. |
| Audit gaps | Seal first, then save the store; a change whose record cannot be sealed is not applied. |

## 7. Placement (SOLID)

| Part | Crate | Files |
|---|---|---|
| People store, codes, password hashing, tries and limits, migration from `first-run.json`, the `PeopleChange` record kind and its digest chain, `KeyRule`, the three purposes | kyubi-security (Foundation) | new src/people.rs, src/people/{store,code,limits,migrate,record}.rs and tests; first_run.rs (admin moved out); approval/{webauthn,registration,digest}.rs |
| OS identity: the local channel both ways (unix socket from the service manager, Windows pipe from the SCM process), peer and server checks, elevation, same-account memory guard, giving files to the service account | kyubi-security (Foundation), new src/local/{mod,unix,windows}.rs; the ACL and owner primitives extend kyubi-fs `restrict_access` with a principals list (no second ACL writer) | kyubi-fs windows.rs, lib.rs (`give_to(path, account)`) |
| Service side: request handling, the lease and offline path, seal-then-save, start-up digest check, crash re-apply. It takes the access log through a `Seal` port and the store through kyubi-security; no HTTP, no clap, no collector | new **kyubi-people-service** (Services), small | Cargo.toml, src/lib.rs, src/serve.rs, src/offline.rs, src/seal.rs, tests/ |
| WAL storage held by a folder handle (offline path) | kyubi-wal, kyubi-fs | `HeldStorage` over kyubi-fs `HeldDir` |
| Screens' types | kyubi-engine-api | new src/people.rs; approvals.rs (`Signed` variants, step 2); types.rs (`Group::People`) |
| Routes: redeem (step 1), sign-in and people admin (steps 2, 4) | kyubi-front-door | new src/people.rs; server.rs; settings.rs |
| Glue only: clap for `kyubi people`, wiring the existing `AccessLog` into the `Seal` port | kyubi-role-screen | new src/people.rs (thin) |
| Service manager endpoints | packaging | new linux/kyubi-local.socket; macOS plist `Sockets` and postinstall folder; Windows: no installer change (the launcher makes the pipe) |
| Shipped data | config | new config/people.toml; front-door.toml (`people` grant) |
| Web | web/src | step 1: features/auth/SetPassword.tsx (+ test), api/people.ts, strings/en.ts; later steps: Login.tsx, features/settings/People.tsx, securityKey.ts, cypress e2e |

Dependencies point inward: kyubi-people-service depends on kyubi-security, kyubi-fs and
kyubi-wal only; the front door and role-screen depend on it through the `PeoplePort` trait (a
fake for the fake front door). kyubi-role-screen is a god crate (hole 66); it gets clap and one
wiring function, no logic. The at-rest choice for the access log stays where it is today; the
service crate takes an opened log through `Seal`, so it never depends on kyubi-collector.

## 8. Blast radius and downstream

- Everyone who signs in: password sign-in moves from first_run.rs to people.rs; the plant's
  admin is carried over by the one-time move (tested on a copy of a real `first-run.json`
  shape). The moved admin keeps the caller id `admin.<name>`.
- Sessions become revocable per person; a restart still ends every session.
- Service start: the Linux unit gains a socket unit (a connection to it while the service is
  stopped would start it; the command checks the lease first and never connects when it goes
  offline); macOS plist gains `Sockets`; the Windows launcher now owns the pipe and the job.
- kyubi-fs: `restrict_access` takes principals; `owner_only` keeps its behaviour.
- kyubi-wal: `HeldStorage` (the offline path's storage); no change to the log format.
- `webauthn::verify` / `registration::verify` signatures change in step 2 (approval callers pass
  `KeyRule { synced: false }`; hole 63 tests stay green unchanged).
- The access log gains a record kind; kind readers (kyubi-core `KindOwner`) and the tui list it.
- Not touched: the write gateway, the approval policy format, `of_action`, the command contract.

## 9. Tests (rules 14 and 16) and where each runs

Machines: **macOS on the Mac mini**, **Linux on the cloud server**, **Windows on the owner's
laptop for one narrow kyubi-security test only** (`cargo test -p kyubi-security local::windows`,
the pipe and ACL checks; nothing else is built there). Root and elevated runs: `sudo` on the
mini and the cloud server; an elevated prompt on the laptop for that one test.

Load:
- 200 concurrent wrong password tries across 50 names: CPU bounded by `hash_slots`, the right
  person signs in within the deadline throughout (Linux).
- Distributed code guess: 10,000 redeems with random codes from 1,000 addresses: all refused,
  at most `redeem_per_box` served per window and `redeem_per_address` per address, the real code
  redeems after the window, every refusal past the limit sealed (Linux).
- 100,000 `sign-in/key/start` calls from 1,000 addresses: live challenges never exceed
  `challenges_max`, memory flat, 429s at the cap, the real person signs in once a slot frees
  (step 2, Linux).
- 1,000 people in the store: list and sign-in under the call deadline (Linux).

Failure:
- Offline reset as root then the service as its account (Linux and macOS): after
  `sudo kyubi people reset`, every touched file (store, `.lock`, new access segments, index,
  checkpoint) is owned by the service account with the service's mode; the service starts,
  appends a record and signs the person in. Windows, the laptop test: a file made through
  `give_to` has owner and DACL equal to the installer's, and the service SID can open it for
  write.
- The service account cannot be resolved: the command refuses before any change; the store and
  log are byte for byte unchanged.
- Giving a file to the account fails midway (a read-only file injected by the test): the change
  is reported not done, no root-owned file is left at a live name.
- Service holding the lease: the offline path is refused and the channel is used.
- Access log cannot be sealed: the change is refused, the store unchanged.
- Crash between seal and save: the service re-applies the sealed change on start.
- The store edited alone: digest mismatch, password sign-in held, box-local reset re-seals.
- Expired code, used code, code after disable: each refused with its own word.

Hostile input:
- Server spoofing (Linux, macOS): a socket made by the service account at the path's place, a
  symlink for the directory or the socket, a directory owned by the service account, a
  group-writable directory: the command refuses each before sending.
- Server spoofing (Windows, the laptop test): a pipe of the same name made by a non-SCM process
  is refused by the PID check; the launcher's first-instance create fails when the name is taken.
- Inheritance: a package child started by the service holds no handle or fd of the listening
  socket or pipe (Linux `/proc/self/fd`, macOS `proc_pidinfo`, Windows the handle list).
- Same-account memory: a process as the service account cannot ptrace or open `/proc/<pid>/mem`
  (Linux), cannot get the task port (macOS), cannot open the process for `VM_WRITE` or
  `DUP_HANDLE` (Windows, laptop test).
- The channel: a non-root or non-elevated peer, an oversized frame, a slow writer past the
  deadline, an unknown request type: refused without reading further.
- Oversized and malformed bodies, names with control and bidirectional characters, a 1 MB
  password, a code with Unicode digits: refused before any hash.
- Who exists: `start` for a known and an unknown name gives the same shape, the same count and
  the same ids on repeat; response time within noise (step 2).
- `of_action("sign-in" | "setup" | "people")` is `None`; a sign-in assertion fed to the trust
  ledger as a `Signed` event is refused (step 2).
- Assertions: another origin or rp id, a reused challenge, a sign-in challenge answered for
  setup, a counter going down, a forbidden synced key, another person's key, a disabled
  person's key: each refused (step 2).
- Secrets: reset, redeem, sign-in and setup signing at TRACE; every log line, sealed record,
  error body and the store are scanned for the code and the password bytes; none appear.
- Last admin: the web cannot disable, demote or remove the last `people` admin or their last
  key by any route order or two racing requests (step 4).

Web: Vitest for SetPassword (every state) in step 1; later Login and People, Cypress walk with a
virtual authenticator, screenshots at 1366x768 and 390x844, light and dark, beside v27.

Tutorial (rules 12), step 1: on the Mac mini plant box the owner runs `sudo kyubi people list`,
`sudo kyubi people reset <name>`, opens the link, sets a password, signs in, signs the waiting
draft; then stops the service, runs the reset again offline, starts the service and signs in.

## 10. Proven vs assumed, and gaps

- Proven by reading: section 1, the `of_action` use in trust.rs, `owner_only`'s single ACE, the
  installer's `first-run.json` repair, the Windows launcher's child process.
- Assumed, proven in step 1: `GetNamedPipeServerProcessId` names the SCM process for a pipe
  handle passed to a child; systemd's `SO_PEERCRED` on a socket-activated listener names uid 0;
  launchd's socket path accepts a folder under `/Library/Application Support`.
- Assumed, proven in step 2: Windows Hello and Touch ID registrations arrive with attestation
  `none` and pass the CBOR bounds; a phone passkey reaches a private-CA site only when the
  laptop's browser trusts the CA.
- Gap, stated: store edits by a package that also rewrites the access log are neither refused
  nor detected (section 3). Closing it needs a signer outside the service account (after
  hole 79).
- Gap: passkeys need the site's name and https; a plant opened by IP keeps passwords only.
- Gap: sessions live in memory; a standby takeover signs everyone out (as today).
- Not in scope: OIDC people, front door tokens.

## 11. Build order

**Build step 1 (the smallest first slice, end to end):**
- kyubi-security: the people store, codes, limits, migration from `first-run.json`, the
  `PeopleChange` record and digest chain; the local channel both ways on three platforms, the
  elevation and same-account memory guard, giving files to the service account (with kyubi-fs
  `give_to`, `HeldDir` and the kyubi-wal `HeldStorage`).
- kyubi-people-service: serve, offline path, seal-then-save, start-up digest check.
- `kyubi people list | reset [--drop-keys] | disable | enable`, over the channel and offline,
  every change sealed.
- Packaging: the Linux socket unit, the macOS `Sockets` entry, the Windows launcher's pipe.
- `POST /v1/people/redeem` and the one-field Set password page.
- Tests in section 9 marked for step 1, on the named machines; tutorial step 1.

Step 2: passkeys for sign-in (`KeyRule`, purposes, uniform start, bounded challenges),
`kyubi people add` and `keys | keys remove`, the passkey button on Sign in.
Step 3: "Sign and start" by touch.
Step 4: Settings › People, Cypress walk, tutorial.
