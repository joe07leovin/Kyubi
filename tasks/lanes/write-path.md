# Side task: the write path as installed packages
Status: BRIEF
Branch: `main-work/write-packages`, made from origin/main. One pull of main before you start.

This is engine work done beside the main lane (owner decision 2026-11-13: adapters are frozen,
the write path is next and separate enough). It is NOT an adapter batch: the "no engine edits"
lane rule is replaced here by the list of crates below. Everything else in rules.md and
tasks/lanes/README.md still applies (generic first, tutorials, no AI lines in commits, never
merge, never push to main).

You may edit: `crates/kyubi-gateway`, `crates/kyubi-command`, `crates/kyubi-opcua-write`, new
crates and `connectors/` folders you create, `docs/command-gateway.md`, your tutorial, Cargo.lock,
and the workspace Cargo.toml only to register a new shared crate.
You may NOT edit: `kyubi-command-mqtt`, `kyubi-bin`, `kyubi-tui`, `kyubi-core` beyond adding
neutral types for the contract, `kyubi-wal`, anything under `adapters/...` work, tools/, WANT.md,
rules.md. The main lane is changing `kyubi-command-mqtt` and the guard test right now (task 022);
if you need a change there, write it in Result and leave it.

## Brief
Goal: the first half of WANT item 4. A write goes through a write-capable installed package;
the gateway knows no protocol. Read WANT "Never break", docs/command-gateway.md and ADR 0012,
0022, 0042 first. Nothing in this task writes to a real device: simulators only.
Change:
1. A write contract for installed packages, the same model as sources and destinations
   (docs/adapter-starter-kit.md): a package declares that it can write, what it can write to
   and how it reads back. The gateway drives it through the existing `WriteDriver` port and the
   existing package host; no second host, journal or ledger.
2. The OPC UA write code leaves the gateway: `kyubi-gateway` no longer depends on
   `kyubi-opcua-write` or any protocol crate; OPC UA write becomes an installed package behind
   the contract. The fixed `adapter: "opcua"`, the fixed payload encoding and the fixed
   deadline range in the gateway's config become what the package declares or what policy
   data states.
3. A fourth starter template, `template-write`, with its own loopback simulator of a small
   device, and one shared write suite every write package passes unchanged: the intent is
   sealed before anything is sent; sent once; confirmed only when the readback matches; an
   unclear answer stays "uncertain" and is never retried by itself; an expired or already used
   approval is refused; a value outside the declared range is refused before sending; a kill
   between send and readback leaves "uncertain", not "confirmed"; the same request twice
   writes once; a package that was not approved for writing cannot be reached by the gateway.
4. Only the gateway can reach a write package. Show it with a test: the collector process and a
   destination package cannot open one.
5. Business writes (`BusinessWriteDriver`) follow the same contract shape; do not build a real
   business write here, but do not leave two different models: say in Result how they join.
6. Nothing hard-coded, nothing tightly coupled (owner 2026-11-13: "no tight coupling or
   hardcoding anywhere in write as well"; today's audit found exactly this on the read side).
   In the gateway, kyubi-command and every shared crate you touch, none of these may be
   written in Rust outside tests; each is declared by the package or stated in setup, policy
   or layout data, with a shipped default equal to today's behaviour:
   - any vendor, product or protocol name, and any `match` or `if` on one;
   - address or node-id formats, value encodings and type names;
   - deadlines, retry counts, sizes, ranges and every other number that is a choice;
   - topic, path, header, field, table and column names; the words shown for an outcome or
     a refusal that a site may want in its own language;
   - the list of what can be written to: it comes from what the package declares and what a
     person approved, never from a list in code.
   A package compiles in its defaults only; a site's replacement is data. A second write
   package must need zero edits outside its own two folders: prove it by the copy test (copy
   `template-write` under a new name, touch nothing else, suite and smoke PASS) and say so in
   Result. In Result, list every name or number you found fixed in code and did NOT move,
   with its reason; an empty list must be stated as empty.
Reuse (rules.md 11, 13): `WriteDriver`, the coordinator, journal and ledger in kyubi-command,
018's install-and-qualify helper and version labels, the template layout of the other three
templates. No vendor or protocol name in the gateway or in kyubi-command.
Don't: Sparkplug or MQTT command intake (second half of item 4); policies, signatures and
roles (2c); the gate for AI; rules; any real device or real business system; the web app.
Check:
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on what you touch
- `cargo test` for every touched crate; each case of step 3 by name; `template-write` and the
  OPC UA write package pass the unchanged suite; `cargo test -p kyubi-core --test
  adapter_agnostic` passes
- `cargo tree -p kyubi-gateway` shows no protocol crate; a search of the gateway and
  kyubi-command for protocol and vendor names finds none outside tests (show the command)
- Tutorial (rules.md 12): docs/tutorials/write-template.md — approve one write against the
  simulator, see it confirmed by readback; cut the simulator between send and readback, see
  "uncertain"; send the same request twice, see one write
- Your machine's storage may be refused by the sealed log (overlay): run what you can, list
  exactly what could not run. The laptop runs the rest. Claim no PASS you did not see.

## Result

## Review
