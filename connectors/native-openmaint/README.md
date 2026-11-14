# openMAINT / CMDBuild REST v3 (a profile)

Read-only cards of one class, or instances of one workflow, from openMAINT
(CMDBuild 4.0, REST v3). A profile folder, data only, over the one generic
package `native-http-json` (every choice is explained in
`connectors/native-http-json/README.md`). It replaces the earlier Python
runner's reader (`connectors/python-openmaint`, unchanged): run over that
runner's frozen fixtures, this profile gives the same records, so a record
already sealed by the old runner is recognised, not stored twice.
Loopback simulator; the real-server smoke case runs only where a real openMAINT
is reachable.

| File | What it holds |
|---|---|
| `settings.json` | cards: `GET classes/{class}/cards?start=N&limit=M` |
| `settings-instances.json` | workflow instances: `GET processes/{class}/instances?start=N&limit=M&sort=[...]`, ordered by `_id` |
| `real-settings.json` | the laptop demo's `CorrectiveMaint` workflow |
| `mapping.json` | the simulator's placeholder class `DemoAsset` (`_id`, `_type`, `Code`, `Description`, ...) |
| `citations.json` | the public pages each request and field comes from |
| `record.json`, `profile.json`, `smoke.toml` | simulator record, suite mutations, smoke cases |

What the settings state, all as data:

- `vars.class`: the class or workflow name; it fills the path, the entity kind
  (`cmdbuild.card.{class}` or `cmdbuild.process.{class}`), the `_type` check
  and the continuation text.
- `endpoint_suffix`: the endpoint must end in `/services/rest/v3/` (API v4 is a
  different contract and is refused).
- Session: header `CMDBuild-Authorization` from a reference
  (`env:OPENMAINT_SESSION`); you sign in yourself and put the session id in that
  variable. Nothing logs in, renews or retries. A missing variable stops before
  any request; HTTP 401 names the reference and says the session is expired or
  invalid; 403 says the user may not read the class.
- Records under `/data`, accepted only when `/success` is `true`; `/data` must
  be an array and `/meta`, when present, an object; offset paging with `start` /
  `limit`, ending at `/meta/total` (or an empty page when no total is stated).
- What the old runner's records needed: `payload: canonical` (sorted keys,
  compact, Python-compatible text and numbers), the old continuation text
  (`{"class":"DemoAsset","limit":2,"offset":2}`, accepted back only exactly), and
  per-record checks (`_id` an integer from 1, `_type` equal to the class, no id
  twice in one page).
- `policy`: openMAINT's own limits as data: a page size of 1 to 200 and a
  class or workflow name of at most 128 letters, digits and `_`, not starting
  with a digit. Settings outside them are refused before any request.

A real class has its own attributes: they show as `Unmapped` proposals, kept
raw, until you add rows to a copy of `mapping.json`.
Tutorial: `docs/tutorials/adapter-native-openmaint.md`.
