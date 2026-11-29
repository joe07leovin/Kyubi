# Check the whole owner journey

These checks are a rehearsal of a whole journey, like walking a parcel from the sender to
its recipient instead of inspecting only the sorting machines. They use disposable data,
the real engine and installed packages; no plant workspace or credentials are used.

Run native commands on the mini during development, in its existing checkout and target.
Python 3.11+, the pinned Rust toolchain, Node/Cypress, Mosquitto and OpenSSL are required.
The existing real-engine walk guide explains tool paths: tools/e2e-real/README.md.

From the checkout root:

```powershell
python tools/dependency_versions.py
cargo test --locked -p kyubi-role-screen --lib owner_flow_drawing_confirm_machines_pipes_and_fuxa_set
python tools/owner_flows.py site
cargo test --locked -p kyubi-mqtt --test owner_live_flow
```

The first command prints the measured duplicated-package and distinct-version counts.
Its policy is the locked all-platform inventory, not a count of formatted text lines.
A dependency reduction requires shrinking tools/dependency-versions.toml; an increase,
including a policy increase committed on a branch, is refused. Full Git history is required.

The drawing check uploads and confirms an invented drawing, reads the sealed model through
the real generator and checks its FUXA machine list, glyphs, pipes and import file. The site
check reuses the existing real-engine site/source/sign walk and packager, including current
embedded web assets, with the existing target folder. It prints its steps and fails on the
first broken step. Its own disposable world is removed on success and kept on failure.

The live check reads the real source starter against its TCP simulator, seals its bytes into
a disk WAL, publishes through the production MQTT projection and transport to Kyubi's own
broker, then starts a subscriber. It must see the retained typed source value. Until the
broker accepts the publisher's protocol and retained states, this command must fail at that
boundary; do not ignore it or replace the broker with a fake to get green.

The affected-input table selects these checks when their parts change. The normal mini
queue runs them; a source check or a missing runtime tool is a failure, never a skipped pass.
No test result means a flow has been proven on a real plant; the reviewer's plant walk is
still required.
