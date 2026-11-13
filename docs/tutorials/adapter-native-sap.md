# Read SAP equipment, maintenance orders and order costs

Think of a visitor who may read the plant's maintenance log book but never write
in it. Kyubi reads equipment, maintenance orders and their cost items from SAP
over OData and keeps each record exactly as SAP sent it. Fields it knows get
neutral names. Fields it does not know, or that changed, stay in the original
record with a note for you to review.

There is no SAP program and no OData program. The one generic reader
`native-http-json` does the reading (`docs/tutorials/adapter-native-http-json.md`);
the folder `connectors/native-sap` only says what to read and how OData V2
answers: one settings file per kind of record.

**Not proven on a real system.** Built from SAP's public documentation and the
reviewer's check of SAP Help Portal, and tried only against the simulator.
Sources are in `connectors/native-sap/citations.json`; check them against your
system first.

## Which profile you need

- Equipment: `settings-equipment.json`.
- Maintenance orders: `settings-orders-v2.json` (the default). It calls
  `API_MAINTENANCEORDER;v=2`, the successor SAP named when it deprecated the old
  service (S/4HANA Cloud 2308, S/4HANA 2023).
- Order cost items: `settings-costs-v2.json` (the default).
- Only if your system has no version 2 service: `settings-orders-retiring.json`
  or `settings-costs-retiring.json`. SAP may switch the old service off about a
  year after deprecating it, so plan the move. Each collection with a retiring
  profile starts with `Profile: ... (vendor retiring, since 2023: ...)`.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
On Windows PowerShell, with Python 3.13 at its standard per-user location (use
your own Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-sap-orders-v2
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-sap-orders-v2
```

On Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-sap-orders-v2
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-sap-orders-v2
```

The rehearsal starts the simulator with one maintenance order at the version 2
path, installs `native-http-json` into disposable state, runs the shared
mismatch checks for every profile of every folder (`native-sap/settings-orders-v2.json: 11 shared cases passed; not expressible: [...]` among the lines, then `All profile parts: 166 shared cases passed`), collects a snapshot, restarts and collects again
(the repeat is recognised, not added twice). Then it edits the simulator's
record while it runs:

1. `MaintenanceOrderDesc` becomes `MaintenanceOrderDescription`. Expect
   `Proposal /MaintenanceOrderDesc: Missing` and
   `Proposal /MaintenanceOrderDescription: Unmapped`, each ending
   `raw field retained; mapping unchanged`.
2. `MaintOrdBasicStartDateTime` is added. SAP labels it only "UTC Time Stamp in
   Short Form", so its meaning is not guessed. Expect
   `Proposal /MaintOrdBasicStartDateTime: Unmapped`.
3. Each collection starts with
   `Profile: SAP maintenance orders, version 2 (API_MAINTENANCEORDER;v=2, OData V2) (current; the default for orders)`
   and each changed snapshot ends `Durably acknowledged: 1 in 1 pages`. Last lines:

```text
PASS native-sap-orders-v2/short
PASS native-sap-orders-v2/deep
```

The other cases run the same way: `native-sap-equipment`,
`native-sap-costs-v2`, `native-sap-orders-retiring`,
`native-sap-costs-retiring`. The retiring ones print the retiring notice in
every collection, and the rehearsal checks that it is there.

To see SAP-style paging at the version 2 path, start the simulator with all
three demo orders (Linux; on Windows use `.\target\debug\native-http-json.exe`):

```sh
./target/debug/native-http-json --simulate 127.0.0.1:18950 connectors/native-sap connectors/native-sap/record-orders.json --settings settings-orders-v2.json
```

It prints `READY http://127.0.0.1:18950/`. In a second window:

```sh
curl -s "http://127.0.0.1:18950/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2/MaintenanceOrder" | head -c 120; echo
```

```text
{"d":{"__next":"/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2/MaintenanceOrder?cursor=2","results":[{"__metadata":{"uri":"
```

To see the request Kyubi sends first, without sending it:

```sh
./target/debug/native-http-json --plan connectors/native-sap/settings-orders-v2.json --mapping connectors/native-sap/mapping-orders.json
```

It prints the version 2 path and one `$select` naming exactly the thirteen
mapped order fields (`MaintenanceOrder,MaintenanceOrderType,...,LastChangeDateTime`).

The simulator answers two orders per page with `__next` pointing at the same
path; Kyubi follows it only on the same origin and path. Stop it with Ctrl+C.

## Connecting a real system

Copy the settings file you need and change `scope` and `instance` to your
names. For cost items set `vars.hierarchy` to your G/L account hierarchy. If
your system needs a client, add `"query":[{"name":"sap-client","value":"100"}]`.
Add the credentials as a header by reference, as
`connectors/native-sap/real-settings-equipment.json` does:
`{"name":"Authorization","basic":{"user":"env:SAP_USER","password":"env:SAP_PASSWORD"}}`
(or `{"name":"Authorization","reference":"env:SAP_TOKEN","prefix":"Bearer"}`),
and put the values in those environment variables. Look at one page first,
delivering nothing (Linux; on Windows use `.\target\debug\native-http-json.exe`):

```sh
./target/debug/native-http-json --preview INSTALLED-ARTIFACT https://sap.example.com/ my-orders.json connectors/native-sap/mapping-orders.json
```

Then collect with `--collect INSTALLED-ARTIFACT https://sap.example.com/ my-orders.json connectors/native-sap/mapping-orders.json outbox.db env:KYUBI_INGRESS_TOKEN`.

## What goes wrong

- Wrong password or token: SAP answers 401 or 403, collection fails before the
  checkpoint moves with `HTTP 401: SAP refused the credentials...`, and nothing
  is marked sent. A missing variable stops before any request with
  `Missing credential env:SAP_USER...`.
- The version 2 service is not active on your system: SAP answers an error
  status and collection fails visibly. Ask your SAP team to activate it, or use
  the retiring profile until they do.
- A next link to another host or path: the page is refused; Kyubi never follows
  a link off the configured system (not checked on a real system).
- The same equipment twice in one page with different content (two usage
  periods): the page is refused, never merged.
- A changed or missing field: that field shows `Missing`, `Unmapped`, `Type`,
  `Empty` or `Format`, and the whole record is still kept.
- A cost hierarchy name with `/` in it is refused at planning (the shared plan
  rule); it cannot be sent yet.

These are snapshots, not complete change history.
