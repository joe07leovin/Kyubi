# Release adapters: every shipped adapter in the release's package catalogue
Status: BUILT (reviewer 2026-11-21, urgent)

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
- Vendor business profiles (eMaint, Maximo, openMAINT, REST business, SAP, Tulip) are not
  separate packages: they are all the native-http-json binary, and one id/version with different
  bytes conflicts. They ship as documents inside the native-http-json package
  (`profiles/<vendor>/*.json`, data keys `profile-<vendor>-<file>`).
- The card format gains `[[packages]]` and `[profile]`; the screens' card check knows both
  fields and ignores them (they are not shown).
- The catalogue pins each package's final manifest bytes (after its card and documents). The
  old OPC UA script pinned the manifest before its card was added; it is no longer used by the
  release.
- package-release.ps1 now refuses a release that installs fewer packages than its catalogue.

## Result

| Check | Result |
|---|---|
| plan | 27 cards -> 22 packages (MQTT json and sparkplug; mariadb and timescaledb by profile; 6 vendor profiles inside native-http-json); 22 <= install limit 32 |
| Linux run here (debug binaries) | `tools/package_adapters.py` made 22 packages; a fresh workspace installed all 22 from the catalogue (install_bundled) |
| tools tests | test_package_adapters (every card lands, limit, crate/binary exist), test_package_card pass |
| Affected run (head cdd6b204, 1126 s) | 35 files, 33 crates; fmt, clippy, architecture ok; only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
| Not run here | release.yml and package-release.ps1 (Windows/PowerShell: CI and the laptop) |

| Affected run after merging main (head 8c0d3145, after 1325 s) | Result |
|---|---|
| fmt, clippy, architecture | ok |
| tests | only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); doc tests of 10 crates first failed with "cannot find crate" while another branch built in the same folder, then passed rerun alone |

| Laptop fix (2026-11-21) | |
|---|---|
| symptom | Windows: "Installed 1 of the catalogue's 23 adapter packages" though `kyubi workspace use` installed them all |
| cause | Windows PowerShell 5.1's `ConvertFrom-Json` returns a JSON array as one object, so `@(...).Count` is 1; PowerShell 7 (CI) enumerates it, so CI passed |
| fix | the check enumerates the parsed array in both shells; release.yml also runs the check under Windows PowerShell 5.1 on the Windows runner |
| not run here | no PowerShell in this container; the laptop and CI run it |
