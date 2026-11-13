# Use your own published names and reader profile

Think of a layout as labels on drawers: the contents and their evidence stay the
same while you choose what the receiving system calls them. Runtime documents
travel inside a reviewed adapter package, with their exact file hashes.

Run these commands from the repository in PowerShell, using the supported Python
installation. The broker examples need Docker Desktop running. They use disposable
simulators and state; they do not connect to your plant.

```powershell
$py = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $py tools/build_setup.py --docker -- python tools/smoke/run.py --case mqtt-own-names
```

The example installs the existing publisher executable with a replacement layout.
Its values root changes from `kokonoe` to `plant-data`; the JSON field `value`
changes to `measurement`. An independent broker subscriber must observe both.
Expect `Observed broker root plant-data/ and payload keys measurement, recordRef`,
then PASS for short and deep state paths. The sealed record references stay intact.
The fixture is declared beside the publisher in `connectors/native-mqtt/smoke.toml`.

To see a reader profile change without rebuilding its executable:

```powershell
& $py tools/build_setup.py -- cargo test -p kyubi-plcopen-names reviewed_profile_changes_extraction_without_rebuilding_reader -- --nocapture
```

This installs the same reader with a replacement `profile.toml`. Its name selector
changes from the XML attribute `name` to `tag`; the simulator document uses `tag`.
Expect the installed reader contract to pass, including changed and vanished names.
The unmodified reader would not find those names.

To see malformed replacement data refused during the real review path:

```powershell
& $py tools/build_setup.py -- cargo test -p kyubi-config reviewed_data_is_inventory_pinned_and_malformed_text_never_installs -- --nocapture
```

Expect `Runtime document profile.toml: invalid TOML syntax` with its byte location,
and a passing test. The same test changes an installed document and checks that
its hash mismatch is refused. Neither failure falls back to compiled defaults.

For your own package, include each document in `files` with its SHA-256 and byte
length, then map its logical filename in `[data]` to that inventory path. Review
with `kyubi adapters review <absolute-directory>` and install only the returned
review digest using `--confirm <digest> --trust-code`. Use a new package version;
`implementation_version` may retain the executable's existing version for a data-only
revision. Update any setup or compatibility declarations to match the replacement.
Select the publisher's logical layout filename in its `layout` setting. Omit a
replacement to use the shipped default. A quality table must agree across active
packages; conflicting tables are refused rather than choosing one silently.
