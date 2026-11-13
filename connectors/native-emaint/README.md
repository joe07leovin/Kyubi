# eMaint X4 work orders and assets, read-only

**Not proven on a real system.** This profile was built only from the
reviewer's notes of 2026-11-13, read from the vendor's public reference
"eMaint X4 API v2", <https://api.x4.emaint.com/>. The reference itself could
not be read from the build sandbox. Anything not in those notes is unmapped or
not built, never guessed. No request has been sent to a real eMaint server.

This folder is a **profile**: data only, over the generic package
`native-rest-business` (see `connectors/native-rest-business/README.md`).
There is no eMaint crate.

**It cannot collect yet.** eMaint reads with a POST query (`POST
/getAnyData`). The generic package plans the body and the simulator answers
it, but the shared read transport sends GET only, so the installed package
stops before any request with that reason, and the smoke case `native-emaint`
SKIPs with it. The shared business suite still runs eMaint's login, body,
decode and mapping through a test-only loopback client. The gap is with the
main lane (a shared POST read with the same fixed-origin rules).

## The requests, from the notes

```
GET  {endpoint}GetLoginToken                     headers: username, password, XT-UserAgent
     -> {"valid": true, "message": "", "token": "...", "serverUrl": "https://..."}
POST {serverUrl}/api/v2/getAnyData               headers: Authorization: Bearer {token}, XT-UserAgent, Accept: application/json
     {"table":"WORK","columns":"WO,WO_TYPE,...","sortBy":[{"field":"WO","dir":"asc"}],"offset":0,"count":100}
     -> {"valid": true, "message": "", "data": {"WORK": [ ... ]}}
```

| Part | What the notes say | Settings |
|---|---|---|
| Server | Per customer. Login returns `serverUrl`; every later call goes there, under `/api/v2`. | `login.server` `/serverUrl`, `login.server_path` `["api","v2"]` |
| Login | `GET /GetLoginToken` with headers `username`, `password`, `XT-UserAgent`; answers `{valid, message, token, serverUrl}`; then `Authorization: Bearer <token>` with the same `XT-UserAgent`. A token lasts 7 days. | `login` |
| Basic | Alternatively HTTP Basic on every request. | not used here: the token login gives the server address |
| Read | `POST /getAnyData`, JSON body `table`, `columns` (comma-separated), optional `filter`, `sortBy` `[{field, dir}]`, paging by `pageNumber` + `pageSize` or `offset` + `count`; `Accept: application/json`. | `method` `post`, `body`, `paging` `offset` / `count` in the body |
| Answer | `{"valid": true, "message": "", "data": {"<TABLE>": [..]}}`; field names upper-case; dates as ISO text. | `accept` `/valid` = `true`, `records` `/data/{table}` |
| Refusals | 401 at login; 405 with message "Authentication failure" on data calls; 403 is a permission refusal. | `refusals`, each message naming the reference |

Choices made here, all setup data:

- `offset` + `count` rather than `pageNumber` + `pageSize`: the notes do not
  say whether pages count from 0 or 1; offset 0 is the start either way.
- Page size 100: no maximum is documented.
- Whole snapshots sorted on the id (`WO`, or `COMPID` for assets), as the notes
  say. **The `dir` value `asc` is not in the notes**; check it against the
  reference before trusting the order.
- `XT-UserAgent` is `kyubi-read-only` in the settings; the notes do not say
  which values are accepted. Put the one your eMaint administrator gives you.
- The returned server must be HTTPS. List your server's origin in
  `login.servers` to refuse any other.

## Field mapping

Two mappings, both data: [`mapping.json`](mapping.json) for work orders
(`WORK`, entity kind `work_order`), [`mapping-assets.json`](mapping-assets.json)
for assets (`COMPINFO`, entity kind `asset`, settings
[`settings-assets.json`](settings-assets.json)). Every field is the one seen in
the reference's examples; there is no full list. Each field keeps its own
name: the notes give no meanings. Citations: [`citations.json`](citations.json).

| Table | Fields | Checks |
|---|---|---|
| `WORK` | WO, WO_TYPE, DATE_WO, ADDDATE, TIME, ADDUSER, COMPID, BRIEF_DESC, WORK_DESC, WORKSTATUS, STATTYPE, ASSIGNID | `WO` is the id: text without leading or trailing space (Kyubi's own check). `DATE_WO` and `ADDDATE` are ISO text (the notes). Others: presence only. |
| `COMPINFO` | COMPID, COMP_DESC, BUILDING, FLR_LEVEL, ROOM_SPCE | `COMPID` is the id, as `WO`. Others: presence only. |

The JSON types of the fields are not in the notes. The id is expected as text;
if a real server sends a number, every record shows a `Type` proposal and is
still kept raw. Any other field is kept raw and shown as `Unmapped`.

### Shared suite mutations

Data in `suite` of [`profile.json`](profile.json): unmapped `PRIORITY`;
`BRIEF_DESC` renamed, removed, emptied or disagreeing; `ADDDATE` missing; type
`DATE_WO` as a number; date `DATE_WO` as `13/11/2026`; number `ADDDATE` with a
decimal comma; unit `ADDDATE` with a zone name; id `WO` padded with a space.

## Not documented, so not assumed

- A last-changed field (only `ADDDATE`, the creation date, is shown): whole
  snapshots are read every time.
- A maximum page size, rate limits.
- How an expired token answers. The 405 message says "the login token was not
  accepted"; running the collection again logs in again.
- `GET /version` answers 2.0.0 without login; its answer's shape is not in the
  notes, so it is not checked and no version is declared.
- The optional `filter` is not used.

## Not built

- Writes (`/record`, `/records`, `/closeWorkOrder` and others): not used.
- Sending the POST query (above).

## Run it

See the tutorial: `docs/tutorials/adapter-native-emaint.md`.

```
native-rest-business --plan connectors/native-emaint/settings.json [offset]
native-rest-business --simulate 127.0.0.1:PORT connectors/native-emaint record.json --login-require username env:U --login-require password env:P --login-require XT-UserAgent env:A
native-rest-business --sendable connectors/native-emaint/settings.json
```
