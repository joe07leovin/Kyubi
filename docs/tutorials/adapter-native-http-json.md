# Read business records from any JSON web API

Think of a librarian handed a catalogue in a language they do not know. You
give them a card that says where the list of entries is on each page, which
line is the entry number, how to turn to the next page and which door to knock
on first. They copy every entry exactly, translate only the lines you gave them
a dictionary for, and mark every other line "not translated" instead of
guessing. They never write in the catalogue.

`native-http-json` is that librarian; the card is a **profile folder**. The
reader knows no vendor and no protocol dialect. IBM Maximo, Tulip, eMaint,
openMAINT and SAP (over OData) are each a folder of data
(`connectors/native-maximo`, `-tulip`, `-emaint`, `-openmaint`, `-sap`) over
this one package, and `connectors/native-rest-business` is its own small demo.
Everything a card can say is listed in `connectors/native-http-json/README.md`:
the path, fixed query parameters, a select list built from the field table, a
POST query body, where the records are, the id, paging (none, next link, page
number, offset, with or without a stated position, total or continuation
text), headers (plain, `env:` references, HTTP Basic), a login that returns a
token and a server address, checks a page and each record must pass, and the
refusal codes the far side documents with what to tell you.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
Windows PowerShell (use your own Python 3.11+ path if it differs; a bare
`python` can pick an old interpreter):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-rest-business
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-rest-business
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --case native-rest-business
```

The rehearsal builds the package and runs the shared business suite once per
profile part of every folder. Expect ten lines such as

```text
native-openmaint/settings.json: 14 shared cases passed; not expressible: []
native-sap/settings-costs-v2.json: 11 shared cases passed; not expressible: ["changed_date_format_refused_record_retained", "missing_required_field_record_retained", "reformatted_id_exact_and_visible"]
All profile parts: 128 shared cases passed
```

(a part whose field table cannot express a case names it, with the reason in
its `profile.json`). Then it collects the demo profile twice and edits a
record while the simulator runs, ending:

```text
PASS native-rest-business/short
PASS native-rest-business/deep
```

The same reader speaks three very different dialects. See the first request
each would send, without sending anything (on Windows
`.\target\debug\native-http-json.exe`):

```sh
./target/debug/native-http-json --plan connectors/native-rest-business/settings.json
./target/debug/native-http-json --plan connectors/native-openmaint/settings-instances.json
./target/debug/native-http-json --plan connectors/native-sap/settings-equipment.json --mapping connectors/native-sap/mapping-equipment.json
```

```text
{"body":null,"login":null,"method":"GET","path":["records"],"query":[{"name":"page","value":"1"},{"name":"size","value":"2"}]}
{"body":null,"login":null,"method":"GET","path":["processes","CorrectiveMaint","instances"],"query":[{"name":"start","value":"0"},{"name":"limit","value":"2"},{"name":"sort","value":"[{\"property\": \"_id\", \"direction\": \"ASC\"}]"}]}
{"body":null,"login":null,"method":"GET","path":["sap","opu","odata","sap","API_EQUIPMENT","Equipment"],"query":[{"name":"$select","value":"Equipment,ValidityEndDate,EquipmentName,EquipmentCategory,TechnicalObjectType,MaintenancePlant,FunctionalLocationLabelName,SuperordinateEquipment,Material,SerialNumber,AssetManufacturerName,GrossWeight,GrossWeightUnit,LastChangeDateTime"}]}
```

A page number, an offset with a sort, an OData `$select` built from the field
table: all three are settings, none is code. Each profile's own tutorial
(`adapter-native-<folder>.md`) shows its simulator and its smoke case.

## Make a profile of your own

Copy `connectors/native-rest-business` to `connectors/native-<system>`, set
`name` in `profile.json` to the folder name, and change `settings.json`
(path, records pointer, id, paging) and `mapping.json` to what the system's
public documentation says, citing each request and field in a
`citations.json`. Add a `smoke.toml` like the demo's. No code and no list
changes: the shared suite and the citation test find the folder by its
`profile.json`.

## What goes wrong

- A required page parameter is missing or wrong: the far side answers an error
  status and collection stops before moving its position; nothing is marked
  sent. A status the profile documents under `refusals` is shown with the
  profile's explanation; any other status is shown as it is. Nothing is retried.
- A secret typed into settings instead of `env:NAME` is refused before any
  request; a credential variable that is not set is named
  (`Missing credential env:NAME`) before any request.
- The far side ignores the page parameter and returns the same page again:
  the walk stops with "business traversal repeated a cursor". A walk longer than
  the policy allows stops with "exceeded its page or byte budget".
- An answer whose stated position is not the one asked for, a page larger than
  asked for, a page that contradicts a stated total, a continuation text other
  than the profile's, a field that breaks one of the profile's `checks`, a
  malformed or repeated id, or an answer without the profile's `accept` value
  is refused for the whole page; no id, revision or position is invented.
- A next link to another origin or another resource, and a login that answers
  a server address that is not HTTPS or not in the profile's `servers` list,
  are refused before any further call.
- A profile that reads with a POST query (eMaint) sends the body `--plan`
  shows. A body larger than the package policy allows
  (`http.request_body_bytes`) is refused before any request, naming the size
  and the limit.
- Field changes on the far side never change the mapping: each shows as a
  proposal and the raw record is kept. Edit the mapping after review; the
  changed mapping is a new profile digest.

These are snapshots: a deleted record is not detected and changes between two
collections are not seen.
