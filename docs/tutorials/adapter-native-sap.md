# Read SAP equipment, maintenance orders and order costs

Think of a visitor who may read the plant's maintenance log book but never write
in it. Kyubi reads equipment, maintenance orders and their cost items from SAP
over OData and keeps each record exactly as SAP sent it. Fields it knows get
neutral names. Fields it does not know, or that changed, stay in the original
record with a note for you to review.

There is no SAP program. The generic OData reader `native-odata` does the
reading (`docs/tutorials/adapter-native-odata.md`); the folder
`connectors/native-sap` only says what to read: one profile file per kind of
record.

**Not proven on a real system.** Built from SAP's public documentation and the
reviewer's check of SAP Help Portal, and tried only against the simulator.
Sources are in `connectors/native-sap/citations.json`; check them against your
system first.

## Which profile you need

- Equipment: `profile-equipment.json`.
- Maintenance orders: `profile-orders-v2.json` (the default). It calls
  `API_MAINTENANCEORDER;v=2`, the successor SAP named when it deprecated the old
  service (S/4HANA Cloud 2308, S/4HANA 2023).
- Order cost items: `profile-costs-v2.json` (the default).
- Only if your system has no version 2 service: `profile-orders-retiring.json`
  or `profile-costs-retiring.json`. SAP may switch the old service off about a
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
path, installs `native-odata` into disposable state, runs the shared mismatch
checks for every SAP profile, collects a snapshot, restarts and collects again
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
   and each changed snapshot ends `Durably acknowledged: 1`. Last lines:

```text
PASS native-sap-orders-v2/short
PASS native-sap-orders-v2/deep
```

The other cases run the same way: `native-sap-equipment`,
`native-sap-costs-v2`, `native-sap-orders-retiring`,
`native-sap-costs-retiring`. The retiring ones print the retiring notice in
every collection, and the rehearsal checks that it is there.

To see SAP-style paging at the version 2 path, follow "Try it" in
`docs/tutorials/adapter-native-odata.md`; it uses `profile-orders-v2.json`.

## Connecting a real system

Copy the profile you need and change `scope` and `instance` to your names. For
cost items set `parameters.P_GLAccountHierarchy` to your G/L account hierarchy.
If your system needs a client, add `"query":[{"name":"sap-client","value":"100"}]`.
Then collect (Linux; on Windows use `.\target\debug\native-odata.exe`):

```sh
./target/debug/native-odata --collect INSTALLED-ARTIFACT https://sap.example.com/ connectors/native-sap my-orders.json outbox.db env:KYUBI_INGRESS_TOKEN basic env:SAP_USER env:SAP_PASSWORD
```

The third argument is the profile folder (the mapping is read from it); the
fourth is your copied profile. Give credentials only as references
(`basic env:SAP_USER env:SAP_PASSWORD` or `bearer env:SAP_TOKEN`) and put the
values in those environment variables.

## What goes wrong

- Wrong password or token: SAP answers 401 or 403, collection fails before the
  checkpoint moves, and nothing is marked sent.
- The version 2 service is not active on your system: SAP answers an error
  status and collection fails visibly. Ask your SAP team to activate it, or use
  the retiring profile until they do.
- A next link to another host or path: the page is refused; Kyubi never follows
  a link off the configured system. A next link that spells `;v=2`
  percent-encoded is refused the same way (not checked on a real system).
- The same equipment twice in one page with different content (two usage
  periods): the page is refused, never merged.
- A changed or missing field: that field shows `Missing`, `Unmapped`, `Type`,
  `Empty` or `Format`, and the whole record is still kept.
- A cost hierarchy name with `/` in it is refused at planning; it cannot be
  sent yet.

These are snapshots, not complete change history.
