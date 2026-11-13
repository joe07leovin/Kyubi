# 018 — Adapter starter kit and version labels
Status: DONE

## Brief
Goal: WANT 2a3a6, whole item. Someone who knows a protocol and nothing about the engine copies a
template, fills in the contract's answers, and has a package that passes the shared suite.
Change:
1. Two template packages, `template-source` and `template-sink` (crate + connectors/ folder each,
   own loopback simulator, smoke.toml), that pass the shared source / sink suites and the smoke
   run as copied. Each file says in comments what to replace. They are never in a default catalogue.
2. Reuse (rules.md 11): the install-and-qualify steps every package's tests/conformance.rs repeats
   today (copy binary, manifest, review, install, start fixture) move into the shared suites'
   test support; fins, iec104, kafka, mqtt, opcua and both templates call that one helper.
3. Adding a package touches only its own crate folder and its connectors/ folder. Remove whatever
   still needs a line elsewhere (workspace member list, any test or tool list) by discovery.
4. Version labels as data, neutral in kyubi-core: a manifest lists what it speaks (label + accepted
   versions or range) and, for sinks, what it can serve (protocol level, payload shape). The label
   is opaque text to shared code. Every existing manifest states its own (MQTT 3.1.1 / 5,
   Sparkplug B, Kafka broker range, OPC UA, IEC 104, FINS, Modbus).
5. At connect a package reports what the far side announced, through the existing status path;
   the host compares it with the manifest, the same code for every package, and a version outside
   the range fails with a plain cause naming both. `read`/`status` show the announced version.
6. A destination's served level and shape are setup fields offered from the manifest's list; an
   undeclared choice is refused. The shared suite refuses a package version that drops a shape
   its previous version declared.
7. The smoke run refuses a case whose simulator or broker image has no exact tag or uses `latest`.
8. Build set-up: one script (Windows and Linux) checks the tools a build needs and says by name
   what is missing; nothing may depend on %TEMP% or on a target/task-* folder. Used by the guide.
9. Guide, one page: docs/adapter-starter-kit.md (copy, rename, fill in, run the suite, add a
   smoke case, state versions). README "Working now" is the reviewer's job.
Don't: new real adapters; engine knowledge of any protocol or label; a second harness, suite or
manifest format; change sealed record formats; context/; data/; tools/local-demo.ps1; CI files.
Check (rules.md env vars; build first, start Docker only for the smoke):
- `cargo fmt --check`; clippy -D warnings on touched crates
- `cargo test` for every touched crate, including: both templates pass the unchanged suites; a
  fake package announcing a version outside its range fails with the cause, inside it connects;
  an undeclared shape is refused; a dropped shape is refused; an unpinned image is refused
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `python tools/smoke/run.py` with Docker and Java: every case PASS, 0 SKIP, 0 FAIL, the two
  templates included
- Result lists every file changed outside the two templates' own folders, with one reason each

## Result
Commit: `task-018-adapter-starter-kit` (implementation); simulator tutorial added in the documentation follow-up.
Changed: working source/sink template packages with loopback simulators; one installed qualification path; package discovery; opaque peer-version and served-shape declarations with admission checks; durable Windows/Linux build preflight and contributor guide.
Outside templates — Contract: `Cargo.lock` (resolve template and qualification dependencies); `Cargo.toml` (discover workspace packages); `crates/kyubi-core/src/adapter.rs` (carry manifest metadata and reuse native inventory construction); `crates/kyubi-core/src/adapter_sink.rs` (add the neutral peer-query messages); `crates/kyubi-core/src/adapter_source.rs` (add the neutral peer-query messages); `crates/kyubi-core/src/adapter_versions.rs` (validate opaque ranges, selections and retained shapes); `crates/kyubi-core/src/error.rs` (keep incompatible peer versions terminal and visible); `crates/kyubi-core/src/lib.rs` (export neutral version types); `crates/kyubi-core/src/operations.rs` (extend the existing observer and snapshot types).
Outside templates — Hosts: `crates/kyubi-bin/src/log_view.rs` (show cached peer versions in text read); `crates/kyubi-bin/src/operations.rs` (persist, validate and display peer evidence); `crates/kyubi-bin/src/ops_metrics.rs` (capture peer evidence through the existing observer); `crates/kyubi-bin/src/run_sources.rs` (forward source peer evidence); `crates/kyubi-config/src/packages.rs` (refuse upgrades dropping a served representation); `crates/kyubi-sink-process/src/lib.rs` (check selections and peer versions before delivery); `crates/kyubi-sink-process/src/package.rs` (reuse native inventory with adapter-owned artifact versions); `crates/kyubi-sink-process/src/server.rs` (serve peer queries through the existing lifecycle); `crates/kyubi-source-process/src/lib.rs` (query, check and retain peer evidence after open); `crates/kyubi-source-process/src/server.rs` (serve peer queries through the existing lifecycle); `crates/kyubi-source-process/src/server/arguments.rs` (share native frame-budget parsing); `crates/kyubi-source-process/src/source.rs` (report connected peer evidence to the observer).
Outside templates — Adapters: `connectors/java-plc4x/build-settings.xml` (use a reproducible public Maven mirror); `connectors/java-plc4x/package.py` (emit version declarations in the existing manifest); `connectors/java-plc4x/src/main/java/io/kyubi/plc4x/Main.java` (answer peer-version queries honestly); `connectors/java-plc4x/src/main/resources/versions.json` (declare package-owned supported versions and representations); `connectors/java-plc4x/src/test/java/io/kyubi/plc4x/BridgeTest.java` (exercise the connected peer-version query); `connectors/native-fins/versions.json` (declare package-owned supported versions and representations); `connectors/native-iec104/versions.json` (declare package-owned supported versions and representations); `connectors/native-kafka/smoke.toml` (declare the pinned broker image policy); `connectors/native-kafka/versions.json` (declare package-owned supported versions and representations); `connectors/native-mqtt/smoke.toml` (declare the pinned broker image policy); `connectors/native-mqtt/sparkplug-versions.json` (declare package-owned supported versions and representations); `connectors/native-mqtt/versions.json` (declare package-owned supported versions and representations); `connectors/native-opcua/versions.json` (declare package-owned supported versions and representations); `crates/kyubi-connectors/src/opcua/package.rs` (declare package-owned versions and answer queries); `crates/kyubi-fins/src/package.rs` (declare versions and reuse native frame-budget parsing); `crates/kyubi-iec104/src/package.rs` (declare versions and reuse native frame-budget parsing); `crates/kyubi-kafka/src/lib.rs` (declare offered representations and report connected peer evidence); `crates/kyubi-mqtt/src/main.rs` (forward package peer evidence through the native wrapper and regress it); `crates/kyubi-mqtt/src/package.rs` (declare offered representations and report connected peer evidence).
Outside templates — Qualification: `crates/kyubi-bin/src/run_kokonoe/tests.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-bin/tests/adapter_packages.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-config/Cargo.toml` (enable shared qualification as test-only support); `crates/kyubi-config/src/packages/qualification.rs` (share exact-artifact review and installation fixtures); `crates/kyubi-connectors/tests/architecture.rs` (discover package boundaries without a fixed member list); `crates/kyubi-fins/tests/conformance.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-iec104/tests/conformance.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-kafka/Cargo.toml` (enable shared qualification as test-only support); `crates/kyubi-kafka/tests/conformance.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-mqtt/tests/installed.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-sink-process/Cargo.toml` (enable shared qualification as test-only support); `crates/kyubi-sink-process/src/conformance.rs` (reuse installation and test real dropped-shape admission); `crates/kyubi-sink-process/tests/installed.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-source-process/Cargo.toml` (enable shared qualification as test-only support); `crates/kyubi-source-process/src/conformance.rs` (expose the shared installed qualification helpers); `crates/kyubi-source-process/src/conformance/installed.rs` (extract the existing installed source suite unchanged); `crates/kyubi-source-process/tests/conformance.rs` (reuse shared installation or update manifest/status fixtures); `crates/kyubi-tui/tests/support/operate_fixture.rs` (reuse shared installation or update manifest/status fixtures).
Outside templates — Tools: `.gitignore` (exclude durable local tools); `docs/adapter-connection-setup.md` (document the version query and honest unknowns); `docs/adapter-starter-kit.md` (provide the requested one-page contributor guide); `tasks/018-adapter-starter-kit.md` (record build scope and acceptance evidence); `tools/build-tools.toml` (declare durable build tools and gate defaults); `tools/build_setup.py` (provide one cross-platform preflight and correct child environment); `tools/smoke/run.py` (reject unpinned images, reuse qualification and check CLI peer visibility); `tools/smoke/test_cleanup.py` (regress image admission before Docker runs); `tools/test_build_setup.py` (regress missing tools, temporary paths and child PATH handling). `docs/tutorials/018-adapter-starter-kit.md` (satisfy the tutorial rule added after the implementation was pushed).
Check output: fmt PASS; all-targets Clippy -D warnings for core/config/source-process/sink-process/fins/iec104/kafka/mqtt/connectors/bin/tui/both templates PASS; touched-crate suites and adapter_agnostic PASS; final MQTT wrapper regression PASS; Maven test/package 5 PASS; Python 13 tests OK (one Docker-cleanup fixture intentionally skipped during scoped checks). native smoke build PASS; Java/Docker `python tools/build_setup.py --require-java --docker -- python tools/smoke/run.py --no-build` 18 PASS, 0 SKIP, 0 FAIL, both depths; peer labels verified in status/read; no containers left and volumes 3 -> 3. Logs: `%TEMP%/kyubi-018-{tests,tests-remaining,clippy,core-clippy-final,mqtt-clippy-final,mqtt-wrapper-test,python-final,java,build,smoke-final}.log`.
Tutorial: `docs/tutorials/018-adapter-starter-kit.md`; exact build command and both simulator commands verified: 4 PASS, 0 SKIP, 0 FAIL. Logs: `%TEMP%/kyubi-018-tutorial-{build,source,sink}.log`.
Problems: Linux was not run. MQTT declares implemented 3.1.1 only, not unimplemented MQTT 5; protocols without peer announcements explicitly report unknown. Initial legacy-serialization, child PATH and MQTT-wrapper failures were fixed and regressed. Owner WANT.md/CHANGELOG.md/rules.md/tasks/README.md edits and tools/local-demo.ps1 remain outside this commit.

## Review
Verdict: DONE (r1). Commits ceb0448, 7428597. Run here on Windows, all through the new
tools/build_setup.py (no %TEMP% set-up needed): fmt, clippy on the whole workspace, 1096 tests
(0 failed, 5 ignored) including adapter_agnostic and the version, shape and dropped-shape tests.
Tutorial followed as written: output matched (4 PASS). Copy test: the source template copied
under a new name passed the shared suite and its smoke case with no other file touched (removed).
Smoke with Docker and Java: the 14 existing cases PASS in one run; that run was then stopped by
the machine for low memory before the 4 template cases, which had passed minutes earlier on the
same build in the tutorial. Not re-run. Volumes 3 -> 3, no containers or processes left.
Carried to 019: the version refusal prints Rust notation (`minimum Some("0.11.0")`); say it in
plain words. Still owed: Linux run (017 and 018). MQTT honestly declares 3.1.1 only.
