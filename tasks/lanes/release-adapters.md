# Release adapters: every shipped adapter in the release's package catalogue
Status: BRIEF (reviewer 2026-11-21, urgent)

Branch: main-work/release-adapters, from main. Never push to main.

## Why
The release's adapter repository (target/release/packages + catalog.toml, read by
tools/package-release.ps1 and installed by `install_bundled`) holds only OPC UA (and MQTT by
hand): every other shipped adapter has to be packaged by hand.

## Build
1. Each connector card (connectors/*/card.toml, data) says how its package is made:
   `[[packages]]` with the crate, the binary, the manifest command's extra arguments
   (`--format json`, `--profile profile.toml`) and runtime documents; a vendor profile card says
   which generic package carries it (`[profile] of = "native-http-json"`). No list in code.
2. tools/package_adapters.py: builds (or takes) the binaries, makes each package (artifact,
   manifest by the binary's `--package-manifest`, documents, card by tools/package_card.py),
   writes catalog.toml with each package's manifest digest; `--plan` prints what it would make
   without building.
3. release.yml and tools/package-release.ps1 use it instead of the OPC UA-only step.
4. A test: every card in connectors/ lands in the planned catalogue.

## Don't
Per-adapter scripts, a closed list in code, adapter code changes, kyubi-core changes.

## Check
Tools tests; one Linux run here with debug binaries and `install_bundled` of the result;
`python3 tools/affected.py`.

## Decisions taken as the safer option

## Result
