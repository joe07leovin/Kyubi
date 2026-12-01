# Add an installed adapter

Copy `crates/template-source` and `connectors/template-source` for ingress, or the
matching `template-sink` folders for egress. These are working loopback examples,
excluded from the default catalogue. Rename the two folders, Cargo package/binary,
Rust crate references (`template_source` / `template_sink`) and their `include_str!`
paths within those copied folders. Cargo discovers `crates/*`; the smoke runner
discovers `connectors/*/smoke.toml`. Cargo updates its generated lockfile; no engine,
registration list or test list needs a driver entry.

For read-only business records, copy the matching `template-business` folders.
Its manifest declares `Business` / `business-v1`; the existing scoped envelope
already supplies system, kind, ID and revision. Edit `settings.json` (entity kind
and selectors), `mapping.json` (source pointers, neutral destinations, exact ID /
date / number / unit patterns) and `policy.toml` (budgets). Unknown and refused
fields stay in the exact raw payload; inspection lists proposals and never changes
the mapping or selects an authoritative system. Snapshot collection is not change
history. Keep `business_contract_tests!` unchanged, replace its simulator fixture,
and keep the shared installed-package helper. `--collect` uses the existing
plugin host, HTTP reader, SQLite outbox and authenticated loopback ingress; only
`kyubi run --business-ingress` owns WAL sealing. No direct business writes are
included. See [the business rehearsal](tutorials/020-business-template.md).

1. **Prepare tools.** Use Python 3.11+, the pinned Rust toolchain, a C/C++ compiler,
   Perl and CMake. On Windows install MSVC Build Tools with the C++ workload and
   Windows SDK; on Linux install the compiler toolchain, make, Perl and CMake.
   `python tools/build_setup.py` checks each tool and names anything missing.
   It prepares the compiler environment for commands without changing global settings.
   Normal installations work; optional durable tools live in ignored `.build-tools/`
   (`strawberry/perl`, `cmake/data`, `openssl`, `java`, `maven`). Temporary task folders
   are refused. A prebuilt OpenSSL SDK is optional; otherwise the normal vendored
   dependency build uses the checked compiler and Perl.
2. **Declare the contract.** Edit your copied setup, policy, rating and version files,
   and `layouts.toml`: each point's value bytes, byte order and sealed encoding, read by
   the shared translation core (a new point layout is a data change, not code).
   Keep labels opaque to the host. Exact versions may be arbitrary tokens; ranges
   use inclusive dotted-numeric bounds. Declare only levels/shapes the code actually
   implements. Setup choices come from that list. Adding a representation is allowed;
   deleting a previously declared one is refused at package review/install.
3. **Replace the loopback behavior.** Implement `server::Backend` in the appropriate
   process crate. Keep transport parsing, vendor rules, TLS and decoding inside your
   package. Preserve source bytes/quality/time; report loss instead of fabricating
   readings. A sink returns only destination confirmations, never local queue receipts.
   Report actual peer versions after connect. An unsupported announcement is refused
   by the host with the reported and accepted versions. Protocols with no announcement
   report `None`; `status` and text `read` show “not announced”, never an invented release.
4. **Run the same suite.** Keep the copied conformance test. Source cases call
   `kyubi_source_process::conformance::qualify_cases`; sink fixtures call
   `kyubi_sink_process::conformance::contract`. Both reuse the real copy/review/install
   helper. Replace only the simulator, addresses and settings. Keep outage control,
   independent confirmation, restart, ordering and version/shape rejection checks.

   ```text
   python tools/build_setup.py -- cargo test -p template-source -p template-sink
   python tools/build_setup.py -- cargo clippy -p template-source -p template-sink --all-targets -- -D warnings
   ```

5. **Exercise the normal CLI.** Update the copied `smoke.toml` with build commands,
   the simulator and points/settings. Egress points to a source feed and writes
   independently consumed receipts. Docker cases declare `image_files` containing
   exact broker/simulator tags or SHA-256 digests; missing tags and `latest` are refused.
   Rust tests keep Docker skipped. The explicit deeper smoke enables it:

   ```text
   python tools/build_setup.py --require-java -- python tools/smoke/run.py --build-only
   python tools/build_setup.py --require-java --docker -- python tools/smoke/run.py --no-build --case template-source
   python tools/build_setup.py --require-java --docker -- python tools/smoke/run.py --no-build --case template-sink
   python tools/build_setup.py -- python tools/smoke/run.py --build-only --case template-business
   python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-business
   ```

   Full-project smoke also needs a JDK/Maven, the built PLC4X jar, and Python packages
   from `tools/batch-demo/requirements.txt` (install normally or with pip's `--target
   .build-tools/python-modules`). Rebuild Java with the preflight environment, the
   package's `build-settings.xml` for both Maven settings files, and a persistent
   Maven repository before full smoke. No build tool depends on a prior task's cache.

6. **Review and install.** The shared suite must pass and smoke must pass at both
   path depths. Generate the manifest using the copied binary's `--package-manifest`
   command, then use normal `kyubi adapters review/install` and `connections
   template/review/apply`. Installation is explicit code trust, not authentication
   of an unverified publisher. Other languages implement the same bounded process
   messages and credentials/confirmation rules; they do not need engine changes.

## Reproduce timing failures under load

Repeat an existing gate while owned CPU and bounded disk workers compete with it.
The declared cases below need no Docker servers:

```powershell
python tools/build_setup.py -- python tools/repeat-load.py --case source-capabilities
```

The runner prepares the existing Cargo/smoke artifacts before starting load.
Choose the case and counts, deadlines and pressure in `tools/repeat-load.toml`.
`prevent_sleep` holds a temporary Windows system-awake request for the batch;
the display and power plan stay as configured, and exit releases the request.
`source-feature-suite`, `setup-feature` and `configuration-combination` exercise
the actual packages built together, including push sources. Exact JSON numbers
use raw slices at the input boundary, without enabling a global Serde number feature.
`setup-combination` selects the CLI and push-source library together in one
Cargo invocation, so their actual dependency feature union is exercised.
It prints runs, failures and the first failing output. Its owned evidence folder
retains each run's output and completed-run progress in `result.json`; a
timeout is a failure. `tools/smoke/settings.toml` selects `evidence_directory`
(relative to the checkout, or an absolute shared review folder). Both runners use
it, so logs are readable outside sandbox TEMP. Before allocating a run they remove
only this checkout's marked, inactive evidence: expired folders first, then oldest
folders until `build_limit_bytes` is met (the existing storage limit, also used by
build cleanup). The budget is checked again after each completed case/repeat.
Active, linked, foreign and unreadable state is preserved; if the
limit cannot be met the run fails plainly. Save evidence you need beyond retention
outside the owned run folders. A stopped load worker invalidates the batch. Completion or
Ctrl+C invokes the smoke runner's owned-process cleanup. This is a developer
rehearsal, with no plant configuration or production log involved.

The bootstrap accepts Python 3.11 or newer. If `python` is older it checks
`KYUBI_TEST_PLUGIN_PYTHON`, the Python launcher and normal installed runtimes, then
relaunches the same command. A missing compatible interpreter names that prerequisite.
The smoke runner uses shipped readiness settings: a whole startup has 90 seconds
for process discovery, open, peer versions and the first selected readings; each
exchange keeps its own 10-second limit. An incompatible shorter whole budget is
refused when loading/reviewing configuration. Live reads finish at one sealed head;
smoke polls resume after the last observed record instead of re-reading the log.

## Language profiles and translation proof

Keep wire codecs behind `kyubi_clr::profile::Language`; binary formats implement that
port in the adapter, while JSON and CSV shapes use `Profile::pinned`. Supply the
profile's capability and round-trip fidelity explicitly. Compilation takes the
existing confirmed cells and `ContextResolver`; no adapter copies ontology logic.
The reusable `schema_pack::render_template` renders company slots; the captured
mapping/schema bundle revision participates in the table digest. Missing confirmed
slots become table gaps; conflicting routes refuse the whole candidate.

A fixture supplies `kyubi_clr::proof::Case` with representative messages, two compiled
tables, source identity, and hostile profile/pack bytes. Keep the shared suite call:

```rust,ignore
kyubi_clr::proof::contract(store, case, adapter_step).await?;
```

`adapter_step` executes the real representative transport/storage operation. The
suite reports its measured per-message time beside decode+encode time and refuses
when translation is the slowest step; do not add sleeps to manufacture a pass.
It checks semantic round trips, hostile admission, loss/order/duplication through a
swap and each reading's preceding revision. Use the existing memory log fixture for
portable logic and the real WAL on supported storage for durable qualification.
See `crates/kyubi-clr/tests/it/contract.rs` for JSON and CSV fixture assembly and the
concurrent old-append/swap case; the core also tests 20,000 compiled channels.

The host owns `Runtime`, not a wire decoder. It serializes durable old-table appends,
revision append, pointer swap, then new-table appends. `resume` requires the exact
last sealed table digest; callers retain reviewed inputs needed to rebuild it.
This lane supplies that host seam and the HTTP profile decoder; existing collectors
and their established write paths are not automatically migrated to it. MQTT and
Sparkplug language integration is the following lane.

---

## Try an adapter before connecting equipment

An adapter is like a plug: it fits a source or destination while Kyubi keeps the
same installation, evidence and delivery rules. The two starter packages connect
to their own loopback simulators, so you can try them without a PLC or broker.

### Try it

Open Windows PowerShell in this checkout. With Python 3.13 installed at its
standard per-user location, run:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-source
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-sink
```

Use your installed Python 3.11+ executable if its location differs. The preflight
prints `OK` for available build tools; the build ends with
`Built declared smoke artifacts`. Each subsequent command starts its own
simulator, reviews and installs the package into disposable state, then exercises
collection or delivery, an outage, restart and log verification. Expect:

```text
PASS template-source/short
PASS template-source/deep
PASS template-sink/short
PASS template-sink/deep
```

`short` and `deep` test two storage path depths. The checks also require peer
version labels in `status` and text `read`; a version the peer does not announce
is shown as `not announced`. Successful fixtures remove their own state. Your
configured connections and saved logs are not used.

### When something goes wrong

`Missing build tool: ...` names the prerequisite to install before retrying.
`FAIL ...; evidence ...` names retained disposable logs; inspect the reported
cause before retrying. A peer outside the declared version range is refused with
the announced and accepted versions. An undeclared destination representation
or an upgrade that drops a previously offered shape is refused too.

To make your own package, follow the adapter starter guide (above).
Changing its protocol implementation belongs in that package, not in Kyubi's engine.
