# Generic REST / JSON records demo (a profile)

The generic HTTP JSON reader's own loopback demo: three equipment records
(`EQ-001`...) served two per page with page-number paging. It is a profile
folder, data only, over the one generic package `native-http-json` (see
`connectors/native-http-json/README.md` for every choice a profile can state).
Loopback only: there is no real system behind it.

| File | What it holds |
|---|---|
| `profile.json` | which files are the settings, mapping and record fixtures; the shared suite's field mutations |
| `settings.json` | `GET records?page=N&size=2`, records under `/items`, id `/id`, position stated under `/page` |
| `mapping.json` | far-side field to neutral name; anything else stays raw and is shown `Unmapped` |
| `record.json`, `records.json` | the editable first record and two fixed ones after it |
| `smoke.toml` | the `native-rest-business` smoke case |

Copy this folder to start a profile for a system of your own: change the path,
the records pointer, the id, the paging style and the field table, and cite the
public page each request and field comes from in a `citations.json`.
Tutorial: `docs/tutorials/adapter-native-rest-business.md`.
