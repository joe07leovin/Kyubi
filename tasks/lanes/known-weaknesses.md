# No known weakness in how Kyubi makes certificates or checks them
Status: BRIEF

Branch: main-work/known-weaknesses. It starts from main-work/honest-checks (which adds
deny.toml and `python tools/checks.py security`); merge origin/main into it first.
One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/known-weaknesses.md and build it.`

## Brief
Goal: the dependency scan stops failing for the two findings that touch security in use
(owner 2026-11-14: security is part of every task; tasks/known-holes.md 31 and 32).
Covers: the certificate builder, the MQTT client's TLS path, their tests, deny.toml. Does
not cover: the MPL-2.0 licence of the OPC UA library (the owner decides), the three
unmaintained small libraries, any behaviour change a plant would see.
Build on: crates/kyubi-security (certificate material, profiles, the bounded reader),
`kyubi cert`, crates/kyubi-mqtt transport.rs, the MQTT loopback broker and smoke cases, the
scan and its dated exception list from honest-checks.
Change, part 1, RSA (RUSTSEC-2023-0071):
1. Say first, in Result, where Kyubi uses an RSA private key at all (creating a key,
   signing a certificate request, anything during a connection) and whether an attacker on
   the network can time that operation. Then move the certificate builder to the fixed
   generation of the library. Certificates and keys made before must still load and be
   accepted; a certificate made after must be accepted by the same peers (the OPC UA
   simulator and the broker cases).
Change, part 2, certificate checking in the MQTT client (the rustls-webpki advisories that
remain through the newest client release):
2. Say in Result, per advisory, whether Kyubi's use can be reached by it (client side only,
   which names and chains it checks). Then get onto a fixed checker: a newer client, the
   client with its TLS layer replaced through its own extension point, or a different
   permissive-licensed client behind the transport seam that already exists. Choose the
   smallest that removes the advisories, and say why. No fork kept inside the repository.
3. The scan then passes for these IDs with no exception added. Anything that cannot be
   removed gets a dated exception with the reason and the reachability from 1 and 2.
What breaks (each needs a test):
- an old certificate and key written before this change: still load, still accepted.
- far side: a broker certificate that is expired, for another name, signed by an unknown
  authority, or with a chain longer than the limit: each refused with a plain cause.
- hostile: a 1 MB certificate file, a key file that is not a key, a certificate with a
  name full of control characters: refused, bounded, no crash.
- load: 200 connections in a row reuse nothing secret and leak no memory (bounded check).
- a month of running: an exception past its date fails the scan (already in honest-checks).
Settings, not code: key size and validity stay where they are today (data).
Don't: weaken a TLS check to make a case pass, add a non-permissive dependency, change
what `kyubi cert` prints, touch the OPC UA library.
Check: `python tools/checks.py security`; cargo fmt --check; clippy -D warnings;
`cargo test --workspace` (name every test your storage refuses); the MQTT loopback smoke
cases. Known on main, not yours: three tests fail when built with kyubi-push-source
(task 025, fix 7) and the smoke case native-dnp3.

## Result
(builder: reachability first; then per "What breaks" line, what happens and the test.)
