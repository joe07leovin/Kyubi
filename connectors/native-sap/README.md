# native-sap: SAP equipment, maintenance orders and order costs (profiles)

This folder is data only: SAP profiles over the one generic HTTP JSON reader
`native-http-json` (`crates/native-http-json`, choices listed in
`connectors/native-http-json/README.md`). OData V2 is not code either: its
shape is stated in each settings file (records under `/d/results`, next link
at `/d/__next` on the endpoint's own origin, `$select` built from the mapping,
key predicates with quotes doubled). There is no SAP crate and no OData crate.
Install `native-http-json`; pick a settings file here.

**Not proven on a real system.** Built from public documentation and the
reviewer's check of SAP Help Portal; tried only against the package's loopback
simulator. No request below has been sent to a real SAP S/4HANA system. SAP's
free sandbox was not tried (it answers 401 without an API key; the owner
decides on a key).

Read-only snapshots: only GET requests, never a write, work order or status
change. A snapshot is not complete change history.

## Which profile a site needs

| Profile | Reads | Request (below the endpoint) | Identity | Status |
|---|---|---|---|---|
| `settings-equipment.json` | equipment | `sap/opu/odata/sap/API_EQUIPMENT/Equipment` | `Equipment` | current |
| `settings-orders-v2.json` | maintenance orders | `sap/opu/odata/sap/API_MAINTENANCEORDER;v=2/MaintenanceOrder` | `MaintenanceOrder` | **default for orders** |
| `settings-orders-retiring.json` | maintenance orders | `sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder` | `MaintenanceOrder` | vendor retiring, since 2023 |
| `settings-costs-v2.json` | order cost items | `sap/opu/odata/sap/API_MAINTENANCEORDER;v=2/MaintOrderActlPlndCostItm(P_GLAccountHierarchy='...')/Set` | `__metadata/uri` | **default for cost items** |
| `settings-costs-retiring.json` | order cost items | `sap/opu/odata/sap/API_MAINTENANCEORDER/MaintOrderActlPlndCostItm(P_GLAccountHierarchy='...')/Set` | `__metadata/uri` | vendor retiring, since 2023 |

Every first request adds `$select` with exactly the mapped fields (except
`__metadata`). `profile.json` names the settings, mapping, record and shared
suite data of each part; `real-settings-equipment.json` is the equipment
request with HTTP Basic by reference, as a real system needs.

- **Use the version 2 profiles.** SAP deprecated the old maintenance order
  service (`API_MAINTENANCEORDER`, no `;v=2`) in S/4HANA Cloud 2308 and S/4HANA
  2023, and may switch it off about a year after. Its successor is still OData
  V2, at `API_MAINTENANCEORDER;v=2`, with the same entities and header
  properties.
- **Use a `-retiring` profile only** for an older system that has no version 2
  service. When it runs,
  collection prints `Profile: ... (vendor retiring, since 2023: ...)` first.
- Not sure which one your system has? Ask your SAP team whether the service
  `API_MAINTENANCEORDER;v=2` is active for your user. If it is, use version 2.
  A profile for a service that is not active fails visibly (SAP answers an
  error status); nothing is marked sent.

Both order profiles share `mapping-orders.json`; both cost profiles share
`mapping-costs.json`. The cost item request is confirmed on the old service; on
version 2 it rests on the reviewer's note that version 2 has the same entities.

## Settings a site changes

The profiles are the reviewed files; copy one and change only:

- `scope` and `instance`: your names for this SAP system.
- For cost items, `vars.hierarchy`: your G/L account hierarchy, placed in the
  key predicate `P_GLAccountHierarchy='{hierarchy}'`. A single quote in it is
  doubled (`double_in_path`); one holding `/`, `%`, `:`, `?`, `#` or `\` is
  refused by the shared plan rule.
- If your system needs a client number, add
  `"query":[{"name":"sap-client","value":"100"}]`.

- Credentials (the login style is data): add to `headers`
  `{"name":"Authorization","basic":{"user":"env:SAP_USER","password":"env:SAP_PASSWORD"}}`
  (as `real-settings-equipment.json` does), or for a token obtained outside
  Kyubi `{"name":"Authorization","reference":"env:SAP_TOKEN","prefix":"Bearer"}`.
  Values live in those environment variables only.

The endpoint (HTTPS origin, ending with `/`) is given at collection time.

## Fields

`mapping-*.json` maps the documented fields; `citations.json` says where each
request and field comes from. The package's tests fail if a mapped field or a
profile has no citation.

Sources, in short:

- SAP Help Portal, checked by the reviewer on 2026-11-13 (S/4HANA Cloud 2608 and
  S/4HANA 2025 FPS02), pages under https://help.sap.com/docs/SAP_S4HANA_CLOUD:
  "Read Equipment" (service path, entity set, both keys and all 12 mapped
  properties), "Read Maintenance Order Header" (path, entity set, key, 12 of 13
  order properties, the cost item request), "Maintenance Order (Version 2)"
  (the successor path, same entities and header properties). The reviewer
  recorded the page titles, not deep links.
- SAP's generated clients for API_EQUIPMENT and API_MAINTENANCEORDER (npm,
  2.1.0, 2022), the SAP Cloud SDK (Apache-2.0) and SAP pyodata, read as
  documentation only; no SAP code is copied or linked.
- `SystemStatusText` is missing from the old service's documentation sample but
  present in version 2 and in SAP's own client; it is kept, for both order
  profiles, as SAP's text (not translated to a status).

## Left unmapped on purpose

- Equipment: the eight `EquipmentIs...` flags (labelled only "Checkbox.");
  `FunctionalLocation` (no description; `FunctionalLocationLabelName` is mapped).
- Orders: `MaintOrdBasicStartDateTime` and the other timestamps labelled only
  "UTC Time Stamp in Short Form".
- Cost items: actual, planned, baseline and estimated amounts share one label,
  so only `AmountInCompanyCodeCurrency` is mapped; whether an item is actual or
  planned is not documented.

## Shared suite

The unchanged shared business suite runs against every profile here (the
`suite` data of each part in `profile.json` holds the source mutations). Cases
a field table cannot express are skipped by name, with the reason under
`not_expressible`:

- Equipment: all 14 cases.
- Orders (both profiles): 11; no number field, no unit field, and the only
  required field is the key (the identity).
- Cost items (both profiles): 11; no date field, the only required field
  (`__metadata`) holds the identity, and that identity has no format rule.

## Known limits

- Equipment has a two-part key (`Equipment`, `ValidityEndDate`). The shared
  snapshot reader takes one identity field, so `Equipment` is used; a page with
  two usage periods of the same equipment and different content is refused.
- Cost items have a nine-part key, so the identity is the server's
  `__metadata/uri`, which includes the host name.
- A `__next` link is followed only on the endpoint's origin and exactly the
  requested path (percent escapes decoded before comparing). What SAP sends was
  not checked on a real system.
- OData V4 (records under `/value`, next link `@odata.nextLink`) would be a new
  settings file, not code: `"records":"/value"`,
  `"paging":{"style":"next_link","next":"/@odata.nextLink","endpoint_origin":true}`.
  None is shipped: no SAP V4 service was cited for these records.

## Try it

See `docs/tutorials/adapter-native-sap.md`.
