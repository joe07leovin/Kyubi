# Read SAP equipment, maintenance orders and order costs

Think of a visitor who may read the plant's maintenance log book but never write
in it. This adapter reads equipment, maintenance orders and their cost items
from SAP over OData and keeps each record exactly as SAP sent it. Fields it
knows get neutral names. Fields it does not know, or that changed, stay in the
original record with a note for you to review.

**Not proven on a real system.** It was built from SAP's public documentation
and tried only against its own simulator. Field names and meanings are cited in
`connectors/native-sap/citations.json`; check them against your system first.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
On Windows PowerShell, with Python 3.13 at its standard per-user location (use
your own Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-sap
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-sap
```

On Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-sap
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-sap
```

The rehearsal starts the simulator with one piece of equipment, installs the
adapter into disposable state, runs the named mismatch checks, collects a
snapshot, restarts and collects again (the repeat is recognised, not added
twice). Then it edits the simulator's record while it runs:

1. `EquipmentName` becomes `EquipmentDescription`. Expect
   `Proposal /EquipmentName: Missing` and
   `Proposal /EquipmentDescription: Unmapped`, each ending
   `raw field retained; mapping unchanged`.
2. `EquipmentIsInactive` is added. SAP labels it only "Checkbox.", so the
   adapter does not guess its meaning. Expect
   `Proposal /EquipmentIsInactive: Unmapped`.
3. Each changed snapshot ends `Durably acknowledged: 1`. Last lines:

```text
PASS native-sap/short
PASS native-sap/deep
```

To see SAP-style paging yourself, start the simulator with three orders. It
sends them two per page, with a `__next` link to the rest. Windows:

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
Copy-Item connectors/native-sap/record-orders.json (Join-Path $demo.FullName 'orders.json')
.\target\debug\native-sap.exe --simulate 127.0.0.1:18946 "orders=$($demo.FullName)\orders.json"
```

Linux:

```sh
demo=$(mktemp -d)
cp connectors/native-sap/record-orders.json "$demo/orders.json"
./target/debug/native-sap --simulate 127.0.0.1:18946 "orders=$demo/orders.json"
```

It prints `READY http://127.0.0.1:18946/`. In a second window ask for the orders
(PowerShell: `(Invoke-WebRequest <url>).Content`; Linux: `curl -s '<url>'`):

```text
http://127.0.0.1:18946/sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder
```

You see orders `4000001` and `4000002`, ending with
`"__next":"http://127.0.0.1:18946/sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder?$skiptoken=2"`.
Ask for that link and you get `4000003` and no `__next`. A POST gets
`405 Method Not Allowed`: the simulator, like the adapter, never writes. Stop it
with Ctrl+C. This inspection does not store anything.

## Connecting a real system

Set the endpoint to the system's HTTPS origin, ending with `/`. Give
credentials only as references, for example
`basic env:SAP_USER env:SAP_PASSWORD` or `bearer env:SAP_TOKEN` after the other
`--collect` arguments, and put the values in those environment variables. Add
`"sap_client": "100"` to the settings file if your system needs a client. For
cost items, set `P_GLAccountHierarchy` in `settings-costs.json`.

## What goes wrong

- Wrong password or token: SAP answers 401 or 403, collection fails before the
  checkpoint moves, and nothing is marked sent.
- A next link to another host or path: the page is refused; the adapter never
  follows a link off the configured system.
- A page bigger than 1 MiB or 500 records with no next link: collection fails
  with a budget error rather than cutting the page short.
- The same equipment twice in one page with different content (two usage
  periods): the page is refused, never merged.
- A changed or missing field: that field shows `Missing`, `Unmapped`, `Type`,
  `Empty` or `Format`, and the whole record is still kept.
- A cost hierarchy name with `/` in it is refused at planning; it cannot be
  sent yet.

These are snapshots, not complete change history.
