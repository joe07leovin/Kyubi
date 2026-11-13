# Read any OData V2 system with one package and a profile

Think of a universal card reader and a stack of index cards. The reader knows
how cards are laid out; each card says which drawer to open and what every box
on the form means. `native-odata` is the reader: it knows how OData V2 systems
answer (records in `d.results`, the next page in `d.__next`). A profile is the
card: one small folder of files saying which service and entity set to read,
which fields it has and the public page each fact comes from. A new vendor, or
a vendor's new service version, is a new card, not a new reader.

The first cards are SAP's, in `connectors/native-sap`
(`docs/tutorials/adapter-native-sap.md`). Everything is read-only: GET
requests only, kept exactly as the system sent them.

**Not proven on a real system.** Tried only against the package's own
simulator.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
On Windows PowerShell, with Python 3.13 at its standard per-user location (use
your own Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-odata
```

On Linux:

```sh
python3 tools/build_setup.py -- cargo build --locked -p native-odata
```

Start the simulator with one profile and its records. It serves the records at
exactly the path the profile describes, two per page. Windows:

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
Copy-Item connectors/native-sap/record-orders.json (Join-Path $demo.FullName 'orders.json')
.\target\debug\native-odata.exe --simulate 127.0.0.1:18946 "connectors/native-sap/profile-orders-v2.json=$($demo.FullName)\orders.json"
```

Linux:

```sh
demo=$(mktemp -d)
cp connectors/native-sap/record-orders.json "$demo/orders.json"
./target/debug/native-odata --simulate 127.0.0.1:18946 "connectors/native-sap/profile-orders-v2.json=$demo/orders.json"
```

It prints `READY http://127.0.0.1:18946/`. In a second window ask for the path
the profile names (PowerShell: `(Invoke-WebRequest '<url>').Content`; Linux:
`curl -s '<url>'`):

```text
http://127.0.0.1:18946/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2/MaintenanceOrder
```

You see orders `4000001` and `4000002`, ending with

```text
"__next":"http://127.0.0.1:18946/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2/MaintenanceOrder?$skiptoken=2"}}
```

Ask for that link and you get `4000003` and no `__next`. The old path without
`;v=2` answers `404`: this simulator serves only the profile you gave it. A POST
answers `405`: neither the simulator nor the package writes. Stop it with
Ctrl+C. Nothing was stored.

Then run the package's tests. They find every profile folder by itself and run
the unchanged shared business suite once per profile:

```sh
python3 tools/build_setup.py -- cargo test --locked -p native-odata -- --nocapture
```

(Windows: `& $python tools/build_setup.py -- cargo test --locked -p native-odata -- --nocapture`.)
Among the output:

```text
profile-equipment.json: 14 shared cases passed; not expressible: []
profile-orders-v2.json: 11 shared cases passed; not expressible: ["changed_number_format_refused_record_retained", "changed_unit_format_refused_record_retained", "missing_required_field_record_retained"]
test every_profile_passes_the_shared_suite ... ok
test every_profile_reads_its_records_through_the_shared_transport ... ok
test every_profile_request_and_mapped_field_is_cited ... ok
```

A skipped case is never silent: the profile's `suite-*.json` says why (orders
have no number or unit field to change).

## Write a new profile

Make a folder `connectors/<name>` with:

1. `profile-<what>.json`: `"package":"native-odata"`, a `profile` line and a
   `status`, `scope`, `instance`, `entity_kind`, the `service` path segments,
   `entity_set`, optional `parameters` (key predicate), `navigation` and
   `query` (fixed parameters), `records` (`/d/results`), `identity` and
   `mapping` (a file name in the same folder). The full list is in
   `connectors/native-odata/README.md`.
2. `mapping-<what>.json`: one row per field you can cite. A field you cannot
   cite stays out; the package then does not request it, and if the server
   sends it anyway it is kept raw and shown as `Unmapped`.
3. `citations.json`: `sources` (https pages), `profiles` (which sources each
   profile file rests on) and `fields` (sources per mapped field, by entity
   kind).
4. `record-<what>.json`: simulator records copied from the documentation's
   examples.
5. `suite-<what>.json`: which profiles it covers, the record, and one mutation
   per shared case; `not_expressible` for a case your field table cannot show,
   with the reason.
6. `smoke.toml`: one case per profile, copied from `connectors/native-sap`.

Run `cargo test -p native-odata` again: your profile is found, checked against
the shared suite and its citations, without touching any code. A vendor's new
service version is a second profile file next to the first; mark the old one's
`status`, for example `vendor retiring, since 2023`.

## What goes wrong

- A profile names a mapping outside its folder (`../x.json`) or puts the
  mapping inline in the settings: collection stops before any request.
- A service segment or key value with `/`, `%`, `:`, `?`, `#` or `\`: refused
  at planning (`;` and `=` are fine, as in `;v=2`).
- Wrong password or token: the system answers 401 or 403, collection fails
  before the checkpoint moves, nothing is marked sent.
- A next link to another host, scheme or path: the page is refused; the package
  never follows a link off the configured system.
- A page bigger than 1 MiB or 500 records: collection fails with a budget
  error rather than cutting the page short.
- A changed or missing field: that field shows `Missing`, `Unmapped`, `Type`,
  `Empty` or `Format`, and the whole record is still kept.
- A new profile without a suite file, or a skipped case without a reason: the
  package's tests fail and name the profile.

These are snapshots, not complete change history.
