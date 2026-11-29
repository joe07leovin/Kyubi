# No known weakness in how Kyubi makes certificates or checks them
Status: BUILT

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
Reachability, RSA (RUSTSEC-2023-0071, Marvin: timing of RSA private-key operations):
- Kyubi's own code uses an RSA private key in one place: the IEC 104 client identity. It
  creates a 2048-bit key and signs its own certificate once, during setup, on the local
  machine. Nobody on the network can time that. During a connection the key is used by
  rustls (ring), not by the `rsa` crate. The other `rsa` users were test helpers.
- The OPC UA library (async-opcua 0.19) makes its client key with rsa 0.9 and, during a
  secure connection, decrypts the server's OpenSecureChannel reply with it before it can
  check the signature (async-opcua-core secure_channel.rs, asymmetric_decrypt_and_verify).
  So a peer posing as the server could time decryptions, one per connection attempt. This
  lane may not touch that library: dated exception (expires 2027-02-15) with this reason.
- Change: one builder, `kyubi_security::issue` (rsa 0.10, x509-cert 0.3), makes the IEC 104
  identity and the test certificates (IEC 104, front door, OPC UA test helpers): no second
  copy. Key size (2048) and validity days are where they were.
Reachability, MQTT certificate checking (rustls-webpki 0.102.8, from rumqttc 0.25.1, the
newest release): rumqttc compiles 0.102 in only for one error variant. Broker certificates
are checked by rustls 0.23.46 with rustls-webpki 0.103.16, which is patched for all five.
The client checks only the broker's chain to the configured CA file (no system roots) and
the broker's DNS name or address; it is given no CRLs.
- RUSTSEC-2026-0049 (CRL distribution points) and -0104 (CRL parsing panic): need CRLs;
  none are given, and 0.102 never runs. Not reachable.
- RUSTSEC-2026-0098 (URI name constraints), -0099 (wildcard name constraints), -0382
  (distrusted intermediates): fixed in 0.103.16, which does the check. Not reachable.
- Choice (owner, 2026-11-15): dated exceptions for these five, until rumqttc releases
  without 0.102. Not taken: rumqttc's native-tls (OpenSSL accepts chains up to 100 deep
  and native-tls cannot lower that; webpki stops after 6 intermediates, so that would
  loosen a check), and the published rumqttc-next fork (one third-party owner).
- Found and fixed on the way: when rustls is built with both providers (any build with
  kyubi-mqtt next to a ring user, e.g. the smoke build `-p kyubi-bin -p kyubi-mqtt`), the
  first TLS connect to a broker panicked ("Could not automatically determine the
  process-level CryptoProvider"). The client now hands rumqttc its own rustls settings
  through rumqttc's `TlsConfiguration::Rustls` with the provider named (aws-lc-rs, the one
  used before), and turns session resumption off (before, a new config per connect gave
  the same). Also: kyubi-security judged certificate names by their printed form, which
  escapes control characters (x509-cert 0.2 did too), so they were never refused; it now
  reads the values.
- kyubi-mqtt now depends on kyubi-security (the shared bounded certificate reader), like
  IEC 104 and the OPC UA connector; the architecture test's list for kyubi-mqtt says so.
What breaks:
- Old certificate and key: a client identity made by the old builder (rsa 0.9.10, commit
  453ea9e) is kept as a fixture. It and a new one both pass the profile's own check and
  complete mutual TLS with a rustls IEC 104 server that trusts them:
  kyubi-iec104 `identities_made_before_and_after_the_rsa_change_load_and_are_accepted`;
  the existing mutual-TLS cases pass. OPC UA certificates are made by the OPC UA library,
  unchanged; its server cases need Docker (opc-plc) and did not run here.
- Far side (kyubi-mqtt tests/broker_tls.rs, rustls listener): a good certificate connects;
  then each is refused, no MQTT session opened, with these causes:
  expired: `invalid peer certificate: certificate expired: verification time ..., but
  certificate is not valid after ...`; other name: `certificate not valid for name
  "localhost"; certificate is only valid for DnsName("broker.example") or IpAddress(...)`;
  unknown authority: `invalid peer certificate: UnknownIssuer`; seven intermediates:
  `invalid peer certificate: Other(OtherError(MaximumPathDepthExceeded))`.
- Hostile: a 1 MB certificate file is refused by size before parsing (Budget); with room,
  refused as not a certificate; the transport given those bytes directly refuses without a
  panic. A key that is text, a certificate, or zeros: refused (Material). A CA whose name
  is control characters: refused (Material). Test `hostile_certificate_files_...`.
- Load: 200 connections in a row: 200 full handshakes, 0 resumed; the runtime's live task
  count is back at its warm-up level; on Linux resident memory grows < 8 MiB over the last
  180. Test `two_hundred_connections_resume_nothing_and_leave_bounded_memory`.
- A month: every exception has added/expires dates; check_expiry fails the scan after.
Check (Linux container):
- `python tools/checks.py security`: secrets clean (history and working). Dependency
  policy still FAILS, only for items outside this brief: unmaintained paste,
  rustls-pemfile, unsafe-libyaml, and seven async-opcua crates under MPL-2.0. The six IDs
  above pass through dated exceptions; no undated one.
- cargo fmt --check pass; clippy -D warnings pass on kyubi-security, kyubi-iec104,
  kyubi-front-door, kyubi-connectors, kyubi-mqtt.
- `cargo test --workspace --no-fail-fast`: 1,817 pass, 5 fail, 37 ignored. Three are task
  025 fix 7 on main (kyubi-config setup, two kyubi-gateway configuration_input). The
  kyubi-connectors architecture test failed on the new dependency and passes now. kyubi-bin
  parquet_export needs KYUBI_PARQUET_DUCKDB_PYTHON (no duckdb here). Ignored ones need
  Docker. My storage refused nothing (built with line-tables-only debug info to fit).
- Smoke: mqtt-sparkplug-loopback short and deep PASS; mqtt-json-loopback deep PASS, short
  failed once ("consumed sequence is missing or reordered"), then passed three reruns; those
  cases run without TLS, so this lane does not reach them. Docker MQTT cases not run.
- No tutorial: nothing a person does changes (`kyubi cert` output unchanged).
