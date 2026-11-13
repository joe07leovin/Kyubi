# native-odata: generic OData V2 business reader (read-only)

One installed package reads any OData V2 JSON entity set. What differs per
vendor, per service and per service version is a **profile**: data in a
`connectors/<name>` folder, read when collection starts. A new vendor, or a
vendor's new service version, is a new profile file beside the old one, not new
code. The SAP profiles in `connectors/native-sap` are the first ones.

It reads snapshots. It sends only GET requests, never a write. A snapshot is not
complete change history: deletions and intermediate changes are not seen.

## What the package owns (code, once)

- The OData V2 JSON shape: entities in `d.results`, the next partial set in
  `d.__next`.
- `__next` is followed only on the configured origin and the same resource
  path; its query (for example `$skiptoken=...`) is repeated exactly. Anything
  else refuses the page visibly.
- The request path: service segments, the entity set, key predicates
  `Name='value'` (single quotes doubled), an optional navigation property. A
  service segment may carry matrix parameters such as `;v=2`.
- `$select` with exactly the top-level fields the profile's mapping names, so
  undocumented fields are not requested. Anything else the server returns is
  kept raw and shown as `Unmapped`.
- `Accept: application/json`; Basic (RFC 7617) or Bearer (RFC 6750) from
  `env:` references, through the shared `kyubi-http-authorization` crate.
- A loopback simulator that serves a profile's records at the path the profile
  produces (`--simulate 127.0.0.1:PORT PROFILE.json=RECORDS.json ...`). An
  array is paged two at a time with an absolute `__next` link.

`/Date(milliseconds[+-hhmm])/` values are kept exactly as sent; a profile's
mapping checks their form with a pattern.

## What a profile says (data)

A profile folder holds:

| File | What it is |
|---|---|
| `profile-*.json` | One entity set: the settings below |
| `mapping-*.json` | The field table (the shared JSON mapping format) |
| `citations.json` | The public page each request and mapped field comes from |
| `record-*.json` | Simulator records |
| `suite-*.json` | Source mutations for the shared business suite |
| `smoke.toml` | One smoke case per profile, driving this package's artifact |
| `README.md` | Which profile a site needs |

Profile settings (every key is data; no key names a vendor):

```json
{"package":"native-odata",
 "profile":"what this profile reads, shown when collection starts",
 "status":"current, or for example: vendor retiring, since 2023",
 "scope":"...","instance":"...","entity_kind":"...",
 "service":["path","segments","Service;v=2"],
 "entity_set":"Items",
 "parameters":{"P_Key":"value"},
 "navigation":"Set",
 "query":[{"name":"client","value":"100"}],
 "records":"/d/results",
 "identity":"/Id",
 "mapping":"mapping-items.json"}
```

`parameters`, `navigation` and `query` are optional. `mapping` names a file in
the profile's own folder; a mapping written into the settings is refused. The
mapping's exact text joins the settings, so the profile hash on every record
covers the service path, the entity set and the field table together.

Path segments and key values must not contain `/`, `\`, `%`, `:`, `?` or `#`
(they would need percent-encoding, which the shared reader does not allow in a
path segment). `;` and `=` are allowed.

## Installed identity

One installed `native-odata` package serves every profile; the profile is
chosen in the collection settings, not in the manifest. The manifest declares
what the installed code is and does (business-v1, business pages, the
`odata-v2-json` shape); a profile adds no code. Each profile still has its own
identity on every record: scope, instance, entity kind and a profile hash over
its settings and mapping text. Changing a profile is a new profile hash, not a
new package to review.

`--collect` takes the profile folder:

```text
native-odata --collect INSTALLED-ARTIFACT ENDPOINT PROFILE-FOLDER SETTINGS.json OUTBOX.db env:INGRESS [basic env:USER env:PASSWORD | bearer env:TOKEN]
```

It prints `Profile: <profile> (<status>)` first, so a retiring service is said
out loud every time it runs.

## Tests over every profile

The package's tests find every `connectors/*/profile-*.json` and
`suite-*.json` that names `"package": "native-odata"`:

- the unchanged shared business suite runs once per profile (a child run of
  the same test binary). A shared case a profile's field table cannot express
  is skipped by name only with the reason its `suite-*.json` states; a profile
  with no suite file fails the test;
- every profile's records are read through the simulator and the shared
  transport: all pages, exact bytes, no unreviewed fields;
- every profile's request and every mapped field cite an https page in the
  folder's `citations.json`.

## Not implemented

Client paging with `$top`/`$skip` (no stable order is guaranteed), OData V4
(`@odata.nextLink`, `value`), `$inlinecount`, `$filter`, `$expand`, OAuth token
fetching, X.509 client certificates, vendor single sign-on. Business package
manifests cannot yet declare credential requirements, so the setup form offers
reference fields only (`username`, `password`, `token`).

## Version

The manifest declares the only shape implemented: `odata-v2-json`. The server's
version is not read: reported as not announced. A profile's `profile` and
`status` text say which vendor service version it was written for.

## Try it

See `docs/tutorials/adapter-native-odata.md`.
